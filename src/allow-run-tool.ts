// Pre-approves the plugin's sandbox tools in Claude Code settings. Redeclared here because src/ cannot import plugin/;
// tests/server-admin-init.test.ts asserts the two names equal plugin/core/sandbox-policy.ts.
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";

export const RUN_TOOL = "mcp__plugin_medviet-context-hub_context-hub__hub_run";
export const FIND_TOOL = "mcp__plugin_medviet-context-hub_context-hub__hub_find_output";

/** Adds RUN_TOOL and FIND_TOOL to `permissions.allow`. Backs the old file up once; never rewrites a file it cannot parse. */
export function allowRunTool(settingsPath: string): "added" | "present" {
  let settings: Record<string, any> = {};
  const exists = existsSync(settingsPath);
  if (exists) {
    try {
      const parsed = JSON.parse(readFileSync(settingsPath, "utf8"));
      if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) throw new Error("not an object");
      settings = parsed;
    } catch {
      console.warn(`cảnh báo: ${settingsPath} không phải JSON hợp lệ, giữ nguyên và không thêm quyền cho hub_run`);
      return "present";
    }
  }
  const permissions = settings.permissions && typeof settings.permissions === "object" ? settings.permissions : {};
  const allow: unknown[] = Array.isArray(permissions.allow) ? permissions.allow : [];
  const missing = [RUN_TOOL, FIND_TOOL].filter((t) => !allow.includes(t));
  if (missing.length === 0) return "present";
  settings.permissions = { ...permissions, allow: [...allow, ...missing] };
  if (exists && !existsSync(`${settingsPath}.bak-ctxhub`)) copyFileSync(settingsPath, `${settingsPath}.bak-ctxhub`);
  mkdirSync(dirname(settingsPath), { recursive: true });
  writeFileSync(settingsPath, JSON.stringify(settings, null, 2) + "\n");
  return "added";
}
