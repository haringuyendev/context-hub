import type { Database } from "bun:sqlite";
import type { AuthUser } from "./auth.ts";
import { errorLineOf, isGenericLine } from "./error-line.ts";
import { isCheckCommand } from "./handoff.ts";
import { hasGraph } from "./ingest-graph.ts";
import { findProject, selectStates, type Row } from "./queries/common.ts";
import { canReadSessions } from "./sessions.ts";

/** Entries per list. */
export const HINT_LIST_MAX = 5;
/** Longest name the hint looks up. */
export const HINT_NAME_MAX = 200;

export type NameHint = { name: string; callers: string[]; callees: string[]; flows: string[] };

const at = (file: unknown, line: unknown) => `${file}:${line}`;

/**
 * Index lines for one symbol name in the latest submission of `q.repo` (its `repo_state`): who calls it, what it calls
 * and the flows it sits on, each at most 5 as `name (file:line)`. Pointers only, never code. Null for an unknown
 * project, repo or name, a submission without a graph, or a name with nothing around it. Any signed-in user may ask,
 * as for the other read routes.
 */
export function hintForName(db: Database, _user: AuthUser, q: { project: string; repo: string; name: string }): NameHint | null {
  if (!q.name || q.name.length > HINT_NAME_MAX) return null;
  const project = findProject(db, q.project);
  if (!project) return null;
  const state = selectStates(db, project).find((s) => s.repo === q.repo);
  if (!state || !hasGraph(db, state.submission_id)) return null;
  const sub = state.submission_id;

  const matched = db.query("SELECT sym_id FROM g_symbol WHERE submission_id = ? AND name = ? COLLATE NOCASE LIMIT 50").all(sub, q.name) as Row[];
  if (!matched.length) return null;
  const ids = JSON.stringify(matched.map((m) => m.sym_id));

  const label = (r: Row) => `${r.qualified || r.name} (${at(r.file, r.line)})`;
  const neighbours = (from: "src" | "dst", to: "src" | "dst"): string[] => {
    const rows = db.query(
      `SELECT DISTINCT s.qualified, s.name, s.file, s.line FROM g_edge e JOIN g_symbol s ON s.submission_id = e.submission_id AND s.sym_id = e.${to}
       WHERE e.submission_id = ?1 AND e.kind = 'calls' AND e.${from} IN (SELECT value FROM json_each(?2))
         AND e.${to} NOT IN (SELECT value FROM json_each(?2)) ORDER BY s.file, s.line LIMIT ${HINT_LIST_MAX}`,
    ).all(sub, ids) as Row[];
    return rows.map(label);
  };
  const callers = neighbours("dst", "src");
  const callees = neighbours("src", "dst");
  const flowRows = db.query(
    `SELECT DISTINCT f.flow_id, f.label, s.file, s.line FROM g_flow f
       JOIN g_flow_step st ON st.submission_id = f.submission_id AND st.flow_id = f.flow_id
       LEFT JOIN g_symbol s ON s.submission_id = f.submission_id AND s.sym_id = f.entry
     WHERE f.submission_id = ?1 AND st.symbol IN (SELECT value FROM json_each(?2)) ORDER BY f.flow_id LIMIT ${HINT_LIST_MAX}`,
  ).all(sub, ids) as Row[];
  const flows = flowRows.map((f) => (f.file ? `${f.label} (${at(f.file, f.line)})` : String(f.label)));

  if (!callers.length && !callees.length && !flows.length) return null;
  return { name: q.name, callers, callees, flows };
}

/** Longest line of the file hint, in bytes. */
export const FILE_LINE_BYTES = 480;
/** Longest error line the hub reads. */
export const ERROR_LINE_MAX = 500;
/** Fix commands offered after one failure. */
export const FIX_MAX = 2;
const MIN_SESSIONS_FOR_CHECK = 2;
const MAX_COMMAND_CHARS = 200;

