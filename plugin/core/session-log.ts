import { closeSync, fstatSync, openSync, readSync } from "node:fs";
import { updateJournal, type Journal } from "./journal.ts";
import { realPath, resolveRepoAnswer, rootOfDir, type RepoContext } from "./repo.ts";
import { markUnknown, recentlyUnknown } from "./session-index.ts";

export type RecordKind = "user" | "conclusion" | "command" | "edit" | "compaction";
export type SourceLabel = "human" | "agent" | "tool" | "repo-note";
export type SessionRecord = {
  kind: RecordKind; label: SourceLabel; text?: string; file?: string; line?: number; end_line?: number; exit_code?: number; at: string;
};

export const MAX_RECORD_CHARS = 2000;
export const CUT_MARKER = "…[cắt]";
/** The journal keeps the newest records only, so a very long session cannot make every hook rewrite a huge file. */
export const MAX_RECORDS_PER_JOURNAL = 300;
/** ...and their text at about 256 KB in all; the oldest go first. */
export const MAX_RECORD_BYTES = 256 * 1024;

const LABEL: Record<RecordKind, SourceLabel> = { user: "human", conclusion: "agent", command: "tool", edit: "tool", compaction: "agent" };

/** `.env*`, `*.pem`, `*.key`, `*.pfx`, `id_rsa*`, `id_ed25519*`, `id_ecdsa*` (by file name, whatever the folder). */
const sensitiveName = (name: string): boolean => /^\.env/i.test(name) || /\.(pem|key|pfx)$/i.test(name) || /^id_(rsa|ed25519|ecdsa)/i.test(name);
const sensitivePath = (path: string): boolean => sensitiveName(path.split(/[\\/]/).pop() ?? "");
/** A shell command that names such a file anywhere (reads it, copies it, prints it). */
const sensitiveCommand = (command: string): boolean => command.split(/[\s'"<>|;&()=,`{}\\]+/).some((t) => t !== "" && sensitivePath(t));

const positive = (n: unknown): number | undefined => (typeof n === "number" && Number.isInteger(n) && n > 0 ? n : undefined);

function cut(text: string): string {
  if (text.length <= MAX_RECORD_CHARS) return text;
  let end = MAX_RECORD_CHARS;
  const last = text.charCodeAt(end - 1);
  if (last >= 0xd800 && last <= 0xdbff) end--; // do not split a surrogate pair
  return text.slice(0, end) + CUT_MARKER;
}

/**
 * A typed record from what a hook saw. Text is cut at `MAX_RECORD_CHARS` and marked; an `edit` carries only the file and
 * line range, never content. Null when there is nothing to record, or when the file (or a command naming such a file) is
 * sensitive: `.env*`, `*.pem`, `*.key`, `*.pfx`, `id_rsa*`.
 */
export function toRecord(kind: RecordKind, raw: Partial<SessionRecord>): SessionRecord | null {
  const rec: SessionRecord = { kind, label: raw.label ?? LABEL[kind], at: raw.at ?? new Date().toISOString() };
  if (kind === "edit") {
    if (typeof raw.file !== "string" || raw.file === "" || sensitivePath(raw.file)) return null;
    rec.file = raw.file;
    const line = positive(raw.line);
    const end = positive(raw.end_line);
    if (line) { rec.line = line; if (end && end >= line) rec.end_line = end; }
    return rec;
  }
  const text = typeof raw.text === "string" ? raw.text.trim() : "";
  if (text === "") return null;
  if (kind === "command") {
    if (sensitiveCommand(text)) return null;
    if (typeof raw.exit_code === "number" && Number.isInteger(raw.exit_code)) rec.exit_code = raw.exit_code;
  }
  rec.text = cut(text);
  return rec;
}

/** Adds `recs` to a journal in place, keeping the newest `MAX_RECORDS_PER_JOURNAL`. */
export function pushRecords(j: Journal, recs: SessionRecord[]): void {
  if (recs.length === 0) return;
  const all = [...(j.records ?? []), ...recs].slice(-MAX_RECORDS_PER_JOURNAL);
  let bytes = all.reduce((n, r) => n + (r.text ? Buffer.byteLength(r.text) : 0), 0);
  let drop = 0;
  while (bytes > MAX_RECORD_BYTES && drop < all.length - 1) {
    bytes -= all[drop]!.text ? Buffer.byteLength(all[drop]!.text!) : 0;
    drop++;
  }
  j.records = all.slice(drop);
}

/** Never throws; the session's journal must exist (a hook that is not sure starts it first). */
export function appendRecords(ctx: RepoContext, sessionId: string, recs: SessionRecord[]): void {
  if (recs.length === 0) return;
  try { updateJournal(ctx, sessionId, (j) => pushRecords(j, recs)); } catch { /* a lost record must not break a hook */ }
}

/**
 * Records for the enrolled repo that holds `cwd`, into the journal the session already has there; nothing for a folder
 * the hub does not know (asked at most once in a while per session, like the tool hook) or when it cannot be reached.
 */
export async function recordAtCwd(cwd: string, sessionId: string, recs: SessionRecord[]): Promise<void> {
  if (recs.length === 0 || !cwd) return;
  const root = rootOfDir(realPath(cwd));
  if (!root) return;
  const now = new Date();
  if (recentlyUnknown(sessionId, root, now)) return;
  const { ctx, unknown } = await resolveRepoAnswer(root);
  if (!ctx) {
    if (unknown) markUnknown(sessionId, root, now);
    return;
  }
  appendRecords(ctx, sessionId, recs); // a session with no journal yet (no start, prompt or edit seen) gets none from a command alone
}

/** The last non-empty paragraph of `text`. */
export function lastParagraph(text: string): string {
  const parts = text.split(/\n\s*\n/).map((p) => p.trim()).filter((p) => p !== "");
  return parts[parts.length - 1] ?? "";
}

const TAIL_BYTES = 256 * 1024;

/**
 * The text of the agent's last answer in a Claude Code or Codex style JSONL transcript, read from the end: the newest
 * assistant entry with text, provided no user prompt comes after it (a turn that ended in a tool call has no answer).
 */
export function lastAssistantText(path: string): string | null {
  let fd: number | null = null;
  try {
    fd = openSync(path, "r");
    const size = fstatSync(fd).size;
    const start = Math.max(0, size - TAIL_BYTES);
    const buf = Buffer.alloc(size - start);
    readSync(fd, buf, 0, buf.length, start);
    const lines = buf.toString("utf8").split("\n");
    if (start > 0) lines.shift(); // the first line is probably cut
    for (let i = lines.length - 1; i >= 0; i--) {
      let entry: any;
      try { entry = JSON.parse(lines[i]!); } catch { continue; }
      const role = entry?.message?.role ?? entry?.type;
      const content = entry?.message?.content;
      if (role === "user") {
        const isPrompt = typeof content === "string" || (Array.isArray(content) && content.some((b: any) => b?.type === "text"));
        if (isPrompt) return null;
        continue; // a tool result
      }
      if (role !== "assistant") continue;
      const text = typeof content === "string"
        ? content
        : Array.isArray(content) ? content.filter((b: any) => b?.type === "text" && typeof b.text === "string").map((b: any) => b.text).join("\n") : "";
      if (text.trim() !== "") return text;
    }
    return null;
  } catch {
    return null;
  } finally {
    if (fd !== null) try { closeSync(fd); } catch { /* nothing to close */ }
  }
}
