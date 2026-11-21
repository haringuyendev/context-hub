import { createHash } from "node:crypto";
import { statSync } from "node:fs";
import { resolve } from "node:path";
import { bashRuleFor } from "../bash-rules.ts";
import type { ToolCtx } from "../local-tools.ts";
import { reportUsage } from "../usage.ts";
import { isInside } from "../sandbox-policy.ts";
import { buildExcerpt } from "../sandbox-run.ts";
import { runScript, type Language } from "../script-run.ts";
import { isSensitiveCommand } from "../session-log.ts";
import { byteLen, fail, ok, str, type ToolResult } from "./result.ts";

const REPLY_LIMIT = 4096;
const FIND_BYTES = 256 * 1024;
// the first line goes to the store whole (capped only to bound memory): it masks secrets, then cuts the label
const LINE_CAP = 4000;
const LANGUAGES: readonly string[] = ["shell", "javascript", "typescript"];

export type ExecArgs = { language: Language; code: string; intent?: string; cwd?: string; timeout_ms?: number };
type Reply = { id?: string; exit_code: number; bytes: number; stored: boolean; excerpt: string; more?: string };

/** The Vietnamese refusal for a shell snippet (Bash deny/ask rule, secret file), or null when it may run. */
export function checkShell(code: string, ctx: ToolCtx): string | null {
  const rule = bashRuleFor(code, ctx.cwd, undefined, ctx.projectDir);
  if (rule === "deny") return "từ chối: lệnh bị cấm bởi luật Bash trong settings";
  if (rule === "ask") return "lệnh cần anh xác nhận: chạy bằng Bash để Claude Code hỏi anh";
  if (isSensitiveCommand(code)) return "từ chối: file chứa secret";
  return null;
}

/** The directory a tool runs in: the asked cwd (inside the project, must exist) or the start directory; or an error text. */
export function resolveCwd(askedCwd: unknown, ctx: ToolCtx): string | { error: string } {
  if (askedCwd === undefined || askedCwd === "") return ctx.cwd;
  const asked = typeof askedCwd === "string" ? resolve(ctx.cwd, askedCwd) : "";
  try { if (!asked || !statSync(asked).isDirectory()) throw new Error("not a directory"); } catch { return { error: "cwd không tồn tại hoặc không phải thư mục" }; }
  if (!isInside(asked, ctx.projectDir)) return { error: "cwd phải nằm trong thư mục dự án" };
  return asked;
}

/** A short name for the stored output: language, a fingerprint of the code and its first line; never the whole script. */
function execLabel(language: string, code: string): string {
  const fp = createHash("sha256").update(code).digest("hex").slice(0, 8);
  return `hub_exec ${language} [${fp}] ${(code.trim().split(/\r\n|\r|\n/)[0] ?? "").slice(0, LINE_CAP)}`;
}

const size = (r: Reply) => byteLen(JSON.stringify(r));

/** Excerpt that makes the whole JSON reply fit the limit (escaping can inflate it, so the budget shrinks until it does). */
function fitExcerpt(base: Reply, text: string, intent: string, limit: number, pool?: string[]): string {
  let budget = limit - size(base);
  for (let i = 0; i < 12 && budget > 0; i++) {
    const excerpt = buildExcerpt(text, intent, budget, pool);
    const over = size({ ...base, excerpt }) - limit;
    if (over <= 0) return excerpt;
    budget -= over + 1;
  }
  return "";
}

export async function execTool(args: ExecArgs, ctx: ToolCtx): Promise<ToolResult> {
  const language = str(args.language);
  const code = str(args.code);
  if (!language || !LANGUAGES.includes(language)) return fail("language phải là shell, javascript hoặc typescript");
  if (!code || code.trim() === "") return fail("thiếu code");

  const dir = resolveCwd(args.cwd, ctx);
  if (typeof dir !== "string") return fail(dir.error);
  const cwd = dir;
  if (language === "shell") {
    const refusal = checkShell(code, ctx);
    if (refusal) return fail(refusal);
  }
  const s = ctx.store();
  if (!s) return fail("không mở được kho output cục bộ");

  try {
    const timeoutMs = typeof args.timeout_ms === "number" ? args.timeout_ms : undefined;
    const r = await runScript({ language: language as Language, code, cwd, timeoutMs, projectDir: ctx.projectDir, session: ctx.session });
    const bytes = byteLen(r.output);
    const limit = Math.min(ctx.replyLimit ?? REPLY_LIMIT, REPLY_LIMIT);
    const small: Reply = { exit_code: r.exit_code, bytes, stored: false, excerpt: r.output };
    let reply = small;
    if (bytes > limit || size(small) > limit) {
      const put = await s.put({ session: ctx.session, label: execLabel(language, code), text: r.output, kind: "exec" });
      const intent = str(args.intent)?.trim() ?? "";
      const base: Reply = { exit_code: r.exit_code, bytes, stored: put !== null, excerpt: "" };
      if (put) {
        base.id = put.id;
        base.more = `hub_find_output(${JSON.stringify({ q: intent || "error", id: put.id })})`;
      }
      let pool: string[] | undefined;
      let wanted = intent;
      if (put && intent) {
        try { pool = s.find(intent, { id: put.id, maxBytes: FIND_BYTES }).hits.flatMap((h) => h.text.split("\n")); } catch { wanted = ""; } // find failed: head, errors, tail
      }
      reply = { ...base, excerpt: fitExcerpt(base, r.output, wanted, limit, pool) };
    }
    const text = JSON.stringify(reply);
    if (byteLen(text) > limit) {
      return fail(reply.id ? `kết quả vượt giới hạn trả lời; output đã cất, id: ${reply.id}. Tìm bằng hub_find_output({"q":"…","id":"${reply.id}"})` : "kết quả vượt giới hạn trả lời");
    }
    reportUsage("hub_exec", byteLen(text), bytes);
    try { s.recordUsage({ session: ctx.session, tool: "hub_exec", served: byteLen(text), source: bytes }); } catch { /* best effort */ }
    return ok(text);
  } catch (e) {
    return fail(e instanceof Error ? e.message : "hub_exec lỗi");
  }
}