const bytes = (s: string) => Buffer.byteLength(s);
function cutTo(s: string, max: number): string {
  if (bytes(s) <= max) return s;
  let out = "";
  for (const ch of s) {
    if (bytes(out + ch) > max - 3) break; // room for the ellipsis
    out += ch;
  }
  return `${out}…`;
}
const oneLine = (s: string) => s.replace(/\s+/g, " ").trim();

// ---- destructive commands: never offered ----

/** Words of a shell line split at `| && || ; ( ) newline` outside quotes; a quoted string is one word. */
function shellSegments(text: string): string[][] {
  const out: string[][] = [[]];
  let word = "";
  let has = false;
  let quote = "";
  const end = () => { if (has) out[out.length - 1]!.push(word); word = ""; has = false; };
  for (let i = 0; i < text.length; i++) {
    const ch = text[i]!;
    if (quote) {
      if (ch === quote) quote = "";
      else if (ch === "\\" && quote === '"' && i + 1 < text.length) word += text[++i];
      else word += ch;
    } else if (ch === "'" || ch === '"') { quote = ch; has = true; }
    else if (ch === "\\" && i + 1 < text.length) { word += text[++i]; has = true; }
    else if (ch === "\n" || ch === "|" || ch === ";" || ch === "&" || ch === "(" || ch === ")" || ch === "`") { end(); if (out[out.length - 1]!.length) out.push([]); }
    else if (/\s/.test(ch)) end();
    else { word += ch; has = true; }
  }
  end();
  return out.filter((s) => s.length);
}

const SQL_CLIENTS = new Set(["sqlite3", "psql", "sqlcmd", "mysql", "mariadb"]);
const SQL_DESTRUCTIVE = /\b(?:drop\s+(?:table|database|schema)\b|truncate(?:\s+table)?\s+\S|delete\s+from\b)/i;
const base = (w: string) => w.split("/").pop() ?? w;
const WRAPPERS = new Set(["powershell", "pwsh", "sudo", "env", "time", "nice", "nohup", "command", "exec", "xargs", "builtin"]);
const PROGRAM_RUNNERS = new Set(["powershell", "pwsh", "sh", "bash", "zsh", "dash", "eval", "watch", "ssh"]);
/** Flags of `git` that take the next word as their value. */
const GIT_VALUE_OPTS = new Set(["-C", "-c", "--git-dir", "--work-tree", "--namespace", "--exec-path"]);
const hasShortFlag = (w: string, letters: string) => new RegExp(`^-[A-Za-z]*[${letters}][A-Za-z]*$`).test(w);

/** Options of a wrapper that take the next word as their value (`sudo -u postgres psql`). */
const WRAPPER_VALUE_OPTS: Record<string, Set<string>> = {
  sudo: new Set(["-u", "-g", "-h", "-p", "-C", "-D", "-R", "-T", "-U"]), env: new Set(["-u", "-C", "-S"]), nice: new Set(["-n"]),
  xargs: new Set(["-n", "-I", "-L", "-P", "-d", "-E", "-s", "-a"]),
};
/** Index of the command word of a segment: past env assignments, wrappers (sudo, env, time …) and their options. */
function commandIndex(words: string[]): number {
  let i = 0;
  for (;;) {
    while (i < words.length && /^[A-Za-z_]\w*=/.test(words[i]!)) i++;
    if (i < words.length && WRAPPERS.has(base(words[i]!))) {
      const values = WRAPPER_VALUE_OPTS[base(words[i]!)];
      i++;
      while (i < words.length && words[i]!.startsWith("-")) i += values?.has(words[i]!) ? 2 : 1;
    } else return i;
  }
}
const REMOTE_RUNNERS = new Set(["docker", "podman", "kubectl", "oc", "ssh", "nsenter"]);
/** True when the segment runs a SQL client: as its command word, or behind docker/kubectl exec or ssh. */
function runsSqlClient(words: string[]): boolean {
  const i = commandIndex(words);
  const cmd = base(words[i] ?? "").toLowerCase();
  if (SQL_CLIENTS.has(cmd)) return true;
  return REMOTE_RUNNERS.has(cmd) && words.slice(i + 1).some((w) => SQL_CLIENTS.has(base(w.trim().split(/\s+/)[0] ?? "").toLowerCase()));
}

