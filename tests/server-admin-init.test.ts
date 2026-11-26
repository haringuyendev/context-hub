import { afterAll, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { allowRunTool, claudeSettingsPath, FIND_TOOL, EXEC_TOOL, LEGACY_PREALLOWED_TOOLS, PREALLOWED_TOOLS } from "../src/allow-run-tool";
import { initLocal } from "../src/local";
import { LOCAL_TOOLS } from "../plugin/core/local-tools";
import * as policy from "../plugin/core/sandbox-policy";

const dir = mkdtempSync(join(tmpdir(), "admin-init-"));
afterAll(() => rmSync(dir, { recursive: true, force: true }));
const STALE_RUN_TOOL = "mcp__plugin_medviet-context-hub_context-hub__hub_run"; // what a 0.3.0-era init may have left in settings
const FULL_PREFIX = "mcp__plugin_context-hub_context-hub__";
const readJson = (p: string) => JSON.parse(readFileSync(p, "utf8"));

describe("allowRunTool", () => {
  test("tool names equal the plugin's constants", () => {
    expect(EXEC_TOOL).toBe(policy.EXEC_TOOL);
    expect(FIND_TOOL).toBe(policy.FIND_TOOL);
  });

  test("PREALLOWED_TOOLS match plugin tool names", () => {
    const names = LOCAL_TOOLS.map((t) => FULL_PREFIX + t.name);
    for (const n of PREALLOWED_TOOLS) expect(names).toContain(n);
    expect([...PREALLOWED_TOOLS].sort()).toEqual(
      ["hub_find_output", "hub_resume", "hub_stats", "hub_doctor", "hub_index"].map((n) => FULL_PREFIX + n).sort(),
    );
    expect(PREALLOWED_TOOLS).not.toContain(EXEC_TOOL);
    expect(PREALLOWED_TOOLS).not.toContain(FULL_PREFIX + "hub_fetch");
    expect(PREALLOWED_TOOLS).not.toContain(FULL_PREFIX + "hub_purge");
    expect(PREALLOWED_TOOLS).not.toContain(FULL_PREFIX + "hub_batch");
  });

  test("init pre-allows exactly the five tools", () => {
    const p = join(dir, "five.json");
    allowRunTool(p);
    expect(readJson(p).permissions.allow.sort()).toEqual([...PREALLOWED_TOOLS].sort());
  });

  test("adds the five tools only, once, and keeps other keys", () => {
    const p = join(dir, "settings.json");
    writeFileSync(p, JSON.stringify({ model: "x", permissions: { allow: ["Bash(git:*)"] } }));
    expect(allowRunTool(p)).toBe("added");
    expect(allowRunTool(p)).toBe("present");
    const s = readJson(p);
    expect(s.model).toBe("x");
    expect(s.permissions.allow).toEqual(["Bash(git:*)", ...PREALLOWED_TOOLS]);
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
    expect(readJson(p).permissions.allow).toEqual([...PREALLOWED_TOOLS]);
  });

  test("a stale hub_run entry from 0.3.0-era settings is left alone, not removed or duplicated", () => {
    const p = join(dir, "old.json");
    writeFileSync(p, JSON.stringify({ permissions: { allow: [STALE_RUN_TOOL] } }));
    expect(allowRunTool(p)).toBe("added");
    expect(readJson(p).permissions.allow).toEqual([STALE_RUN_TOOL, ...PREALLOWED_TOOLS]);
    expect(allowRunTool(p)).toBe("present");
  });

  test("the five tools under the old plugin name are replaced by the new names; other entries stay", () => {
    const p = join(dir, "renamed.json");
    writeFileSync(p, JSON.stringify({ permissions: { allow: ["Bash(git:*)", ...LEGACY_PREALLOWED_TOOLS, STALE_RUN_TOOL] } }));
    expect(allowRunTool(p)).toBe("added");
    expect(readJson(p).permissions.allow).toEqual(["Bash(git:*)", STALE_RUN_TOOL, ...PREALLOWED_TOOLS]);
    expect(allowRunTool(p)).toBe("present");
  });

  test("an old-name entry alone, with the new names already there, is still removed", () => {
    const p = join(dir, "renamed2.json");
    writeFileSync(p, JSON.stringify({ permissions: { allow: [...PREALLOWED_TOOLS, LEGACY_PREALLOWED_TOOLS[0]] } }));
    expect(allowRunTool(p)).toBe("added");
    expect(readJson(p).permissions.allow).toEqual([...PREALLOWED_TOOLS]);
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

  test("a partly allowed file only gets the missing tools, no duplicates", () => {
    const p = join(dir, "partial.json");
    writeFileSync(p, JSON.stringify({ permissions: { allow: [FIND_TOOL] } }));
    expect(allowRunTool(p)).toBe("added");
    const allow: string[] = readJson(p).permissions.allow;
    expect(allow[0]).toBe(FIND_TOOL);
    expect(allow.sort()).toEqual([...PREALLOWED_TOOLS].sort());
  });

  test("leaves no temp file behind", () => {
    const p = join(dir, "atomic.json");
    writeFileSync(p, "{}");
    allowRunTool(p);
    expect(existsSync(p + ".tmp-ctxhub")).toBe(false);
  });
});

describe("claudeSettingsPath", () => {
  test("CLAUDE_SETTINGS_PATH wins, then CLAUDE_CONFIG_DIR, then ~/.claude", () => {
    expect(claudeSettingsPath({ CLAUDE_SETTINGS_PATH: "/a/s.json", CLAUDE_CONFIG_DIR: "/b" }, "/home/u")).toBe("/a/s.json");
    expect(claudeSettingsPath({ CLAUDE_CONFIG_DIR: "/b" }, "/home/u")).toBe(join("/b", "settings.json"));
    expect(claudeSettingsPath({}, "/home/u")).toBe(join("/home/u", ".claude", "settings.json"));
  });
});

describe("admin init run twice", () => {
  const ADMIN = join(import.meta.dir, "..", "src", "admin.ts");
  const runInit = (env: Record<string, string>) => {
    const p = Bun.spawnSync(["bun", ADMIN, "init", "--port", "7931"], { env: { ...process.env, ...env, CLAUDE_SETTINGS_PATH: "" }, stdout: "pipe", stderr: "pipe" });
    return { code: p.exitCode, out: p.stdout.toString() + p.stderr.toString() };
  };

  test("a second init keeps the hub and token and still renames the old-name allow rules in CLAUDE_CONFIG_DIR", () => {
    const root = join(dir, "twice");
    const claudeDir = join(root, "claude");
    mkdirSync(claudeDir, { recursive: true });
    const env = { CTXHUB_DATA: join(root, "data"), CTXHUB_CONFIG_DIR: join(root, "cfg"), CLAUDE_CONFIG_DIR: claudeDir };
    const first = runInit(env);
    expect(first.code).toBe(0);
    const token = readFileSync(join(root, "cfg", "token"), "utf8");
    const settings = join(claudeDir, "settings.json");
    writeFileSync(settings, JSON.stringify({ permissions: { allow: [...LEGACY_PREALLOWED_TOOLS] } }));
    const second = runInit(env);
    expect(second.code).toBe(0);
    expect(second.out).toContain("đã khởi tạo (đã có user)");
    expect(readFileSync(join(root, "cfg", "token"), "utf8")).toBe(token);
    expect(readJson(settings).permissions.allow).toEqual([...PREALLOWED_TOOLS]);
  });
});

describe("initLocal config.json", () => {
  const prev = process.env.CTXHUB_CONFIG_DIR;
  afterAll(() => { if (prev === undefined) delete process.env.CTXHUB_CONFIG_DIR; else process.env.CTXHUB_CONFIG_DIR = prev; });

  test("keeps an existing fetch_allow array and drops other stale keys", () => {
    const cfgDir = join(dir, "cfg1");
    process.env.CTXHUB_CONFIG_DIR = cfgDir;
    mkdirSync(cfgDir, { recursive: true });
    writeFileSync(join(cfgDir, "config.json"), JSON.stringify({ server_url: "http://old", fetch_allow: ["gitlab.medviet.local"], junk: 1 }));
    initLocal({ dataDir: join(dir, "data1"), owner: "hai", port: 7911, installDir: "/x" });
    const cfg = readJson(join(cfgDir, "config.json"));
    expect(cfg.fetch_allow).toEqual(["gitlab.medviet.local"]);
    expect(cfg.server_url).toBe("http://127.0.0.1:7911");
    expect(cfg.junk).toBeUndefined();
  });

  test("a wrong-typed or unreadable fetch_allow is not carried over", () => {
    const cfgDir = join(dir, "cfg2");
    process.env.CTXHUB_CONFIG_DIR = cfgDir;
    mkdirSync(cfgDir, { recursive: true });
    writeFileSync(join(cfgDir, "config.json"), JSON.stringify({ fetch_allow: "gitlab" }));
    initLocal({ dataDir: join(dir, "data2"), owner: "hai", installDir: "/x" });
    expect("fetch_allow" in readJson(join(cfgDir, "config.json"))).toBe(false);
    const cfgDir3 = join(dir, "cfg3");
    process.env.CTXHUB_CONFIG_DIR = cfgDir3;
    mkdirSync(cfgDir3, { recursive: true });
    writeFileSync(join(cfgDir3, "config.json"), "{ not json");
    initLocal({ dataDir: join(dir, "data3"), owner: "hai", installDir: "/x" });
    expect("fetch_allow" in readJson(join(cfgDir3, "config.json"))).toBe(false);
  });
});
