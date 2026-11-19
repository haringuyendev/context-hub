import { appendFileSync, closeSync, existsSync, mkdirSync, openSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import type { AgentAdapter } from "../adapters.ts";
import { readConfig } from "../config.ts";
import { hub } from "../hub.ts";
import { frameItems, ownLabel, type FrameLine } from "../frame.ts";
import { loadJournal, outboxFlush, startJournal, updateJournal } from "../journal.ts";
import { pendingNoteFile } from "./stop.ts";
import { renderState } from "../render.ts";
import { ensureServer } from "../server.ts";
import { cachedContext, gitQuick, resolveRepo, type RepoContext } from "../repo.ts";
import { sessionLogEnabled } from "../session-log.ts";
import { handoffShown, markHandoffShown, markStateShown, nextCompaction, sessionRoots, touchRepo } from "../session-index.ts";
import type { SourceLabel } from "../session-log.ts";
import type { RepoStateView } from "../types.ts";

export const NO_SESSION = "no-session";
const HOOK_FILE = resolve(import.meta.dir, "..", "..", "hooks", "hook.ts");
const JOB_MS = 5 * 60 * 1000; // an index job running longer than this is taken for dead
const FOLDER_INDEX_MAX_AGE_MS = 24 * 60 * 60 * 1000; // a folder has no commit to compare, so its index is renewed by age
const lockFile = (workdir: string) => join(workdir, "indexing.json");
const lastIndexFile = (workdir: string) => join(workdir, "last-index.json");

function readJson<T>(file: string): T | null {
  try {
    return JSON.parse(readFileSync(file, "utf8")) as T;
  } catch {
    return null;
  }
}

/** Starts the detached index job for `ctx.head` unless one for the same commit is already running. */
function ensureIndexJob(ctx: RepoContext): void {
  const lock = readJson<{ head: string; at: number }>(lockFile(ctx.workdir));
  if (lock && lock.head === ctx.head && Date.now() - lock.at < JOB_MS) return;
  try {
    mkdirSync(ctx.workdir, { recursive: true });
    writeFileSync(lockFile(ctx.workdir), JSON.stringify({ head: ctx.head, at: Date.now() }));
    const job = Bun.spawn([process.execPath, HOOK_FILE, "--index-job", ctx.root, ctx.head], {
      cwd: ctx.root, detached: true, stdin: "ignore", stdout: "ignore", stderr: "ignore",
    });
    job.unref();
  } catch { /* no index job is no reason to fail a hook */ }
}

/** The body of the detached process: index, submit, then say how it went in `last-index.json`. */
export async function runIndexJob(root: string, head: string): Promise<void> {
  const workdir = process.env.CTXHUB_WORKDIR || join(root, ".ctxhub");
  const cfg = readConfig();
  let ok = false;
  try {
    // a folder (no .git) has no git directory and no git process: its log sits in the workdir
    const gitDir = existsSync(join(root, ".git")) ? await gitQuick(root, ["rev-parse", "--absolute-git-dir"]) : null;
    mkdirSync(gitDir ?? workdir, { recursive: true });
    const log = openSync(join(gitDir ?? workdir, "ctxhub.log"), "a");
    try {
      appendFileSync(log, `\n[${new Date().toISOString()}] index ${head}\n`);
      if (cfg?.install_dir) {
        const cli = join(cfg.install_dir, "engine", "cli.ts");
        const step = async (cmd: string) => {
          const proc = Bun.spawn([process.execPath, cli, cmd, "--repo", root], {
            env: { ...process.env, CTXHUB_URL: cfg.server_url }, stdin: "ignore", stdout: log, stderr: log, timeout: JOB_MS,
          });
          return (await proc.exited) === 0;
        };
        ok = (await step("run")) && (await step("submit"));
      } else {
        appendFileSync(log, "no install_dir in the plugin config\n");
      }
    } finally {
      closeSync(log);
    }
  } catch { /* reported as ok: false */ }
  try {
    mkdirSync(workdir, { recursive: true });
    writeFileSync(lastIndexFile(workdir), JSON.stringify({ commit: head, ok, at: new Date().toISOString() }));
    rmSync(lockFile(workdir), { force: true });
  } catch { /* nothing left to report to */ }
}

/** The index lines of the state block, and the job started when the hub holds an older commit than this checkout. */
function indexNotice(ctx: RepoContext, state: RepoStateView): string | null {
  if (ctx.git === false) { // no commit to compare: index again when there is no index or the last one is a day old
    const at = state.index ? Date.parse(state.index.submitted_at) : NaN;
    if (Number.isFinite(at) && Date.now() - at < FOLDER_INDEX_MAX_AGE_MS) return null;
    const last = readJson<{ ok: boolean }>(lastIndexFile(ctx.workdir));
    ensureIndexJob(ctx);
    return [
      "index: đang cập nhật index của thư mục",
      ...(last?.ok === false ? ["index: cập nhật lần gần nhất thất bại (xem ctxhub.log trong thư mục .ctxhub)"] : []),
    ].join("\n");
  }
  if (!ctx.head || state.index?.commit === ctx.head) return null;
  const last = readJson<{ commit: string; ok: boolean }>(lastIndexFile(ctx.workdir));
  ensureIndexJob(ctx);
  return [
    `index: đang cập nhật index cho commit ${ctx.head.slice(0, 8)}`,
    ...(last?.ok === false ? [`index: cập nhật lần gần nhất thất bại (commit ${String(last.commit).slice(0, 8)}, xem ctxhub.log trong thư mục git)`] : []),
  ].join("\n");
}

/** Where a line of the hub's handoff packet came from: what the person asked or ruled, what the agent decided, or what a tool ran. */
function handoffLabel(line: string): SourceLabel {
  if (/^(Yêu cầu|Chỉ dẫn)/.test(line)) return "human";
  if (/^(Quyết định|File đang làm|Lời cuối)/.test(line)) return "agent";
  return "tool";
}

/**
 * The packet as framed lines. The server labels only the records of its tail (after "Lời cuối:"), so only there is a
 * leading label kept (as the line's label, not as text); every other line is labelled by what it starts with.
 */
export function handoffLines(title: string, packet: string): FrameLine[] {
  let inTail = false;
  let tailLabel: SourceLabel = "tool"; // the label of the tail record a continuation line belongs to
  return [title, ...packet.split(/\r?\n/)].map((text, i): FrameLine => {
    if (i > 0 && !inTail && text === "Lời cuối:") { inTail = true; return { label: "tool", text }; }
    if (!inTail) return { label: handoffLabel(text), text };
    const own = ownLabel(text);
    if (own) tailLabel = own.label;
    return own ?? { label: tailLabel, text };
  });
}

/** After a compaction the session no longer holds what the hub showed earlier: forget the items and file hints, in this repo and every repo the session touched. */
function resetShown(ctx: RepoContext, sessionId: string): void {
  const all = new Map<string, RepoContext>([[ctx.root, ctx]]);
  for (const r of sessionRoots(sessionId)) {
    const c = cachedContext(r.root);
    if (c && !all.has(c.root)) all.set(c.root, c);
  }
  for (const c of all.values()) {
    if (!loadJournal(c, sessionId)) continue;
    updateJournal(c, sessionId, (j) => { j.injected = []; j.file_hinted = []; });
  }
}

/** The wait for a local hub that is down; what is left of the hook's whole-run budget goes to the hub calls, so this never adds to it. */
const SERVER_WAIT_MS = 1000;

export async function onSessionStart(a: AgentAdapter, input: any): Promise<string | null> {
  const hubConfig = readConfig();
  if (hubConfig) await ensureServer(hubConfig, SERVER_WAIT_MS); // before resolveRepo, which asks the hub which repo this is
  const ctx = await resolveRepo(a.cwd(input));
  if (!ctx) return null;
  const sessionId = a.sessionId(input) || NO_SESSION;
  touchRepo(sessionId, ctx.root, new Date()); // a touch in the session folder's own repo never shows a block again
  await startJournal(ctx, sessionId);
  await outboxFlush(ctx);
  const compacted = a.compacted?.(input) === true;
  // a compaction is its own event: it earns the session's own packet once; any other start earns the previous session's once
  if (compacted) resetShown(ctx, sessionId); // the compaction dropped what was shown: it may be shown again
  const kind = compacted ? `compact:${nextCompaction(sessionId)}` : "previous";
  const handoff = !sessionLogEnabled() || sessionId === NO_SESSION || handoffShown(sessionId, kind) ? undefined : { kind, self: compacted, agent: a.id };
  const block = await repoStateBlock(ctx, sessionId, handoff);
  if (!block) return null;
  markStateShown(sessionId, ctx.root);
  return a.context("session_start", block);
}

/** The packet a session start asks the hub for: `self` is the session's own (after a compaction), else the latest other session's. */
export type HandoffAsk = { kind: string; self: boolean; agent: string };
/** The packet is rendered by the hub within this many bytes, and the state block shares 4,096 with it. */
const PACKET_BYTES = 2048;
/** What the server is asked to render: the frame, its labels and the title line take the rest of the 2,048. */
const PACKET_ASK_BYTES = 1536;

async function fetchPacket(ctx: RepoContext, sessionId: string, ask: HandoffAsk): Promise<string | null> {
  const query = new URLSearchParams({
    project: ctx.cfg.project, repo: ctx.cfg.repo, branch: ctx.branch, agent: ask.agent, agent_session: sessionId, max_bytes: String(PACKET_ASK_BYTES),
  });
  if (ctx.head) query.set("head", ctx.head);
  if (ask.self) query.set("self", "1");
  const found = await hub<{ text?: unknown }>("GET", `/api/handoff?${query}`);
  return typeof found?.text === "string" && found.text.trim() ? found.text : null;
}

/**
 * The state block a session start in this repo shows (with this session's note file line), starting the background
 * index job when the hub's index is behind. Null when the hub does not answer. With `handoff`, the packet is asked in
 * parallel with the state (no extra wait) and follows the state, which gives up room for it; no packet is no error.
 */
export async function repoStateBlock(ctx: RepoContext, sessionId: string, handoff?: HandoffAsk): Promise<string | null> {
  const query = new URLSearchParams({ project: ctx.cfg.project, repo: ctx.cfg.repo, branch: ctx.branch });
  const [state, packet] = await Promise.all([
    hub<RepoStateView>("GET", `/api/state?${query}`),
    handoff ? fetchPacket(ctx, sessionId, handoff) : Promise.resolve(null),
  ]);
  if (!state) return null;
  const title = `${handoff?.self ? "Gói chuyển giao của chính phiên này (trước khi nén ngữ cảnh)" : "Gói chuyển giao của phiên trước"}:`;
  const section = packet
    ? frameItems("handoff", handoffLines(title, packet), PACKET_BYTES, "", 1)
    : null;
  const reserve = section ? Buffer.byteLength(section) + 2 : 0;
  const block = await renderState(ctx, state, indexNotice(ctx, state), pendingNoteFile(ctx, sessionId), reserve);
  if (!section) return block;
  markHandoffShown(sessionId, handoff!.kind);
  return `${block}\n\n${section}`;
}
