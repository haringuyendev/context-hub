// PreToolUse hook for the benchmark runner: lets Bash through only when every
// `git` invocation in the command is a read-only subcommand.

export type Decision = { allow: true } | { allow: false; reason: string };

const READ_ONLY = new Set(["log", "show", "diff", "status", "branch", "ls-files", "grep", "blame", "rev-parse", "shortlog", "describe"]);
const WRAPPERS = new Set(["env", "command", "sudo", "xargs", "time", "exec", "nohup", "nice"]);
const SHELLS = new Set(["bash", "sh", "zsh", "eval"]);
// git global options that take a separate value argument
const GLOBAL_WITH_VALUE = new Set(["-C", "-c", "--git-dir", "--work-tree", "--namespace", "--exec-path", "--super-prefix", "--config-env"]);
// `git branch` flags that only list
const BRANCH_LIST_FLAGS = new Set(["-a", "--all", "-r", "--remotes", "-v", "-vv", "--verbose", "-l", "--list", "--show-current", "--contains", "--no-contains", "--merged", "--no-merged", "--no-color", "--color", "--column", "--no-column", "--sort", "--points-at", "-i", "--ignore-case", "--format"]);

/** Split into command segments, each a list of tokens; quotes group, `$(`, backticks and operators split. */
function segments(command: string): string[][] {
  const out: string[][] = [];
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
    if (tokens.length) out.push(tokens);
    tokens = [];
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
        if (backtickResume) quote = '"';
        backtickResume = null;
        continue;
      }
      const inDouble = quote === '"';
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
    if (ch === ")" && resume.length) {
      endSegment();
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

const deny = (reason: string): Decision => ({ allow: false, reason });
const basename = (s: string) => s.slice(s.lastIndexOf("/") + 1);

function checkGitArgs(args: string[]): Decision {
  let i = 0;
  while (i < args.length && args[i]!.startsWith("-")) {
    const opt = args[i]!;
    i += GLOBAL_WITH_VALUE.has(opt) ? 2 : 1;
  }
  const sub = args[i];
  if (sub === undefined) return { allow: true }; // bare `git` / `git --version`
  if (!READ_ONLY.has(sub)) return deny(`git ${sub} is not read-only; the benchmark only allows git ${[...READ_ONLY].join(", ")}`);
  const rest = args.slice(i + 1);
  if (rest.some((a) => a === "--output" || a.startsWith("--output="))) return deny(`git ${sub} --output writes a file`);
  if (sub === "branch") {
    const listing = rest.some((a) => a === "-l" || a === "--list" || a === "--show-current");
    for (const a of rest) {
      if (a.startsWith("-")) {
        if (!BRANCH_LIST_FLAGS.has(a.split("=")[0]!)) return deny(`git branch ${a} changes branches`);
      } else if (!listing) {
        return deny(`git branch ${a} would create a branch`);
      }
    }
  }
  return { allow: true };
}

function checkSegment(tokens: string[]): Decision {
  let i = 0;
  while (i < tokens.length) {
    const t = tokens[i]!;
    if (/^[A-Za-z_][A-Za-z0-9_]*=/.test(t) || WRAPPERS.has(basename(t)) || (t.startsWith("-") && i > 0)) i++;
    else break;
  }
  const head = tokens[i];
  if (head === undefined) return { allow: true };
  const name = basename(head);
  if (name === "git") return checkGitArgs(tokens.slice(i + 1));
  if (SHELLS.has(name)) {
    // `bash -c "git push"`, `eval git push`: inspect the script text
    return decideBash(tokens.slice(i + 1).filter((t) => t !== "-c" && t !== "-lc").join(" "));
  }
  return { allow: true };
}

export function decideBash(command: string): Decision {
  for (const seg of segments(command)) {
    const d = checkSegment(seg);
    if (!d.allow) return d;
  }
  return { allow: true };
}

if (import.meta.main) {
  const input = JSON.parse((await Bun.stdin.text()) || "{}");
  const command: unknown = input?.tool_input?.command;
  if (typeof command === "string") {
    const d = decideBash(command);
    if (!d.allow) {
      process.stdout.write(
        JSON.stringify({
          hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: "deny", permissionDecisionReason: d.reason },
        }),
      );
    }
  }
}