function destructiveSegment(words: string[]): boolean {
  const i = commandIndex(words);
  const cmd = base(words[i] ?? "").toLowerCase();
  const rest = words.slice(i + 1);
  if (cmd === "rm") return rest.some((w) => w === "--recursive" || hasShortFlag(w, "rR"));
  if (cmd === "find") return rest.some((w, k) => w === "-delete" || ((w === "-exec" || w === "-execdir" || w === "-ok") && /^(rm|rmdir|unlink|shred)$/.test(base(rest[k + 1] ?? ""))));
  if (cmd === "truncate" || cmd === "shred") return true; // as a command word only: `grep truncate` is a search
  if (cmd === "rmdir" || cmd === "rd" || cmd === "del" || cmd === "erase") return rest.some((w) => /^\/s$/i.test(w));
  if (cmd === "remove-item" || cmd === "ri") return rest.some((w) => /^-r(e(c(u(r(s(e)?)?)?)?)?)?$/i.test(w));
  if (cmd === "dotnet") return rest.includes("ef") && rest.includes("database") && rest.includes("drop");
  if (cmd !== "git") return false;
  let j = 0;
  while (j < rest.length && rest[j]!.startsWith("-")) j += GIT_VALUE_OPTS.has(rest[j]!) ? 2 : 1;
  const sub = rest[j];
  const args = rest.slice(j + 1);
  if (sub === "merge" || sub === "restore") return true;
  if (sub === "reset") return args.includes("--hard");
  if (sub === "push") return args.some((w) => w.startsWith("--force") || hasShortFlag(w, "f") || w.startsWith("+") || /^:\S/.test(w) || w === "--mirror" || w === "--delete");
  if (sub === "clean") return args.some((w) => w === "--force" || hasShortFlag(w, "f"));
  if (sub === "checkout") return args.some((w) => w === "." || w === "--force" || hasShortFlag(w, "f")) || (args.includes("--") && args.indexOf("--") < args.length - 1); // `-- <path>` throws away uncommitted changes
  if (sub === "branch") return args.some((w) => hasShortFlag(w, "D")) || (args.some((w) => w === "--delete" || hasShortFlag(w, "d")) && args.some((w) => w === "--force" || hasShortFlag(w, "f")));
  if (sub === "stash") return args[0] === "drop" || args[0] === "clear";
  return false;
}

/**
 * True for a command (any line, any segment of its text) that merges, force-pushes, hard-resets or deletes recursively, in
 * any flag order and spelling (`--force-with-lease`, `-fu`, `rm -fr`, `rm -Rf`, `git -C x push -f`, behind `sudo` or `bash -c`).
 */
export function isDestructive(text: string): boolean {
  if (/git (merge|push --force|push -f|reset --hard)|rm -r/.test(text)) return true;
  const segments = shellSegments(text);
  // SQL counts only when a SQL client runs it, not when the words sit in a grep pattern or a commit message
  if (segments.some(runsSqlClient) && SQL_DESTRUCTIVE.test(text)) return true;
  // a script piped or redirected into a client (`cat x.sql | psql`, `mysql < x.sql`) cannot be read here: not offered
  if (segments.some((seg, k) => runsSqlClient(seg) && (k > 0 || /<(?!\()/.test(text)))) return true;
  for (const seg of segments) {
    if (destructiveSegment(seg)) return true;
    // `bash -c "git push -f"`: the quoted program is a word of its own
    if (PROGRAM_RUNNERS.has(base(seg[0] ?? "")) && seg.some((w) => /\s/.test(w) && isDestructive(w))) return true;
  }
  return false;
}

// ---- error signature ----

/** A quoted token this short, with no path separator and no digit, names the thing that failed (a module, a variable): it stays in the signature. */
const keepQuoted = (inner: string): string => (inner !== "" && inner.length <= 40 && !/[\\/\d]/.test(inner) ? ` ${inner} ` : " ");

/**
 * An error line without what changes between runs: long or path-like quoted strings, paths, numbers, GUIDs and hex runs; a short
 * quoted name stays (lower case). One line, lower case, at most 120 characters. Empty for a generic line (`Build FAILED.`, an exit
 * code, a stack frame) and for a line with fewer than two meaningful words: those would match unrelated failures.
 */
export function errorSignature(line: string): string {
  if (isGenericLine(line)) return "";
  const sig = line
    .replace(/"([^"]*)"|'([^']*)'|`([^`]*)`/g, (_m, d, sq, bq) => keepQuoted(d ?? sq ?? bq ?? ""))
    .replace(/\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/gi, " ")
    .replace(/\S*[\\/]\S*/g, " ")
    .replace(/\b\S+\.(?:cs|ts|tsx|js|json|csproj|sln|md|yml|yaml|sql|dll|exe|lock)\b/gi, " ")
    .replace(/\b0x[0-9a-f]+\b/gi, " ")
    .replace(/\b(?:(?=[0-9a-f]*\d)[0-9a-f]{6,}|[a-f]{8,})\b/gi, " ")
    .replace(/\d+/g, " ")
    .toLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, " ")
    .trim();
  if (sig.split(" ").filter((w) => w.length >= 2).length < 2) return "";
  return sig.slice(0, 120).trim();
}

