#!/usr/bin/env bun
/**
 * Stop hook: when the repo has commits newer than the last session note, block the stop once and
 * ask the agent to write a note for BAs (templates/summary.md) and submit it with hub_submit.
 * `<workdir>/last-note` holds the commit of the last note; the first run only records HEAD.
 * Silent (exit 0, no output) outside a git repo, without ctxhub.json, and on any error.
 * For every repo the session touched (at most five per stop) it also submits the pending work note and, at most every
 * 30 minutes per repo, asks for a new one (core/events/stop.ts); all asks go into one block.
 * With `stop_hook_active` (or what the adapter's `stopContinued` says) it only submits the pending notes.
 * Imports only from plugin/; the engine's secret scan is loaded through install_dir.
 */
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { ADAPTERS, type AgentAdapter } from "../core/adapters.ts";
import { recordSignals } from "../core/events/record.ts";
import { stopWork, workNoteAskFor, type DueNote } from "../core/events/stop.ts";
import { NO_SESSION } from "../core/events/session-start.ts";
import { folderRoot } from "../core/repo.ts";

/** `--agent <id>` picks the adapter; without it this is the Claude Code registration (hooks.json, `Stop`). */
const agentArg = process.argv.indexOf("--agent");
const ADAPTER: AgentAdapter | undefined = agentArg < 0 ? ADAPTERS["claude-code"] : ADAPTERS[process.argv[agentArg + 1] ?? ""];
const TEMPLATE = resolve(import.meta.dir, "..", "templates", "summary.md");
/** Whole-run budget: the hub is down or slow, the hook still ends before the 2 seconds R17 allows. */
const BUDGET_MS = 1700;
const COMMIT =/^[0-9a-f]{40}$/;
const NOTE_RULE =
  "Chỉ dựa trên commit/diff và việc đã làm; không trích nguyên văn hội thoại; không chép token, mật khẩu hay dữ liệu bệnh nhân.";

/** Trimmed stdout, or undefined when git fails. */
async function git(cwd: string, args: string[]): Promise<string | undefined> {
  const proc = Bun.spawn(["git", "-C", cwd, ...args], { stdout: "pipe", stderr: "ignore", stdin: "ignore" });
  const [out, code] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
  return code === 0 ? out.trim() : undefined;
}

const shq = (s: string): string => `'${s.replaceAll("'", `'\\''`)}'`;

/** Same rule as the engine: last segment of the origin URL, else ctxhub.json `repo`, else the folder name. */
async function repoName(root: string, cfgRepo: unknown): Promise<string> {
  const last = (await git(root, ["config", "--get", "remote.origin.url"]))?.split(/[/:]/).filter(Boolean).pop();
  if (last) return last.replace(/\.git$/, "");
  return typeof cfgRepo === "string" && cfgRepo ? cfgRepo : basename(root);
}


/** The ask for a session-note for BAs when the repo has commits newer than the last one. */
async function baNoteReason(cwd: string): Promise<string | undefined> {
  if (folderRoot(cwd)) return; // a folder has no commits and no git to ask
  const root = await git(cwd, ["rev-parse", "--show-toplevel"]);
  if (!root || !existsSync(join(root, "ctxhub.json"))) return;
  const cfg = JSON.parse(readFileSync(join(root, "ctxhub.json"), "utf8"));
  const head = await git(root, ["rev-parse", "HEAD"]);
  if (!head) return;

  const workdir = resolve(process.env.CTXHUB_WORKDIR || join(root, ".ctxhub"));
  const lastNote = join(workdir, "last-note");
  if (!existsSync(lastNote)) {
    mkdirSync(workdir, { recursive: true });
    writeFileSync(lastNote, head + "\n");
    return;
  }
  const last = readFileSync(lastNote, "utf8").trim();
  if (last === head) return;
  // anything but a full hash counts as unknown: block once and let the agent overwrite it
  const newer = COMMIT.test(last) ? await git(root, ["rev-list", `${last}..HEAD`]) : undefined;
  if (newer === "") return; // HEAD is behind the last note: nothing new
  const logCmd = newer === undefined ? "git log --oneline -20" : `git log --oneline ${last}..HEAD`;

  const call = {
    kind: "session-note",
    project: typeof cfg.project === "string" && cfg.project ? cfg.project : basename(root),
    repo: await repoName(root, cfg.repo),
    branch: (await git(root, ["rev-parse", "--abbrev-ref", "HEAD"])) ?? "",
    commit: head,
    text: "<nội dung ghi chú>",
  };
  const reason = [
    "Phiên này có commit mới chưa có ghi chú cuối phiên cho BA. Trước khi dừng, hãy:",
    `1. Xem các commit mới (${logCmd}) và viết ghi chú theo mẫu ${TEMPLATE}: đủ 6 mục, ngôn ngữ nghiệp vụ.`,
    `   ${NOTE_RULE}`,
    `2. Gọi tool MCP hub_submit với: ${JSON.stringify(call)} (text là toàn bộ ghi chú).`,
    `3. Chỉ sau khi đã gọi hub_submit (kể cả khi lỗi), ghi last-note: echo ${head} > ${shq(lastNote)}`,
    "4. Nếu nộp thất bại, báo cho người dùng lý do thất bại.",
  ].join("\n");
  return reason;
}

type Outcome = { out?: string; flush: () => Promise<void> };
const NOTHING_TO_SEND = async () => {};

/**
 * One block for both asks; with `stop_hook_active` the hook only queues the pending notes and lets the agent stop.
 * The queued notes are sent after the block is decided (`flush`), so a slow hub never costs the ask.
 */
async function main(): Promise<Outcome> {
  if (!ADAPTER) return { flush: NOTHING_TO_SEND }; // an agent this plugin does not know: stay silent
  const input = JSON.parse((await Bun.stdin.text()) || "{}");
  const cwd = typeof input.cwd === "string" ? input.cwd : ADAPTER.cwd(input) || process.cwd();
  const active = ADAPTER.stopContinued ? ADAPTER.stopContinued(input) : input.stop_hook_active === true;
  await recordSignals(ADAPTER, input, true).catch(() => {}); // the answer's last paragraph, before the ask below
  let work: { due: DueNote[]; flush: () => Promise<void> } = { due: [], flush: NOTHING_TO_SEND };
  try {
    const sessionId = ADAPTER.sessionId(input) || NO_SESSION;
    work = await stopWork(cwd, sessionId, active, new Date(), ADAPTER.id);
  } catch { /* the BA note below does not depend on the work note */ }
  if (active) return { flush: work.flush };
  const ba = await baNoteReason(cwd);
  // no await from here on: the repos named in the ask are marked only when the block is printed
  const reasons = [workNoteAskFor(work.due, new Date()), ba].filter((r): r is string => !!r);
  return { out: reasons.length ? ADAPTER.block(reasons.join("\n\n")) : undefined, flush: work.flush };
}

const started = Date.now();
const budgetLeft = <T>(p: Promise<T>, fallback: T): Promise<T> =>
  Promise.race([p, new Promise<T>((r) => setTimeout(() => r(fallback), Math.max(0, BUDGET_MS - (Date.now() - started))))]);

try {
  const { out, flush } = await budgetLeft(main(), { flush: NOTHING_TO_SEND });
  if (out) console.log(out);
  await budgetLeft(flush().catch(() => {}), undefined); // what is not sent stays queued in the outbox
} catch {
  // a hook must never break the session
}
process.exit(0);
