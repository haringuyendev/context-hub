// hub_stats, hub_doctor, hub_purge: what the tools saved, whether the setup works, and a confirmed way to empty the store.
import { Database } from "bun:sqlite";
import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import { configDir, readConfig, readToken } from "../config.ts";
import type { ToolCtx } from "../local-tools.ts";
import { rootOfDir } from "../repo.ts";
import { contextModeOn } from "../sandbox-config.ts";
import type { UsageRow } from "../output-store.ts";
import { fail, ok, type ToolResult } from "./result.ts";

const DAY_MS = 86_400_000;
const PREFIX = "mcp__plugin_medviet-context-hub_context-hub__";
export const DOCTOR_ALLOW = ["hub_find_output", "hub_resume", "hub_stats", "hub_doctor", "hub_index"].map((n) => PREFIX + n);
const HUB_PLUGIN = "medviet-context-hub@";

// ---------------------------------------------------------------- stats

/** Share of the source bytes that stayed out of the agent's context. */
const kept = (served: number, source: number): string => (source > 0 ? `${Math.max(0, Math.round((1 - served / source) * 100))}%` : "-");

function usageLines(title: string, rows: UsageRow[]): string[] {
  if (!rows.length) return [`${title}: chưa có lượt gọi`];
  const lines = [`${title}:`];
  for (const r of rows) lines.push(`  ${r.tool}: ${r.calls} lượt, gốc ${r.source} B, agent nhận ${r.served} B, giữ lại ${kept(r.served, r.source)}`);
  const sum = rows.reduce((a, r) => ({ calls: a.calls + r.calls, served: a.served + r.served, source: a.source + r.source }), { calls: 0, served: 0, source: 0 });
  lines.push(`  tổng: ${sum.calls} lượt, gốc ${sum.source} B, agent nhận ${sum.served} B, giữ lại ${kept(sum.served, sum.source)}`);
  return lines;
}

/** Local numbers only. The hub has no per-user usage mode, so the server line says so instead of guessing or merging. */
export async function statsTool(_args: object, ctx: ToolCtx): Promise<ToolResult> {
  const s = ctx.store();
  if (!s) return fail("không mở được kho output cục bộ");
  try {
    const lines = [
      `id phiên này: ${ctx.session} (hub_purge session: "current" xóa output của phiên này)`,
      ...usageLines("phiên này", s.usageSince(0, ctx.session)),
      ...usageLines("7 ngày", s.usageSince(Date.now() - 7 * DAY_MS)),
    ];
    const st = s.stats();
    const kinds = Object.entries(st.byKind).map(([k, n]) => `${k} ${n}`).join(", ");
    lines.push(`kho: ${st.outputs} mục, ${st.bytes} B${kinds ? ` (${kinds})` : ""}`);
    lines.push("server: không có (hub chưa có thống kê theo người dùng; số trên là của máy này, không cộng với server)");
    return ok(lines.join("\n"));
  } catch {
    return fail("đọc thống kê lỗi");
  }
}

// ---------------------------------------------------------------- doctor

function readJson(file: string): any {
  try { return JSON.parse(readFileSync(file, "utf8")); } catch { return null; }
}

async function reachable(serverUrl: string): Promise<boolean> {
  try {
    const res = await fetch(serverUrl.replace(/\/+$/, "") + "/health", { signal: AbortSignal.timeout(2000) });
    res.body?.cancel().catch(() => {});
    return res.ok;
  } catch {
    return false;
  }
}

function fts5Works(): boolean {
  try {
    const db = new Database(":memory:");
    try { db.run("CREATE VIRTUAL TABLE t USING fts5(x)"); return true; } finally { db.close(); }
  } catch { return false; }
}

