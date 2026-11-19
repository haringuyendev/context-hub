// PreToolUse hook for the benchmark runner: lets Bash through only when every
// `git` invocation in the command is a read-only subcommand. Fails closed: any
// segment that mentions `git` anywhere but as its head command is refused.

export type Decision = { allow: true } | { allow: false; reason: string };

const READ_ONLY = new Set(["log", "show", "diff", "status", "branch", "ls-files", "grep", "blame", "rev-parse", "shortlog", "describe"]);
// git global options without a value that cannot run anything
const GLOBAL_PLAIN = new Set(["--no-pager", "--no-optional-locks", "--literal-pathspecs", "--no-replace-objects"]);
// `-c key=value` is allowed only for these keys (nothing that names a program)
const CONFIG_KEYS = new Set(["color.ui", "core.quotepath", "log.showsignature"]);
// `git branch` flags that only list
const BRANCH_LIST_FLAGS = new Set(["-a", "--all", "-r", "--remotes", "-v", "-vv", "--verbose", "-l", "--list", "--show-current", "--contains", "--no-contains", "--merged", "--no-merged", "--no-color", "--color", "--column", "--no-column", "--sort", "--points-at", "-i", "--ignore-case", "--format"]);
const BRANCH_WITH_VALUE = new Set(["--contains", "--no-contains", "--merged", "--no-merged", "--points-at", "--sort", "--format"]);
// long options that write files or run programs; refused including abbreviations (`--outp`)
const FORBIDDEN_LONG = ["--output", "--ext-diff", "--textconv", "--open-files-in-pager"];

/** Split into command segments, each a list of tokens; quotes group, `$(`, backticks and operators split. */
type Segment = { tokens: string[]; cut: boolean }; // cut: a substitution starts or ends inside this segment

function segments(command: string): Segment[] {
  const out: Segment[] = [];
  let cut = false;
  let tokens: string[] = [];
  let word = "";
  let hasWord = false;
  let quote: "'" | '"' | null = null;
  let backtickResume: boolean | null = null; // inside backticks: was it opened within double quotes?
  const resume: boolean[] = []; // per open `$(`: was it inside double quotes?
  const endWord = () => {
    if (hasWord) tokens.push(word);
    word = "";
    hasWord = false;
  };
  const endSegment = () => {
    endWord();
    if (tokens.length) out.push({ tokens, cut });
    tokens = [];
    cut = false;
  };
  for (let i = 0; i < command.length; i++) {
    const ch = command[i]!;
    if (quote === "'") {
      if (ch === "'") quote = null;
      else word += ch;
      continue;
    }
    if (ch === "`" || (ch === "$" && command[i + 1] === "(")) {
      const closingBacktick = ch === "`" && backtickResume !== null;
      if (closingBacktick) {
        endSegment();
        cut = true;
        if (backtickResume) quote = '"';
        backtickResume = null;
        continue;
      }
      const inDouble = quote === '"';
      cut = true;
      endSegment();
      if (ch === "`") {
        backtickResume = inDouble;
        quote = null;
      } else if (ch === "$") {
        i++;
        resume.push(inDouble);
        quote = null;
      }
      continue;
    }
    if (ch === "(" && quote === null && (command[i - 1] === "<" || command[i - 1] === ">")) {
      cut = true; // process substitution
      endSegment();
      resume.push(false);
      continue;
    }
    if (ch === ")" && resume.length) {
      endSegment();
      cut = true;
      if (resume.pop()) quote = '"';
      continue;
    }
    if (quote === '"') {
      if (ch === '"') quote = null;
      else if (ch === "\\" && i + 1 < command.length) word += command[++i];
      else word += ch;
      continue;
    }
    if (ch === "'" || ch === '"') {
      quote = ch;
      hasWord = true;
    } else if (ch === "\\" && i + 1 < command.length) {
      word += command[++i];
      hasWord = true;
    } else if (/\s/.test(ch) && ch !== "\n") {
      endWord();
    } else if (ch === "\n" || ch === ";" || ch === "&" || ch === "|" || ch === "(" || ch === ")") {
      endSegment();
    } else {
      word += ch;
      hasWord = true;
    }
  }
  endSegment();
  return out;
}
/** Every refusal starts with this marker so the runner can tell a guard denial from any other tool error. */
export const GUARD_MARKER = "[bench-guard]";
const deny = (reason: string): Decision => ({ allow: false, reason: `${GUARD_MARKER} ${reason}` });
const basename = (s: string) => s.slice(s.lastIndexOf("/") + 1);
const isAbbrev = (name: string, full: string) => name.length >= 3 && full.startsWith(name);

function checkConfig(kv: string | undefined): Decision {
  const key = (kv ?? "").split("=")[0]!.toLowerCase();
  return CONFIG_KEYS.has(key) ? { allow: true } : deny(`git -c ${key || "?"} is not on the allowed config list`);
}

