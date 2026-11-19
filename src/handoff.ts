/**
 * Handoff packet: a deterministic (no LLM) summary of the latest stored session of a repo and branch, so a new session
 * can pick up where the last one stopped. It reads only the stored records, whose text already went through the secret
 * masker when it was ingested, and it never adds text of its own that came from outside the table.
 */
import type { Database } from "bun:sqlite";
import type { AuthUser } from "./auth.ts";
import { MAX_REPLY_BYTES } from "./reply.ts";
import { canReadSessions, purgeIfDue } from "./sessions.ts";
import { findProject } from "./queries/common.ts";

export type SourceLabel = "human" | "agent" | "tool" | "repo-note";
export type Handoff = {
  session: string; agent: string; repo: string; branch: string; captured_head: string;
  fresh: "same" | "changed" | "unknown";
  first_request?: string; last_request?: string;
  standing: string[]; decisions: string[];
  checks: { command: string; ok: boolean }[];
  files: string[];
  last_command?: { command: string; exit_code?: number; error_line?: string };
  tail: { label: SourceLabel; text: string }[];
  more: string;
};

export const STALE_LINE = "kiểm lại, đừng tin ngay";
const STANDING_WORDS = ["luôn", "không được", "đừng", "từ giờ", "always", "never", "don't"];
const DECISION_WORDS = ["quyết định", "chọn", "decided", "chose", "instead of"];
const CHECK_TOOLS = new Set(["test", "tsc", "build", "lint", "eslint"]);
const RUNNERS = new Set(["bun", "bunx", "npx", "npm", "pnpm", "yarn", "run", "exec", "dotnet", "cargo", "go", "make", "mvn", "gradle", "sudo", "time"]);

/** True when the command runs a check tool (test, tsc, build, lint) as a command word, not as text in an argument or a quoted message. */
export function isCheckCommand(command: string): boolean {
  const bare = command.replace(/"[^"]*"|'[^']*'/g, " ");
  return bare.split(/&&|\|\||;|\|/).some((segment) => {
    const words = segment.trim().split(/\s+/).filter((w) => w && !/^[A-Za-z_]\w*=/.test(w));
    let i = 0;
    while (i < words.length - 1 && RUNNERS.has(words[i]!.split("/").pop()!)) i++;
    const tool = words[i]?.split("/").pop();
    return tool !== undefined && CHECK_TOOLS.has(tool);
  });
}
const MAX_FILES = 5;
const MAX_TAIL = 4;
const MAX_LIST = 5;
/** A request, instruction, decision or command is shortened to this many characters in the packet; the tail stays verbatim. */
const MAX_ITEM_CHARS = 300;

type Row = { kind: string; label: SourceLabel; text: string | null; file: string | null; exit_code: number | null };

/** Newlines become spaces, so a request cannot put a line of its own into the packet. */
const oneLine = (s: string): string => s.replace(/\s+/g, " ").trim();
const clip = (s: string): string => (s.length > MAX_ITEM_CHARS ? `${s.slice(0, MAX_ITEM_CHARS - 1)}…` : s);
const sentences = (s: string): string[] => s.split(/[.!?]+(?:\s+|$)|\n+/).map((x) => x.trim()).filter(Boolean);
const wordRegex = (words: string[]): RegExp =>
  new RegExp(words.map((w) => `(?<!\\p{L})${w.replace(/ /g, "\\s+")}(?!\\p{L})`).join("|"), "iu");
const STANDING_RE = wordRegex(STANDING_WORDS);
const DECISION_RE = wordRegex(DECISION_WORDS);
/** Whole-word match (a Unicode letter on either side breaks it); curly apostrophes read as straight ones. */
const hasAny = (s: string, re: RegExp): boolean => re.test(s.replace(/[\u2018\u2019]/g, "'"));
const isDecision = (s: string): boolean => hasAny(s, DECISION_RE) || /dùng.+thay vì/i.test(s);
const lastN = <T>(xs: T[], n: number): T[] => xs.slice(Math.max(0, xs.length - n));

function uniq(xs: string[]): string[] {
  const seen = new Set<string>();
  return xs.filter((x) => (seen.has(x) ? false : (seen.add(x), true)));
}

