import { openSync, closeSync, readSync, readFileSync, realpathSync, statSync } from "node:fs";
import { resolve } from "node:path";
import type { ToolCtx } from "../local-tools.ts";
import { isInside } from "../sandbox-policy.ts";
import { isSensitivePath } from "../session-log.ts";
import { reportUsage } from "../usage.ts";
import { byteLen, fail, ok, str, type ToolResult } from "./result.ts";

export const INDEX_MAX_BYTES = 50 * 1024 * 1024;
const LABEL_SHOWN = 200;
const BINARY_SNIFF = 8192;

export type IndexArgs = { path?: string; text?: string; label: string };

/** The first bytes of a file hold a NUL: treat as binary. */
function looksBinary(file: string): boolean {
  const fd = openSync(file, "r");
  try {
    const buf = Buffer.alloc(BINARY_SNIFF);
    const n = readSync(fd, buf, 0, BINARY_SNIFF, 0);
    return buf.subarray(0, n).includes(0);
  } finally {
    closeSync(fd);
  }
}

/** The file text, or a Vietnamese refusal. Checks the real path (symlinks followed) for location, secret name, kind, size and binary content. */
export function readProjectFile(asked: string, ctx: Pick<ToolCtx, "cwd" | "projectDir">): { text: string } | { error: string } {
  const joined = resolve(ctx.cwd, asked);
  if (isSensitivePath(joined)) return { error: "từ chối: file chứa secret" };
  if (!isInside(joined, ctx.projectDir)) return { error: "path phải nằm trong thư mục dự án" };
  let real: string;
  try { real = realpathSync(joined); } catch { return { error: "không tìm thấy file" }; }
  if (!isInside(real, ctx.projectDir)) return { error: "path phải nằm trong thư mục dự án" };
  if (isSensitivePath(real)) return { error: "từ chối: file chứa secret" };
  try {
    const st = statSync(real);
    if (!st.isFile()) return { error: "path không phải file" };
    if (st.size > INDEX_MAX_BYTES) return { error: "file lớn hơn 50 MB" };
    if (looksBinary(real)) return { error: "file nhị phân, không cất được" };
    const buf = readFileSync(real);
    if (buf.length > INDEX_MAX_BYTES) return { error: "file lớn hơn 50 MB" };
    return { text: buf.toString("utf8") };
  } catch {
    return { error: "không đọc được file" };
  }
}

export async function indexTool(args: IndexArgs, ctx: ToolCtx): Promise<ToolResult> {
  const label = str(args.label)?.trim();
  if (!label) return fail("thiếu label");
  const path = str(args.path);
  const text = str(args.text);
  if ((path === undefined) === (text === undefined)) return fail("truyền đúng một trong path hoặc text");
  if (path !== undefined && path.trim() === "") return fail("path rỗng");

  let content: string;
  if (path !== undefined) {
    const r = readProjectFile(path, ctx);
    if ("error" in r) return fail(r.error);
    content = r.text;
  } else {
    content = text!;
    if (byteLen(content) > INDEX_MAX_BYTES) return fail("text lớn hơn 50 MB");
  }
  if (content === "") return fail("không có nội dung để cất");

  const s = ctx.store();
  if (!s) return fail("không mở được kho output cục bộ");
  try {
    const bytes = byteLen(content);
    const put = await s.put({ session: ctx.session, label, text: content, kind: path !== undefined ? "file" : "text" });
    if (!put) return fail("không cất được: bộ che secret chưa sẵn sàng");
    const shown = [...label].slice(0, LABEL_SHOWN).join("");
    const reply = JSON.stringify({ id: put.id, label: shown, chunks: put.chunks, bytes });
    reportUsage("hub_index", byteLen(reply), bytes);
    try { s.recordUsage({ session: ctx.session, tool: "hub_index", served: byteLen(reply), source: bytes }); } catch { /* best effort */ }
    return ok(reply);
  } catch (e) {
    return fail(e instanceof Error ? e.message : "hub_index lỗi");
  }
}
