// Pre-approves five read-style plugin tools (never hub_exec, hub_batch, hub_fetch, hub_purge) in Claude Code settings. Redeclared here because src/ cannot import plugin/;
// tests/server-admin-init.test.ts asserts the two names equal plugin/core/sandbox-policy.ts.
import { copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";

export const EXEC_TOOL = "mcp__plugin_context-hub_context-hub__hub_exec";
const PREFIX = "mcp__plugin_context-hub_context-hub__";
export const FIND_TOOL = PREFIX + "hub_find_output";
/** tests/server-admin-init.test.ts asserts every name exists in plugin/core/local-tools.ts. */
const PREALLOWED_NAMES = ["hub_find_output", "hub_resume", "hub_stats", "hub_doctor", "hub_index"];
export const PREALLOWED_TOOLS: readonly string[] = PREALLOWED_NAMES.map((n) => PREFIX + n);
/** The same five as an init before 0.6.0 added them, under the plugin's old name medviet-context-hub; init removes exactly these. */
export const LEGACY_PREALLOWED_TOOLS: readonly string[] = PREALLOWED_NAMES.map((n) => "mcp__plugin_medviet-context-hub_context-hub__" + n);

/** The Claude Code user settings file init edits: CLAUDE_SETTINGS_PATH, else settings.json in CLAUDE_CONFIG_DIR (the folder Claude Code itself uses when set), else ~/.claude/settings.json. */
export function claudeSettingsPath(env: Record<string, string | undefined> = process.env, home: string = homedir()): string {
  if (env.CLAUDE_SETTINGS_PATH) return env.CLAUDE_SETTINGS_PATH;
  if (env.CLAUDE_CONFIG_DIR) return join(env.CLAUDE_CONFIG_DIR, "settings.json");
  return join(home, ".claude", "settings.json");
}

/** Returns "skipped" (with a warning) when the file exists but is not JSON or has a `permissions`/`allow` of the wrong type: it is left as is. Adds PREALLOWED_TOOLS only to `permissions.allow` and drops LEGACY_PREALLOWED_TOOLS from it. Backs the old file up once; never rewrites a file it cannot parse. */
export function allowRunTool(settingsPath: string): "added" | "present" | "skipped" {
  let settings: Record<string, any> = {};
  const exists = existsSync(settingsPath);
  if (exists) {
    try {
      const parsed = JSON.parse(readFileSync(settingsPath, "utf8"));
      if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) throw new Error("not an object");
      settings = parsed;
    } catch {
      console.warn(`cảnh báo: ${settingsPath} không phải JSON hợp lệ, giữ nguyên và không thêm quyền cho các tool hub`);
      return "skipped";
    }
  }
  const permissions = settings.permissions ?? {};
  const allow: unknown = permissions.allow ?? [];
  if (typeof permissions !== "object" || Array.isArray(permissions) || !Array.isArray(allow)) {
    console.warn(`cảnh báo: "permissions" trong ${settingsPath} có kiểu không đúng, giữ nguyên và không thêm quyền cho các tool hub`);
    return "skipped";
  }
  const kept = allow.filter((t) => !LEGACY_PREALLOWED_TOOLS.includes(t as string)); // the old-name five go; any other entry, even an old-name hub_run, stays
  const missing = PREALLOWED_TOOLS.filter((t) => !kept.includes(t)); // hub_exec, hub_batch, hub_fetch, hub_purge are never pre-allowed (they ask)
  if (missing.length === 0 && kept.length === allow.length) return "present";
  settings.permissions = { ...permissions, allow: [...kept, ...missing] };
  if (exists && !existsSync(`${settingsPath}.bak-ctxhub`)) copyFileSync(settingsPath, `${settingsPath}.bak-ctxhub`);
  mkdirSync(dirname(settingsPath), { recursive: true });
  const tmp = `${settingsPath}.tmp-ctxhub`;
  writeFileSync(tmp, JSON.stringify(settings, null, 2) + "\n");
  renameSync(tmp, settingsPath);
  return "added";
}
