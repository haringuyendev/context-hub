import { appendFileSync, closeSync, existsSync, fstatSync, openSync, readdirSync, readFileSync, readSync, renameSync, statSync, unlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { hubCall } from "./hub.ts";
import { safeSessionId, updateJournal, withLock, type Journal } from "./journal.ts";
import { cachedContext, realPath, rootOfDir, type RepoContext } from "./repo.ts";

export type RecordKind = "user" | "conclusion" | "command" | "edit" | "compaction";
export type SourceLabel = "human" | "agent" | "tool" | "repo-note";
export type SessionRecord = {
  kind: RecordKind; label: SourceLabel; text?: string; file?: string; line?: number; end_line?: number; exit_code?: number; at: string;
};

/** `CTXHUB_SESSION_LOG=0` turns the session log off: no records are written or sent, no handoff packet is asked for (the bench sets it so a run neither fills the real log nor reads an earlier run). */
export const sessionLogEnabled = (): boolean => process.env.CTXHUB_SESSION_LOG !== "0";
export const MAX_RECORD_CHARS = 2000;
export const CUT_MARKER = "…[cắt]";
/** The journal keeps the newest records only, so a very long session cannot make every hook rewrite a huge file. */
export const MAX_RECORDS_PER_JOURNAL = 300;
/** ...and their text at about 256 KB in all; the oldest go first. */
export const MAX_RECORD_BYTES = 256 * 1024;

const LABEL: Record<RecordKind, SourceLabel> = { user: "human", conclusion: "agent", command: "tool", edit: "tool", compaction: "agent" };

/** `.env*`, `*.pem`, `*.key`, `*.pfx`, `id_rsa*`, `id_ed25519*`, `id_ecdsa*` (by file name, whatever the folder). */
const sensitiveName = (name: string): boolean => /^\.env/i.test(name) || /\.(pem|key|pfx)$/i.test(name) || /^id_(rsa|ed25519|ecdsa)/i.test(name);
export const isSensitivePath = (path: string): boolean => sensitiveName(path.split(/[\\/]/).pop() ?? "");
/** A shell command that names such a file anywhere (reads it, copies it, prints it). */
export const isSensitiveCommand = (command: string): boolean => command.split(/[\s'"<>|;&()=,`{}\\]+/).some((t) => t !== "" && isSensitivePath(t));

const positive = (n: unknown): number | undefined => (typeof n === "number" && Number.isInteger(n) && n > 0 ? n : undefined);

export function cut(text: string): string {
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
    if (typeof raw.file !== "string" || raw.file === "" || isSensitivePath(raw.file)) return null;
    rec.file = raw.file;
    const line = positive(raw.line);
    const end = positive(raw.end_line);
    if (line) { rec.line = line; if (end && end >= line) rec.end_line = end; }
    return rec;
  }
  const text = typeof raw.text === "string" ? raw.text.trim() : "";
  if (text === "") return null;
  if (kind === "command") {
    if (isSensitiveCommand(text)) return null;
    if (typeof raw.exit_code === "number" && Number.isInteger(raw.exit_code)) rec.exit_code = raw.exit_code;
  }
  rec.text = cut(text);
  return rec;
}

/** Puts `recs` in the journal's list (newest `MAX_RECORDS_PER_JOURNAL`, about `MAX_RECORD_BYTES` of text) and hands out their seq; returns the first seq - 1 and the epoch. */
function place(j: Journal, recs: SessionRecord[]): { base: number; epoch: string } {
  const base = j.next_seq ?? (j.records?.length ?? 0);
  j.next_seq = base + recs.length;
  j.epoch ??= newEpoch(); // a journal written before epochs existed
  const all = [...(j.records ?? []), ...recs].slice(-MAX_RECORDS_PER_JOURNAL);
  let bytes = all.reduce((n, r) => n + (r.text ? Buffer.byteLength(r.text) : 0), 0);
  let drop = 0;
  while (bytes > MAX_RECORD_BYTES && drop < all.length - 1) {
    bytes -= all[drop]!.text ? Buffer.byteLength(all[drop]!.text!) : 0;
    drop++;
  }
  j.records = all.slice(drop);
  return { base, epoch: j.epoch };
}

/** Adds `recs` to a journal in place. With `ctx` the records also join the send queue at once (the caller holds the journal lock). */
export function pushRecords(j: Journal, recs: SessionRecord[], ctx?: RepoContext): void {
  if (recs.length === 0) return;
  const { base, epoch } = place(j, recs);
  if (ctx) enqueueRecords(ctx, j.session_id, epoch, base, recs);
}

const staged = new WeakMap<Journal, { epoch: string; base: number; recs: SessionRecord[] }[]>();

/**
 * As `pushRecords` for a hook that changes the journal inside `updateJournal`: the records join the send queue only once the
 * journal that holds their seq is saved (`commitStaged`). A save that fails then leaves nothing queued under a seq that the
 * next update would hand to a different record.
 */
export function stageRecords(j: Journal, recs: SessionRecord[]): void {
  if (recs.length === 0 || !sessionLogEnabled()) return;
  const { base, epoch } = place(j, recs);
  (staged.get(j) ?? staged.set(j, []).get(j)!).push({ epoch, base, recs });
}

/** Queues what `stageRecords` staged; call after a successful save, under the journal lock. */
export function commitStaged(ctx: RepoContext, j: Journal): void {
  if (!sessionLogEnabled()) return;
  const items = staged.get(j);
  if (!items) return;
  staged.delete(j);
  for (const it of items) enqueueRecords(ctx, j.session_id, it.epoch, it.base, it.recs);
}

const sessionsDir = (ctx: RepoContext) => join(ctx.workdir, "sessions");
/** One file per appended batch: `<id>.rec.<ms13>-<pid>-<n>-<rand>-s<bytes>.jsonl`, written as `.tmp` and renamed when complete. */
const recPrefix = (sessionId: string) => `${safeSessionId(sessionId)}.rec.`;
/** Files of builds before one-file-per-batch: `<id>.records.jsonl` and its `.merging` asides. Read once, then removed. */
const LEGACY = (id: string) => (n: string) => n === `${id}.records.jsonl` || (n.startsWith(`${id}.records.jsonl.`) && n.endsWith(".merging"));
/** A session whose records nobody merges (no later prompt, edit or stop) takes no more than this on disk. */
const MAX_PENDING_BYTES = 512 * 1024;
/** ...and no more than this many pending batch files, so the one readdir every append does stays short. */
export const MAX_PENDING_FILES = 500;
/** Records refused by either cap: one "<count>\n" line per refused batch, appended (O_APPEND, no lock); the merge adds them to `records_dropped`. */
const droppedFile = (dir: string, id: string) => join(dir, `${id}.dropped`);
/** The batch's byte size, carried in its file name (`-s<bytes>`); 0 for a name from before sizes were in it. */
const sizeOfName = (n: string): number => { const m = /-s(\d+)\.jsonl$/.exec(n); return m ? Number(m[1]) : 0; };
const ABANDONED_TMP_MS = 60_000;
let appendCount = 0;

const dirNames = (dir: string): string[] => { try { return readdirSync(dir); } catch { return []; } };

/**
 * Adds records for the session: each call writes its batch to a brand-new file (`.tmp`, then renamed to `.jsonl` so it
 * appears complete), so no file is ever written by two processes and no merge can read one half-way. No lock, so parallel
 * hooks never wait on each other. The records join the journal (and get their `seq`) at the next locked update, see
 * `mergePending`. Nothing happens for a session with no journal yet, or past the pending size cap; a failed write is
 * skipped: a lost record must not break a hook. Never throws.
 */
export function appendRecords(ctx: RepoContext, sessionId: string, recs: SessionRecord[]): void {
  if (recs.length === 0 || !sessionLogEnabled()) return;
  const dir = sessionsDir(ctx);
  const id = safeSessionId(sessionId);
  const stem = `${id}.rec.${String(Date.now()).padStart(13, "0")}-${process.pid}-${String(appendCount++).padStart(6, "0")}-${Math.random().toString(36).slice(2, 7)}`;
  try {
    if (!existsSync(join(dir, `${id}.json`))) return;
    // Both caps from one readdir and the names alone, never a stat per file: each batch file carries its byte size in its
    // name, so the pending size is a sum over names. Cost stays one short directory listing (at most MAX_PENDING_FILES
    // entries for this session) per append, however long the session runs without a merge.
    const body = recs.map((r) => JSON.stringify(r) + "\n").join("");
    let count = 0, pending = 0;
    for (const n of dirNames(dir)) if (n.startsWith(recPrefix(id)) && n.endsWith(".jsonl")) { count++; pending += sizeOfName(n); }
    if (count >= MAX_PENDING_FILES || pending > MAX_PENDING_BYTES) {
      try { appendFileSync(droppedFile(dir, id), `${recs.length}\n`); } catch { /* the count is best effort */ }
      return;
    }
    const tmp = join(dir, `${stem}.tmp`);
    writeFileSync(tmp, body);
    renameSync(tmp, join(dir, `${stem}-s${Buffer.byteLength(body)}.jsonl`));
  } catch { /* a lost record must not break a hook */ }
}

/**
 * Moves the session's appended records into `j` and returns the step that finishes the move, or null when nothing is
 * pending. Call it only under the journal lock (`updateJournal` does), then save `j`, and call the returned function only if
 * the save worked: it removes exactly the files that were read (a file that appeared meanwhile waits for the next merge). A
 * failed save leaves them and `next_seq` unsaved, so the retry hands the same `seq` to the same records.
 *
 * `seq` is assigned here, under the lock, not at append time: one serialised assigner keeps it increasing per epoch, where a
 * counter file would need a lock of its own. Files are read in name order (time, then process, then call), legacy files
 * first. A `.tmp` file is a batch still being written and is left alone, unless it is over a minute old (abandoned).
 */
export function mergePending(ctx: RepoContext, j: Journal): (() => void) | null {
  if (!sessionLogEnabled()) return null;
  const dir = sessionsDir(ctx);
  const id = safeSessionId(j.session_id);
  const names = dirNames(dir);
  const now = Date.now();
  for (const n of names) {
    if (!n.startsWith(recPrefix(id)) || !n.endsWith(".tmp")) continue;
    try { if (now - statSync(join(dir, n)).mtimeMs > ABANDONED_TMP_MS) unlinkSync(join(dir, n)); } catch { /* gone */ }
  }
  const files = [
    ...names.filter(LEGACY(id)).sort(),
    ...names.filter((n) => n.startsWith(recPrefix(id)) && n.endsWith(".jsonl")).sort(),
  ];
  // Dropped-record counts: the live file is renamed aside under the lock and read; an aside left by a failed save is read
  // first and the live file waits, so no count is read twice or lost.
  const dropAside = `${id}.dropped.merging`;
  let dropped = 0;
  if (!names.includes(dropAside) && names.includes(`${id}.dropped`)) try { renameSync(droppedFile(dir, id), join(dir, dropAside)); names.push(dropAside); } catch { /* gone */ }
  if (names.includes(dropAside)) {
    try { for (const l of readFileSync(join(dir, dropAside), "utf8").split("\n")) { const n = Number(l); if (Number.isInteger(n) && n > 0) dropped += n; } } catch { /* unreadable */ }
    if (dropped > 0) j.records_dropped = (j.records_dropped ?? 0) + dropped;
  }
  const aside = names.includes(dropAside) ? [dropAside] : [];
  if (files.length === 0 && aside.length === 0) return null;
  const recs: SessionRecord[] = [];
  for (const name of files) {
    let raw = "";
    try { raw = readFileSync(join(dir, name), "utf8"); } catch { /* unreadable: nothing to merge from it */ }
    for (const line of raw.split("\n")) {
      if (line === "") continue;
      try {
        const r = JSON.parse(line);
        if (r && typeof r.kind === "string" && typeof r.at === "string") recs.push(r as SessionRecord);
      } catch { /* a half-written line */ }
    }
  }
  stageRecords(j, recs);
  return () => { for (const name of [...files, ...aside]) try { unlinkSync(join(dir, name)); } catch { /* already gone */ } };
}

/** Merges every session's pending records into its journal; for the flush, which must see them all. */
function mergeAllPending(ctx: RepoContext): void {
  const ids = new Set<string>();
  for (const n of dirNames(sessionsDir(ctx))) {
    const m = /^([A-Za-z0-9_-]+)\.(?:rec\.[^.]+\.jsonl|dropped(?:\.merging)?|records\.jsonl(?:\..+\.merging)?)$/.exec(n);
    if (m) ids.add(m[1]!);
  }
  for (const id of ids) updateJournal(ctx, id, () => {});
}

/**
 * Records for the enrolled repo that holds `cwd`, appended to the journal the session already has there. Cheap by design,
 * it runs on every shell command: the repo comes from the cache file alone (no git, no hub call), and a folder without a
 * cache, or a session without a journal, gets nothing.
 */
export async function recordAtCwd(cwd: string, sessionId: string, recs: SessionRecord[]): Promise<void> {
  if (recs.length === 0 || !cwd) return;
  const root = rootOfDir(realPath(cwd));
  const ctx = root ? cachedContext(root) : null;
  if (ctx) appendRecords(ctx, sessionId, recs);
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

// ---- sending: a queue file beside the journals, flushed with the work-note outbox ----

/** The queue file is cut from the front (oldest first) past this size. */
export const MAX_QUEUE_BYTES = 1024 * 1024;
/** Records per request. */
export const BATCH_RECORDS = 200;
/** Bytes of records per request, so 200 long records do not make one huge body. */
const BATCH_BYTES = 1024 * 1024;

type Queued = { session: string; epoch?: string; seq: number; agent: string; project: string; repo: string; branch: string; head: string; rec: SessionRecord };

/** A short random id for one journal. */
export const newEpoch = (): string => crypto.randomUUID().replace(/-/g, "").slice(0, 16);

const queueFile = (ctx: RepoContext) => join(ctx.workdir, "session-outbox.jsonl");

/** The agent whose hook this process is: `--agent <id>`, else Claude Code (like the stop hook). */
function agentId(): string {
  const i = process.argv.indexOf("--agent");
  return i < 0 ? "claude-code" : (process.argv[i + 1] ?? "unknown");
}

/** Appends one line per record (seq = base + 1 + index). Never throws. */
function enqueueRecords(ctx: RepoContext, sessionId: string, epoch: string, base: number, recs: SessionRecord[]): void {
  try {
    const agent = agentId();
    const lines = recs.map((rec, i) => JSON.stringify({
      session: sessionId, epoch, seq: base + 1 + i, agent, project: ctx.cfg.project, repo: ctx.cfg.repo, branch: ctx.branch, head: ctx.head, rec,
    } satisfies Queued) + "\n").join("");
    const file = queueFile(ctx);
    withLock(`${file}.lock`, () => {
      appendFileSync(file, lines);
      if (statSync(file).size > MAX_QUEUE_BYTES) trimQueue(file, ctx);
      return true;
    });
  } catch { /* a lost record must not break a hook */ }
}

/** Drops the oldest lines until the file fits; written to a temp file and renamed. Call under the queue lock. */
function trimQueue(file: string, ctx: RepoContext): void {
  const lines = readFileSync(file, "utf8").split("\n").filter((l) => l !== "");
  let bytes = lines.reduce((n, l) => n + Buffer.byteLength(l) + 1, 0);
  let drop = 0;
  while (bytes > MAX_QUEUE_BYTES && drop < lines.length - 1) bytes -= Buffer.byteLength(lines[drop++]!) + 1;
  const tmp = `${file}.${process.pid}.tmp`;
  writeFileSync(tmp, lines.slice(drop).map((l) => l + "\n").join(""));
  renameSync(tmp, file);
  if (drop > 0) logSend(ctx, `outbox over its size limit, ${drop} oldest records dropped, ${lines.length - drop} kept`);
}

function readQueue(file: string): Queued[] {
  let raw: string;
  try { raw = readFileSync(file, "utf8"); } catch { return []; }
  const out: Queued[] = [];
  for (const line of raw.split("\n")) {
    if (line === "") continue;
    try {
      const q = JSON.parse(line) as Queued;
      if (typeof q.session === "string" && Number.isInteger(q.seq) && q.rec && typeof q.rec === "object") out.push(q);
    } catch { /* a half-written last line */ }
  }
  return out;
}

/** What identifies a queued record: the same four parts the hub keys on. */
const entryKey = (q: Queued): string => [q.agent, q.session, q.epoch ?? "", q.seq].join("\u0000");

/** Removes the sent entries, keeping everything queued since the queue was read. */
function dropSent(file: string, sent: Set<string>): void {
  withLock(`${file}.lock`, () => {
    const rest = readQueue(file).filter((q) => !sent.has(entryKey(q)));
    const tmp = `${file}.${process.pid}.tmp`;
    writeFileSync(tmp, rest.map((q) => JSON.stringify(q) + "\n").join(""));
    renameSync(tmp, file);
    return true;
  });
}

/**
 * Answers that retrying cannot fix: the body is too large (413) or not a usable request (400, 422). A bad single record does
 * not get here (the hub skips it and stores the rest); auth, rate and unknown-project answers keep the batch.
 */
const refused = (status: number | null): boolean => status === 400 || status === 413 || status === 422;

/** One line with counts only, never record text, in the repo's plugin log. */
function logSend(ctx: RepoContext, message: string): void {
  try { appendFileSync(join(ctx.workdir, "ctxhub.log"), `[${new Date().toISOString()}] session log: ${message}\n`); } catch { /* a log line is never worth a failure */ }
}

/**
 * Sends the queued records to the hub in batches of at most 200 (one session per request, in `seq` order) and returns how
 * many it accepted. A batch the hub does not take stays queued for the next flush; the hub skips a `seq` it already
 * holds, so a resend after a lost answer stores nothing twice. Stops at `deadline` (epoch ms).
 */
export async function flushRecords(ctx: RepoContext, deadline = Date.now() + 2000): Promise<number> {
  if (!sessionLogEnabled()) return 0;
  const file = queueFile(ctx);
  mergeAllPending(ctx); // appended records reach the queue before it is read
  const queued = readQueue(file);
  if (queued.length === 0) return 0;
  const groups = new Map<string, Queued[]>();
  for (const q of queued) {
    const key = [q.session, q.epoch ?? "", q.agent, q.project, q.repo, q.branch, q.head].join("\u0000");
    (groups.get(key) ?? groups.set(key, []).get(key)!).push(q);
  }
  const done = new Set<string>();
  let accepted = 0;
  outer: for (const items of groups.values()) {
    items.sort((a, b) => a.seq - b.seq);
    for (let at = 0; at < items.length;) {
      const left = deadline - Date.now();
      if (left <= 0) break outer;
      let end = at, bytes = 0;
      while (end < items.length && end - at < BATCH_RECORDS && (end === at || bytes + JSON.stringify(items[end]!.rec).length <= BATCH_BYTES)) {
        bytes += JSON.stringify(items[end]!.rec).length;
        end++;
      }
      const batch = items.slice(at, end);
      const f = batch[0]!;
      const body = {
        agent: f.agent, session: f.session, project: f.project, repo: f.repo, branch: f.branch, head: f.head,
        records: batch.map((q) => ({ ...q.rec, seq: q.seq, epoch: q.epoch ?? "" })),
      };
      const res = await hubCall<{ stored?: number; duplicates?: number; rejected?: number }>("POST", "/api/session/records", body, left);
      if (res.body !== null) {
        accepted += batch.length;
        if (res.body.rejected) logSend(ctx, `${res.body.rejected} of ${batch.length} records refused by the hub`);
      }
      else if (res.status === null) break outer; // no answer at all: the hub is down, the rest waits for the next flush
      else if (!refused(res.status)) break; // hub busy or not allowing this one: keep this and the rest of the session for later
      if (res.body === null) logSend(ctx, `batch of ${batch.length} records dropped, hub answered ${res.status}`);
      for (const q of batch) done.add(entryKey(q));
      at = end;
    }
  }
  if (done.size > 0) try { dropSent(file, done); } catch { /* sent twice at worst, and the hub ignores repeats */ }
  return accepted;
}