/** The call that reads this session in full; the `hub` tool (mode `recall`) takes the hub's session id in `q`. */
export const moreCall = (sessionId: number): string => `hub(${JSON.stringify({ mode: "recall", q: String(sessionId) })})`;

/** The packet for one stored session; null when there is none. `currentHead` is the head the new session sees now. */
export function buildHandoff(db: Database, sessionId: number, currentHead?: string): Handoff | null {
  const s = db.query("SELECT id, agent, repo, branch, head FROM session WHERE id = ?").get(sessionId) as
    { id: number; agent: string; repo: string; branch: string; head: string } | null;
  if (!s) return null;
  // stored order (the row id), not seq: a journal that restarted under a new epoch keeps its place in time
  const rows = db.query("SELECT kind, label, text, file, exit_code FROM session_record WHERE session_id = ? ORDER BY id").all(sessionId) as Row[];

  const users = rows.filter((r) => r.kind === "user" && r.text);
  const conclusions = rows.filter((r) => r.kind === "conclusion" && r.text);
  const commands = rows.filter((r) => r.kind === "command" && r.text);

  const standing = uniq(users.flatMap((r) => sentences(r.text!)).filter((x) => hasAny(x, STANDING_RE)).map(clip));
  const decisions = uniq(conclusions.flatMap((r) => sentences(r.text!)).filter(isDecision).map(clip));

  const checkByCommand = new Map<string, boolean>();
  for (const r of commands) {
    const command = clip(r.text!.split("\n")[0]!.trim());
    if (r.exit_code === null || !isCheckCommand(command)) continue; // no exit code: unknown, not a result
    checkByCommand.delete(command); // the latest run decides, and keeps its place among the latest
    checkByCommand.set(command, r.exit_code === 0);
  }
  const checks = lastN([...checkByCommand], MAX_LIST).map(([command, ok]) => ({ command, ok }));

  const files: string[] = [];
  for (const r of [...rows].reverse()) {
    if (r.kind === "edit" && r.file && !files.includes(r.file) && files.length < MAX_FILES) files.push(r.file);
  }

  const handoff: Handoff = {
    session: String(s.id), agent: s.agent, repo: s.repo, branch: s.branch, captured_head: s.head,
    fresh: !currentHead || !s.head ? "unknown" : currentHead === s.head ? "same" : "changed",
    standing: lastN(standing, MAX_LIST), decisions: lastN(decisions, MAX_LIST), checks, files,
    tail: lastN(rows.filter((r) => (r.kind === "user" || r.kind === "conclusion") && r.text), MAX_TAIL)
      .map((r) => ({ label: r.label, text: r.text! })),
    more: moreCall(s.id),
  };
  if (users.length) {
    handoff.first_request = clip(oneLine(users[0]!.text!));
    handoff.last_request = clip(oneLine(users[users.length - 1]!.text!));
  }
  const last = commands[commands.length - 1];
  if (last) {
    const [first, ...rest] = last.text!.split("\n");
    const exit_code = last.exit_code ?? undefined; // a missing code stays unknown
    const out: NonNullable<Handoff["last_command"]> = { command: clip(first!.trim()) };
    if (exit_code !== undefined) out.exit_code = exit_code;
    if (exit_code !== undefined && exit_code !== 0) { // only text the record carries; a record that is just the command has no error line
      const err = pickErrorLine(rest);
      if (err) out.error_line = clip(err);
    }
    handoff.last_command = out;
  }
  return handoff;
}

/** The latest session of a repo and branch other than the running one; null for a role that may not read sessions. */
export function latestHandoff(
  db: Database, user: AuthUser,
  q: { project: string; repo: string; branch: string; head?: string; excludeAgentSession?: string; excludeAgent?: string },
  now = new Date(),
): Handoff | null {
  if (!canReadSessions(user)) return null;
  purgeIfDue(db, now);
  const project = findProject(db, q.project);
  if (!project) return null;
  // with the agent known, only that agent's session of that id is excluded: another agent may reuse the id
  const row = db
    .query(
      `SELECT id FROM session WHERE project_id = ? AND repo = ? AND branch = ?
         AND NOT (agent_session = ? AND (? = '' OR agent = ?))
       ORDER BY last_at DESC, id DESC LIMIT 1`,
    )
    .get(project.id, q.repo, q.branch, q.excludeAgentSession ?? "\u0000", q.excludeAgent ?? "", q.excludeAgent ?? "") as { id: number } | null;
  return row ? buildHandoff(db, row.id, q.head) : null;
}

