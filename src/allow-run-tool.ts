// Pre-approves hub_find_output (never hub_exec) in Claude Code settings. Redeclared here because src/ cannot import plugin/;
// tests/server-admin-init.test.ts asserts the two names equal plugin/core/sandbox-policy.ts.
import { copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";

export const EXEC_TOOL = "mcp__plugin_medviet-context-hub_context-hub__hub_exec";
export const FIND_TOOL = "mcp__plugin_medviet-context-hub_context-hub__hub_find_output";

/** Returns "skipped" (with a warning) when the file exists but is not JSON or has a `permissions`/`allow` of the wrong type: it is left as is. Adds FIND_TOOL only to `permissions.allow`. Backs the old file up once; never rewrites a file it cannot parse. */
export function allowRunTool(settingsPath: string): "added" | "present" | "skipped" {
  let settings: Record<string, any> = {};
  const exists = existsSync(settingsPath);
  if (exists) {
    try {
      const parsed = JSON.parse(readFileSync(settingsPath, "utf8"));
      if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) throw new Error("not an object");
      settings = parsed;
    } catch {
      console.warn(`cảnh báo: ${settingsPath} không phải JSON hợp lệ, giữ nguyên và không thêm quyền cho hub_find_output`);
      return "skipped";
    }
  }
  const permissions = settings.permissions ?? {};
  const allow: unknown = permissions.allow ?? [];
  if (typeof permissions !== "object" || Array.isArray(permissions) || !Array.isArray(allow)) {
    console.warn(`cảnh báo: "permissions" trong ${settingsPath} có kiểu không đúng, giữ nguyên và không thêm quyền cho hub_find_output`);
    return "skipped";
  }
  const missing = [FIND_TOOL].filter((t) => !allow.includes(t)); // hub_exec is never pre-allowed (it asks like any tool); one an earlier init added stays
  if (missing.length === 0) return "present";
  settings.permissions = { ...permissions, allow: [...allow, ...missing] };
  if (exists && !existsSync(`${settingsPath}.bak-ctxhub`)) copyFileSync(settingsPath, `${settingsPath}.bak-ctxhub`);
  mkdirSync(dirname(settingsPath), { recursive: true });
  const tmp = `${settingsPath}.tmp-ctxhub`;
  writeFileSync(tmp, JSON.stringify(settings, null, 2) + "\n");
  renameSync(tmp, settingsPath);
  return "added";
}