// ---- file line ----

type KnowledgeRow = { title: string; body: string; kind: string; status: string; value: string };

const firstLine = (body: string) => body.split("\n").map((l) => l.trim()).find((l) => l !== "") ?? "";

/** The most specific active decision or rejected item that names the file or a folder above it: the file itself before a folder (the nearest first), a rejected item before a decision, newest first. */
function knowledgeLine(db: Database, projectId: number, repo: string, path: string): string | null {
  const rows = db.query(
    `SELECT k.title, k.body, k.kind, k.status, nr.value FROM knowledge k
       JOIN submissions s ON s.id = k.submission_id
       JOIN note_refs nr ON nr.submission_id = k.submission_id AND nr.kind = 'file' AND nr.repo IN (?2, '')
     WHERE k.project_id = ?1 AND k.repo IN (?2, '')
       AND ((k.status = 'active' AND k.kind = 'decision') OR k.status = 'rejected')
       AND k.version = (SELECT max(m.version) FROM knowledge m WHERE m.project_id = k.project_id AND m.repo = k.repo AND m.key = k.key)
     ORDER BY s.created_at DESC, s.id DESC`,
  ).all(projectId, repo) as KnowledgeRow[];
  let best: { rank: number; row: KnowledgeRow } | null = null;
  for (const row of rows) {
    const ref = row.value.replace(/\/+$/, "");
    if (!ref) continue;
    const exact = ref === path;
    if (!exact && !path.startsWith(`${ref}/`)) continue;
    const rank = (exact ? 0 : 10 + (1000 - ref.length)) + (row.status === "rejected" ? 0 : 1); // lower wins; rows are newest first, so a tie keeps the newest
    if (!best || rank < best.rank) best = { rank, row };
  }
  if (!best) return null;
  const { title, body, status } = best.row;
  const first = oneLine(firstLine(body));
  const text = `${status === "rejected" ? "tránh" : "quyết định"}: ${oneLine(title)}${first && first !== oneLine(title) ? ` — ${first}` : ""}`;
  return cutTo(text, FILE_LINE_BYTES);
}

type SessionCmd = { id: number; kind: string; text: string | null; file: string | null; exit_code: number | null };
const sessionRows = (db: Database, id: number) =>
  db.query("SELECT id, kind, text, file, exit_code FROM session_record WHERE session_id = ? ORDER BY id").all(id) as SessionCmd[];