function checkGitArgs(args: string[]): Decision {
  let i = 0;
  while (i < args.length && args[i]!.startsWith("-")) {
    const opt = args[i]!;
    if (opt === "-c") {
      const d = checkConfig(args[i + 1]);
      if (!d.allow) return d;
      i += 2;
    } else if (opt === "-C" || opt === "--git-dir" || opt === "--work-tree") {
      i += 2;
    } else if (opt.startsWith("--git-dir=") || opt.startsWith("--work-tree=") || GLOBAL_PLAIN.has(opt)) {
      i += 1;
    } else {
      return deny(`git global option ${opt} is not allowed`);
    }
  }
  const sub = args[i];
  if (sub === undefined) return deny("bare git (or git followed by a substitution) is refused");
  if (!READ_ONLY.has(sub)) return deny(`git ${sub} is not read-only; the benchmark only allows git ${[...READ_ONLY].join(", ")}`);
  const rest = args.slice(i + 1);
  for (const a of rest) {
    if (a === "--") break;
    if (a.startsWith("--")) {
      const name = a.split("=")[0]!;
      if (FORBIDDEN_LONG.some((full) => isAbbrev(name, full))) return deny(`git ${sub} ${name} writes files or runs programs`);
    } else if (sub === "grep" && /^-[A-Za-z]*O/.test(a)) {
      return deny("git grep -O runs a program");
    }
  }
  if (sub === "branch") {
    const listing = rest.some((a) => a === "-l" || a === "--list" || a === "--show-current");
    for (let j = 0; j < rest.length; j++) {
      const a = rest[j]!;
      if (a.startsWith("-")) {
        const name = a.split("=")[0]!;
        if (!BRANCH_LIST_FLAGS.has(name)) return deny(`git branch ${a} changes branches`);
        if (BRANCH_WITH_VALUE.has(name) && !a.includes("=")) j++;
      } else if (!listing) {
        return deny(`git branch ${a} would create a branch`);
      }
    }
  }
  return { allow: true };
}

/** True when any token carries the word `git` (also inside a quoted script or substitution text). */
const mentionsGit = (tokens: string[]) => tokens.some((t) => t.split(/[\s;&|()`$"'{}<>=]+/).some((p) => basename(p) === "git"));

/** `rg --pre <prog>` runs a program on every file (and a config file can set it); both are refused. */
function checkRg(tokens: string[]): Decision {
  if (tokens.some((t) => t.startsWith("RIPGREP_CONFIG_PATH"))) return deny("RIPGREP_CONFIG_PATH can make rg run a program");
  if (!tokens.some((t) => basename(t) === "rg")) return { allow: true };
  const bad = tokens.find((t) => t === "--pre" || t === "--pre-glob" || t.startsWith("--pre=") || t.startsWith("--pre-glob="));
  return bad ? deny(`rg ${bad.split("=")[0]} runs a program`) : { allow: true };
}

const BOUNDARY = String.raw`(?=$|[\s;&|)])`;
const FD_DUP = new RegExp(String.raw`^&1` + BOUNDARY);
const TO_NULL = new RegExp(String.raw`^\s*/dev/null` + BOUNDARY);

/**
 * Refuses any unquoted `>` or `>>` (a write to a file) except `2>&1`, `>/dev/null`, `2>/dev/null`. Scans the raw command, so a
 * redirect inside `$(...)`, backticks, or a process substitution is seen; inside double quotes a `>` is refused only when the
 * quotes hold a substitution.
 */
function checkRedirects(command: string): Decision {
  let quote: "'" | '"' | null = null;
  let subst = false;
  for (let i = 0; i < command.length; i++) {
    const ch = command[i]!;
    if (quote === "'") {
      if (ch === "'") quote = null;
      continue;
    }
    if (ch === "\\") {
      i++;
      continue;
    }
    if (quote === '"') {
      if (ch === '"') {
        quote = null;
        subst = false;
      } else if (ch === "`" || (ch === "$" && command[i + 1] === "(")) subst = true;
      else if (ch === ">" && subst) return deny("a redirect inside a substitution is refused");
      continue;
    }
    if (ch === "'" || ch === '"') {
      quote = ch;
      subst = false;
      continue;
    }
    if (ch !== ">") continue;
    const fd = /\d/.test(command[i - 1] ?? "") && (i < 2 || /[\s;&|(]/.test(command[i - 2]!)) ? command[i - 1]! : "";
    const rest = command.slice(i + 1);
    if (fd === "2" && FD_DUP.test(rest)) continue;
    if ((fd === "" || fd === "1" || fd === "2") && TO_NULL.test(rest)) continue;
    return deny("a > or >> redirect writes a file and is refused (only 2>&1 and >/dev/null are allowed)");
  }
  return { allow: true };
}

function checkSegment({ tokens, cut }: Segment): Decision {
  const rg = checkRg(tokens);
  if (!rg.allow) return rg;
  let i = 0;
  while (i < tokens.length && /^[A-Za-z_][A-Za-z0-9_]*=/.test(tokens[i]!)) i++;
  const head = tokens[i];
  if (head === undefined) return { allow: true };
  if (/[$*?[~]/.test(head)) return deny("command name built from a variable or glob is refused");
  if (basename(head) === "git") {
    if (i > 0) return deny("an environment assignment before git is refused (GIT_PAGER, GIT_EXTERNAL_DIFF... run programs)");
    if (cut) return deny("git with a substitution among its words is refused");
    return checkGitArgs(tokens.slice(1));
  }
  if (mentionsGit(tokens)) return deny("git may only appear as the command itself, not behind a wrapper, keyword, or script");
  return { allow: true };
}

export function decideBash(command: string): Decision {
  const redirect = checkRedirects(command);
  if (!redirect.allow) return redirect;
  for (const seg of segments(command)) {
    const d = checkSegment(seg);
    if (!d.allow) return d;
  }
  return { allow: true };
}

function denyOutput(reason: string) {
  process.stdout.write(
    JSON.stringify({ hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: "deny", permissionDecisionReason: reason } }),
  );
}

if (import.meta.main) {
  try {
    const input = JSON.parse(await Bun.stdin.text());
    const command: unknown = input?.tool_input?.command;
    if (typeof command === "string") {
      const d = decideBash(command);
      if (!d.allow) denyOutput(d.reason);
    }
  } catch {
    denyOutput(`${GUARD_MARKER} guard-git could not read the hook input; refusing (fail closed)`);
  }
}
