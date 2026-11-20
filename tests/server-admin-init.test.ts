import { afterAll, describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { allowRunTool, FIND_TOOL, EXEC_TOOL } from "../src/allow-run-tool";
import * as policy from "../plugin/core/sandbox-policy";

const dir = mkdtempSync(join(tmpdir(), "admin-init-"));
afterAll(() => rmSync(dir, { recursive: true, force: true }));
const STALE_RUN_TOOL = "mcp__plugin_medviet-context-hub_context-hub__hub_run"; // what a 0.3.0-era init may have left in settings
const readJson = (p: string) => JSON.parse(readFileSync(p, "utf8"));

describe("allowRunTool", () => {
  test("tool names equal the plugin's constants", () => {
    expect(EXEC_TOOL).toBe(policy.EXEC_TOOL);
    expect(FIND_TOOL).toBe(policy.FIND_TOOL);
  });

  test("adds hub_find_output only, once, and keeps other keys", () => {
    const p = join(dir, "settings.json");
    writeFileSync(p, JSON.stringify({ model: "x", permissions: { allow: ["Bash(git:*)"] } }));
    expect(allowRunTool(p)).toBe("added");
    expect(allowRunTool(p)).toBe("present");
    const s = readJson(p);
    expect(s.model).toBe("x");
    expect(s.permissions.allow).toEqual(["Bash(git:*)", FIND_TOOL]);
    expect(s.permissions.allow).not.toContain(EXEC_TOOL);
    expect(existsSync(p + ".bak-ctxhub")).toBe(true);
    expect(readJson(p + ".bak-ctxhub").permissions.allow).toEqual(["Bash(git:*)"]);
  });

  test("an existing backup is not overwritten", () => {
    const p = join(dir, "s2.json");
    writeFileSync(p, JSON.stringify({ a: 1 }));
    writeFileSync(p + ".bak-ctxhub", '{"old":true}');
    expect(allowRunTool(p)).toBe("added");
    expect(readJson(p + ".bak-ctxhub")).toEqual({ old: true });
  });

  test("creates a missing settings file", () => {
    const p = join(dir, "missing", "settings.json");
    expect(allowRunTool(p)).toBe("added");
    expect(readJson(p).permissions.allow).toEqual([FIND_TOOL]);
  });

  test("a stale hub_run entry from 0.3.0-era settings is left alone, not removed or duplicated", () => {
    const p = join(dir, "old.json");
    writeFileSync(p, JSON.stringify({ permissions: { allow: [STALE_RUN_TOOL] } }));
    expect(allowRunTool(p)).toBe("added");
    expect(readJson(p).permissions.allow).toEqual([STALE_RUN_TOOL, FIND_TOOL]);
    expect(allowRunTool(p)).toBe("present");
  });

  test("invalid JSON is left untouched", () => {
    const p = join(dir, "bad.json");
    writeFileSync(p, "{ not json");
    expect(allowRunTool(p)).toBe("skipped");
    expect(readFileSync(p, "utf8")).toBe("{ not json");
    expect(existsSync(p + ".bak-ctxhub")).toBe(false);
  });

  test.each([
    ["permissions is a string", { permissions: "x" }],
    ["permissions.allow is a string", { permissions: { allow: "Bash" } }],
  ])("%s: file stays byte-identical, no backup", (name, content) => {
    const p = join(dir, "wrong-" + name.replaceAll(/\W/g, "_") + ".json");
    const raw = JSON.stringify(content);
    writeFileSync(p, raw);
    expect(allowRunTool(p)).toBe("skipped");
    expect(readFileSync(p, "utf8")).toBe(raw);
    expect(existsSync(p + ".bak-ctxhub")).toBe(false);
  });

  test("leaves no temp file behind", () => {
    const p = join(dir, "atomic.json");
    writeFileSync(p, "{}");
    allowRunTool(p);
    expect(existsSync(p + ".tmp-ctxhub")).toBe(false);
  });
});