/** The check command (test, tsc, build, lint) that passed after the file's edit in the most of the earlier sessions that edited it (at least two). */
function checkLine(db: Database, projectId: number, repo: string, path: string): string | null {
  const sessions = db.query(
    `SELECT s.id FROM session s WHERE s.project_id = ?1 AND s.repo = ?2
       AND EXISTS (SELECT 1 FROM session_record r WHERE r.session_id = s.id AND r.kind = 'edit' AND r.file = ?3)`,
  ).all(projectId, repo, path) as { id: number }[];
  if (sessions.length < MIN_SESSIONS_FOR_CHECK) return null;
  const tally = new Map<string, { sessions: number; last: number }>();
  for (const { id } of sessions) {
    const rows = sessionRows(db, id);
    const firstEdit = rows.find((r) => r.kind === "edit" && r.file === path);
    if (!firstEdit) continue;
    const seen = new Set<string>();
    for (const r of rows) {
      if (r.id <= firstEdit.id || r.kind !== "command" || r.exit_code !== 0 || !r.text) continue;
      const command = oneLine(r.text.split("\n")[0]!);
      if (!command || command.length > MAX_COMMAND_CHARS || !isCheckCommand(command) || isDestructive(r.text) || seen.has(command)) continue;
      seen.add(command);
      const t = tally.get(command) ?? { sessions: 0, last: 0 };
      t.sessions++;
      t.last = Math.max(t.last, r.id);
      tally.set(command, t);
    }
  }
  const [top] = [...tally].sort((a, b) => b[1].sessions - a[1].sessions || b[1].last - a[1].last);
  return top ? cutTo(`lệnh kiểm đã đạt ở các phiên trước khi sửa file này: ${top[0]}`, FILE_LINE_BYTES) : null;
}

/**
 * One line (at most 480 bytes) for the first touch of a file: an active decision or a rejected item ("tránh: …") that names
 * the file or a folder above it, else (dev and admin only, since it reads the session log) the check command that passed
 * after the file's edit in at least two earlier sessions. Null when there is nothing specific.
 */