export async function doctorTool(_args: object, ctx: ToolCtx, home: string = homedir()): Promise<ToolResult> {
  const cfg = readConfig();
  const install = cfg?.install_dir || resolve(import.meta.dir, "..", "..", "..");
  const init = `bun ${install}/src/admin.ts init`;
  const root = rootOfDir(ctx.projectDir) ?? ctx.projectDir;
  const files = [join(home, ".claude", "settings.json"), join(home, ".claude", "settings.local.json"), join(root, ".claude", "settings.json"), join(root, ".claude", "settings.local.json")];
  const settings = files.map(readJson).filter((j) => j && typeof j === "object");
  const lines: string[] = [];

  const token = readToken();
  if (!cfg) lines.push(`LỖI cấu hình + token: không đọc được ${join(configDir(), "config.json")}: ${init}`);
  else if (!token) lines.push(`LỖI cấu hình + token: thiếu token trong ${join(configDir(), "token")}: ${init}`);
  else lines.push("ĐẠT cấu hình + token");

  if (!cfg) lines.push(`LỖI hub tới được: chưa có server_url: ${init}`);
  else if (await reachable(cfg.server_url)) lines.push("ĐẠT hub tới được");
  else if (cfg.mode === "local") lines.push(`LỖI hub tới được: ${cfg.server_url} không trả lời: mở phiên Claude Code mới (plugin tự bật server local) hoặc chạy bun ${install}/src/server.ts`);
  else lines.push(`LỖI hub tới được: ${cfg.server_url} không trả lời: kiểm tra: bun -e 'fetch("${cfg.server_url}/health").then(r=>console.log(r.status))'; nếu sai thì sửa server_url trong ${join(configDir(), "config.json")}`);

  const store = ctx.store();
  if (!store) lines.push(`LỖI kho mở được + FTS5: không mở được ${join(configDir(), "sandbox", "outputs.db")}: chạy \`rm -rf ${join(configDir(), "sandbox")}\` rồi gọi lại hub_doctor`);
  else if (!fts5Works()) lines.push("LỖI kho mở được + FTS5: bản SQLite của Bun không có FTS5: cập nhật Bun bằng `bun upgrade`");
  else lines.push("ĐẠT kho mở được + FTS5");

  const plugins = (j: any) => (j.enabledPlugins && typeof j.enabledPlugins === "object" ? Object.entries(j.enabledPlugins) : []);
  if (settings.some((j) => plugins(j).some(([k, v]) => k.startsWith(HUB_PLUGIN) && v === true))) lines.push("ĐẠT hook hub đã bật");
  else lines.push("LỖI hook hub: plugin chưa bật trong enabledPlugins: claude plugin enable medviet-context-hub@context-hub");

  const allow = new Set(settings.flatMap((j) => (Array.isArray(j.permissions?.allow) ? j.permissions.allow : [])));
  const missing = DOCTOR_ALLOW.filter((n) => !allow.has(n));
  if (!missing.length) lines.push("ĐẠT 5 tool được cho phép sẵn");
  else lines.push(`LỖI 5 tool được cho phép sẵn: thiếu ${missing.map((n) => n.slice(PREFIX.length)).join(", ")}: thêm ${missing.map((n) => `"${n}"`).join(", ")} vào permissions.allow trong ${files[0]}`);

  if (files.some(contextModeOn)) lines.push("CHÚ Ý context-mode đang bật: hộp cách ly của hub đứng ngoài (hub_exec vẫn dùng được, hook không chặn lệnh); muốn dùng hộp của hub đặt CTXHUB_SANDBOX=force");
  return ok(lines.join("\n"));
}

// ---------------------------------------------------------------- purge

export type PurgeArgs = { confirm?: boolean; session?: string; label?: string; all?: boolean };

export async function purgeTool(args: PurgeArgs, ctx: ToolCtx): Promise<ToolResult> {
  if (args.confirm !== true) return fail("cần confirm: true để xóa");
  const scopes: ({ session: string } | { label: string } | { all: true })[] = [];
  if (typeof args.session === "string" && args.session !== "") scopes.push({ session: args.session === "current" ? ctx.session : args.session });
  if (typeof args.label === "string" && args.label !== "") scopes.push({ label: args.label });
  if (args.all === true) scopes.push({ all: true });
  if (scopes.length !== 1) return fail("truyền đúng một phạm vi: session, label hoặc all");
  const s = ctx.store();
  if (!s) return fail("không mở được kho output cục bộ");
  try {
    return ok(JSON.stringify(s.purge(scopes[0]!)));
  } catch {
    return fail("xóa output lỗi");
  }
}