/** The packet of the session itself (after a context compaction); null when it has no stored session or the role may not read sessions. */
export function ownHandoff(
  db: Database, user: AuthUser,
  q: { project: string; repo: string; branch: string; head?: string; agentSession: string; agent?: string },
  now = new Date(),
): Handoff | null {
  if (!canReadSessions(user)) return null;
  purgeIfDue(db, now);
  const project = findProject(db, q.project);
  if (!project) return null;
  const row = db
    .query(
      `SELECT id FROM session WHERE project_id = ? AND repo = ? AND agent_session = ? AND (? = '' OR agent = ?)
       ORDER BY last_at DESC, id DESC LIMIT 1`,
    )
    .get(project.id, q.repo, q.agentSession, q.agent ?? "", q.agent ?? "") as { id: number } | null;
  return row ? buildHandoff(db, row.id, q.head) : null;
}

const LABEL_PREFIX: Record<SourceLabel, string> = { human: "[người]", agent: "[agent]", tool: "[tool]", "repo-note": "[ghi chú repo]" };
const bytes = (s: string): number => Buffer.byteLength(s, "utf8");

/**
 * The packet as text, at most 4,096 bytes. Each line or tail record is whole or absent; the last line is always `more`.
 * Structure comes first, then the tail fills what is left, newest first.
 */
export function renderHandoff(h: Handoff, maxBytes = MAX_REPLY_BYTES): string {
  const head: string[] = [];
  if (h.fresh === "changed") head.push(STALE_LINE);
  const units: string[] = [`Phiên ${h.agent} #${h.session} · ${h.repo}@${h.branch} · head ${h.captured_head || "?"}`];
  if (h.first_request) units.push(`Yêu cầu đầu: ${h.first_request}`);
  if (h.last_request) units.push(`Yêu cầu gần nhất: ${h.last_request}`);
  for (const s of h.standing) units.push(`Chỉ dẫn lâu dài: ${s}`);
  for (const d of h.decisions) units.push(`Quyết định: ${d}`);
  for (const c of h.checks) units.push(`Lệnh kiểm [${c.ok ? "đạt" : "không đạt"}]: ${c.command}`);
  if (h.files.length) units.push(`File đang làm: ${h.files.join(", ")}`);
  if (h.last_command) {
    units.push(`Lệnh cuối: ${h.last_command.command} (${h.last_command.exit_code === undefined ? "chưa rõ mã thoát" : `mã thoát ${h.last_command.exit_code}`})`);
    if (h.last_command.error_line) units.push(`Dòng lỗi: ${h.last_command.error_line}`);
  }

  let used = bytes(h.more) + head.reduce((n, l) => n + bytes(l) + 1, 0);
  const kept: string[] = [];
  for (const u of units) {
    if (used + bytes(u) + 1 > maxBytes) continue;
    kept.push(u);
    used += bytes(u) + 1;
  }
  const tail: string[] = [];
  if (h.tail.length) {
    const title = "Lời cuối:";
    let room = maxBytes - used - bytes(title) - 1;
    for (const t of [...h.tail].reverse()) {
      // only the first line of a record carries the label we wrote; a later line that starts with `[` is made a different character, so it cannot pass for a labelled record
      const [first, ...more] = t.text.split("\n");
      const line = [`${LABEL_PREFIX[t.label]} ${first}`, ...more.map((l) => (l.startsWith("[") ? `［${l.slice(1)}` : l))].join("\n");
      const cost = bytes(line) + 1;
      if (cost > room) break; // an older record never jumps over a newer one that did not fit
      tail.unshift(line);
      room -= cost;
    }
    if (tail.length) tail.unshift(title);
  }
  return [...head, ...kept, ...tail, h.more].join("\n");
}

/** The line of a failed command's stored text (after its first line) that names the error: the last one that reads like an error, else the last line. */
export function pickErrorLine(rest: string[]): string | undefined {
  const lines = rest.map((l) => l.trim()).filter(Boolean);
  return [...lines].reverse().find((l) => /error|lỗi|fail|exception|fatal/i.test(l)) ?? lines[lines.length - 1];
}