export function hintForFile(db: Database, user: AuthUser, q: { project: string; repo: string; file: string }): { line: string } | null {
  const path = q.file.replace(/^\.\//, "");
  if (!path || path.length > 500) return null;
  const project = findProject(db, q.project);
  if (!project) return null;
  const line = knowledgeLine(db, project.id, q.repo, path) ?? (canReadSessions(user) ? checkLine(db, project.id, q.repo, path) : null);
  return line ? { line } : null;
}

// ---- error line ----

/**
 * Fix commands of earlier sessions for an error line (dev and admin only): in a session whose command failed with the same
 * signature, the command that ran right after its last such failure and passed, so the error did not come back. At most two,
 * the most common first; never a destructive command. `signature` is the key the plugin shows each line once under.
 */
/** Package-manager subcommands that restore, build, check or run the project. */
const PM_SAFE = new Set(["install", "i", "add", "ci", "test", "build", "lint", "format", "fmt", "typecheck", "check"]);
/** The scripts `<pm> run <script>` may name as a fix: builds, tests and checks only (an arbitrary script may deploy or drop data). */
const RUN_SCRIPTS = new Set(["build", "test", "lint", "typecheck", "check", "format"]);
const runScriptOk = (script: string | undefined): boolean => script !== undefined && (RUN_SCRIPTS.has(script) || /^(test|build|lint):[\w:.-]+$/.test(script));
/** Per-tool subcommands that restore, build, check or run; anything else (publish, remove, down...) is not offered. */
const TOOL_SAFE: Record<string, Set<string>> = {
  dotnet: new Set(["restore", "build", "test", "format", "clean"]),
  cargo: new Set(["build", "test", "check", "run", "fmt", "clippy", "fetch"]),
  go: new Set(["build", "test", "vet", "run", "generate", "fmt"]),
  mvn: new Set(["test", "compile", "package", "verify", "install", "clean"]),
  gradle: new Set(["test", "build", "assemble", "check", "clean"]),
  make: new Set(["build", "test", "check", "all", "lint", "setup", "bootstrap", "deps", "restore", "install", "run", "dev", "start", "fmt", "format", "migrate", "clean"]),
};
const PACKAGE_MANAGERS = new Set(["bun", "npm", "pnpm", "yarn"]);
const DIRECT_TOOLS = new Set(["tsc", "eslint", "prettier", "jest", "vitest", "pytest", "biome"]);

/** One shell segment that only restores, installs, builds, formats, checks, migrates up or runs tests or the app. */
function fixSegment(words: string[]): boolean {
  if (!words.length) return false;
  const [tool, sub, third, fourth] = [base(words[0]!), words[1], words[2], words[3]];
  if (PACKAGE_MANAGERS.has(tool) && sub === "run") return runScriptOk(third);
  if (isCheckCommand(words.join(" ")) && !/^sudo$/.test(tool) && !(tool === "dotnet" && sub === "run")) return true;
  if (DIRECT_TOOLS.has(tool)) return true;
  if ((tool === "bunx" || tool === "npx") && sub !== undefined) return DIRECT_TOOLS.has(base(sub));
  if (PACKAGE_MANAGERS.has(tool)) return sub === undefined ? tool === "bun" || tool === "yarn" || tool === "npm" : PM_SAFE.has(sub);
  if (tool === "dotnet" && sub === "ef") return third === "database" && fourth === "update";
  if (tool === "dotnet" && sub === "tool") return third === "restore";
  if (tool === "go" && sub === "mod") return third === "download" || third === "tidy";
  const safe = TOOL_SAFE[tool];
  if (safe) return sub === undefined ? tool === "make" : safe.has(sub);
  return false;
}

/** True when every part of the command is a restore, install, build, check, test or app run: the only commands offered as a fix. */
export function isFixCommand(command: string): boolean {
  // command substitution, redirects and piping into a shell can hide anything behind an allowed word
  if (/\$\(|`|[<>]|\|\s*(?:\S*\/)?(?:sh|bash|zsh|dash)\b/.test(command)) return false;
  const bare = command.replace(/"[^"]*"|'[^']*'/g, " ");
  const segments = bare.split(/&&|\|\||;|\|/).map((seg) => seg.trim().split(/\s+/).filter((w) => w && !/^[A-Za-z_]\w*=/.test(w)));
  return segments.length > 0 && segments.every(fixSegment);
}

export function hintForError(db: Database, user: AuthUser, q: { project: string; repo: string; error_line: string }): { lines: string[]; signature: string } | null {
  if (!canReadSessions(user)) return null;
  const line = oneLine(q.error_line ?? "");
  if (!line || line.length > ERROR_LINE_MAX) return null;
  const sig = errorSignature(line);
  if (!sig) return null;
  const project = findProject(db, q.project);
  if (!project) return null;

  const failed = db.query(
    `SELECT DISTINCT r.session_id FROM session_record r JOIN session s ON s.id = r.session_id
     WHERE s.project_id = ?1 AND s.repo = ?2 AND r.kind = 'command' AND r.exit_code IS NOT NULL AND r.exit_code != 0 AND instr(r.text, char(10)) > 0`,
  ).all(project.id, q.repo) as { session_id: number }[];

  const failsWith = (r: SessionCmd) => r.exit_code !== null && r.exit_code !== 0 && errorSignature(errorLineOf(r.text!.split("\n").slice(1).join("\n")) ?? "") === sig;
  const tally = new Map<string, { sessions: number; last: number }>();
  for (const { session_id } of failed) {
    const commands = sessionRows(db, session_id).filter((r) => r.kind === "command" && r.text);
    let at = -1;
    commands.forEach((r, i) => { if (failsWith(r)) at = i; });
    const fix = at >= 0 ? commands[at + 1] : undefined;
    if (!fix || fix.exit_code !== 0) continue;
    const command = oneLine(fix.text!.split("\n")[0]!);
    if (!command || command.length > MAX_COMMAND_CHARS || command === oneLine(commands[at]!.text!.split("\n")[0]!) || !isFixCommand(command) || isDestructive(fix.text!)) continue;
    const t = tally.get(command) ?? { sessions: 0, last: 0 };
    t.sessions++;
    t.last = Math.max(t.last, fix.id);
    tally.set(command, t);
  }
  const lines = [...tally].sort((a, b) => b[1].sessions - a[1].sessions || b[1].last - a[1].last).slice(0, FIX_MAX).map(([c]) => c);
  return lines.length ? { lines, signature: sig } : null;
}
