#!/usr/bin/env bun
/**
 * Stop hook: when the repo has commits newer than the last session note, block the stop once and
 * ask the agent to write a note for BAs (templates/summary.md) and submit it with hub_submit.
 * `<workdir>/last-note` holds the commit of the last note; the first run only records HEAD.
 * Silent (exit 0, no output) outside a git repo, without ctxhub.json, and on any error.
 * Self-contained: the installed plugin may not ship engine/ or src/.
 */
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";

const TEMPLATE = resolve(import.meta.dir, "..", "templates", "summary.md");
const COMMIT = /^[0-9a-f]{40}$/;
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

async function main(): Promise<string | undefined> {
  const input = JSON.parse((await Bun.stdin.text()) || "{}");
  if (input.stop_hook_active === true) return;
  const cwd = typeof input.cwd === "string" ? input.cwd : process.cwd();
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
  return JSON.stringify({ decision: "block", reason });
}

try {
  const out = await main();
  if (out) console.log(out);
} catch {
  // a hook must never break the session
}
process.exit(0);
