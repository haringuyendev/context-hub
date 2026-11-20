import { afterAll, describe, expect, test } from "bun:test";
import { lstatSync, mkdirSync, mkdtempSync, readFileSync, readlinkSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { buildCommand, pluginMcpPrefixes, prepareClaudeSettings, prepareCodexHome, type ConfigName } from "../bench/configs";

const dir = mkdtempSync(join(tmpdir(), "bench-configs-"));
afterAll(() => rmSync(dir, { recursive: true, force: true }));

const fakePlugin = (name: string, servers: string[]) => {
  const p = join(dir, "plugins", name);
  mkdirSync(join(p, ".claude-plugin"), { recursive: true });
  writeFileSync(join(p, ".claude-plugin", "plugin.json"), JSON.stringify({ name }));
  writeFileSync(join(p, ".mcp.json"), JSON.stringify({ mcpServers: Object.fromEntries(servers.map((k) => [k, { command: "x" }])) }));
  return p;
};
const hubDir = fakePlugin("hub-plug", ["context-hub"]);
const extraA = fakePlugin("plug-a", ["srv-a"]);
const extraB = fakePlugin("plug-b", ["srv-b"]);
const opts = { cwd: "/work/repo", hubPlugin: hubDir, extraPlugins: [extraA, extraB], settingsFile: join(dir, "settings.json") };
const claude = (config: ConfigName, extra: Partial<typeof opts> & { model?: string; seeded?: boolean } = {}) => buildCommand("claude", config, "câu hỏi?", { ...opts, ...extra });
const valuesAfter = (cmd: string[], flag: string) => {
  const rest = cmd.slice(cmd.indexOf(flag) + 1);
  const end = rest.findIndex((x) => /^-{1,2}[A-Za-z]/.test(x));
  return end < 0 ? rest : rest.slice(0, end);
};
const pluginDirs = (cmd: string[]) => cmd.flatMap((x, i) => (x === "--plugin-dir" ? [cmd[i + 1]!] : []));

describe("bench command lines", () => {
  test("every claude configuration switches off user settings and claude.ai connectors", () => {
    for (const config of ["none", "hub", "real"] as const) {
      const { cmd, env } = claude(config);
      expect(cmd.slice(0, 3)).toEqual(["claude", "-p", "câu hỏi?"]);
      expect(valuesAfter(cmd, "--setting-sources")).toEqual([""]);
      expect(cmd).not.toContain("--strict-mcp-config");
      expect(cmd).toContain("--no-session-persistence");
      expect(valuesAfter(cmd, "--output-format")).toEqual(["stream-json"]);
      expect(env.ENABLE_CLAUDEAI_MCP_SERVERS).toBe("false");
    }
  });

  test("none loads no plugin, hub loads only the hub plugin, real loads hub plus the extra plugins", () => {
    expect(pluginDirs(claude("none").cmd)).toEqual([]);
    expect(pluginDirs(claude("hub").cmd)).toEqual([hubDir]);
    expect(pluginDirs(claude("real").cmd)).toEqual([hubDir, extraA, extraB]);
  });

  test("claude gets the git guard as a pre-tool hook and cannot edit", () => {
    prepareClaudeSettings(opts.settingsFile);
    const { cmd } = claude("hub", { model: "sonnet" });
    expect(valuesAfter(cmd, "--settings")).toEqual([opts.settingsFile]);
    expect(valuesAfter(cmd, "--model")).toEqual(["sonnet"]);
    const settings = JSON.parse(readFileSync(opts.settingsFile, "utf8"));
    const hook = settings.hooks.PreToolUse[0];
    expect(hook.matcher).toBe("Bash");
    expect(hook.hooks[0].type).toBe("command");
    expect(hook.hooks[0].command).toMatch(/^bun '.*bench\/guard-git\.ts'$/);
    expect(valuesAfter(cmd, "--disallowedTools")).toEqual(["Edit", "Write", "NotebookEdit", "Agent"]);
    expect(valuesAfter(cmd, "--allowedTools")).not.toContain("Edit");
  });

  test("Bash is allowed for git and the read-only shell commands only", () => {
    const allowed = valuesAfter(claude("none").cmd, "--allowedTools");
    const bash = allowed.filter((t) => t.startsWith("Bash"));
    expect(bash).toContain("Bash(git:*)");
    expect(allowed).not.toContain("Bash");
    for (const t of bash) expect(t).toMatch(/^Bash\((git|ls|rg|grep|cat|head|tail|wc):\*\)$/);
    for (const forbidden of ["find", "rm", "mv", "cp", "curl", "sed", "bun", "sh"]) expect(bash).not.toContain(`Bash(${forbidden}:*)`);
  });

  test("plugin MCP prefix comes from plugin.json name and the .mcp.json server keys", () => {
    expect(pluginMcpPrefixes(hubDir)).toEqual(["mcp__plugin_hub-plug_context-hub"]);
    expect(pluginMcpPrefixes(fakePlugin("multi", ["s1", "s2"]))).toEqual(["mcp__plugin_multi_s1", "mcp__plugin_multi_s2"]);
  });

  test("servers declared only in plugin.json count, and a plugin without servers or files yields none", () => {
    const p = join(dir, "plugins", "inline");
    mkdirSync(join(p, ".claude-plugin"), { recursive: true });
    writeFileSync(join(p, ".claude-plugin", "plugin.json"), JSON.stringify({ name: "inline", mcpServers: { ctx: { command: "x" } } }));
    expect(pluginMcpPrefixes(p)).toEqual(["mcp__plugin_inline_ctx"]);
    const bare = join(dir, "plugins", "bare");
    mkdirSync(join(bare, ".claude-plugin"), { recursive: true });
    writeFileSync(join(bare, ".claude-plugin", "plugin.json"), JSON.stringify({ name: "bare" }));
    expect(pluginMcpPrefixes(bare)).toEqual([]);
    expect(pluginMcpPrefixes(join(dir, "plugins", "missing"))).toEqual([]);
  });

  test("none allows no MCP tool; hub allows the hub read tools and never a write tool", () => {
    const mcp = (config: ConfigName) => valuesAfter(claude(config).cmd, "--allowedTools").filter((t) => t.startsWith("mcp__"));
    expect(mcp("none")).toEqual([]);
    const hub = mcp("hub");
    const p = "mcp__plugin_hub-plug_context-hub__";
    for (const t of ["hub_projects", "hub_features", "hub_feature", "hub_search", "hub_symbol", "hub_impact", "hub_timeline", "hub_state", "hub_file", "hub_get", "hub", "hub_exec", "hub_batch", "hub_index", "hub_fetch", "hub_find_output", "hub_resume", "hub_stats", "hub_doctor"]) expect(hub).toContain(p + t);
    expect(hub).toHaveLength(19);
    for (const w of ["hub_note", "hub_submit", "hub_submit_document"]) expect(hub).not.toContain(p + w);
    expect(hub.some((t) => t.endsWith("*"))).toBe(false);
  });

  test("real allows the hub read tools plus every tool of each extra plugin", () => {
    const mcp = valuesAfter(claude("real").cmd, "--allowedTools").filter((t) => t.startsWith("mcp__"));
    expect(mcp).toContain("mcp__plugin_hub-plug_context-hub__hub_get");
    expect(mcp).toContain("mcp__plugin_plug-a_srv-a__*");
    expect(mcp).toContain("mcp__plugin_plug-b_srv-b__*");
    expect(mcp).not.toContain("mcp__plugin_hub-plug_context-hub__hub_note");
  });

  test("codex runs in its read-only sandbox", () => {
    for (const config of ["none", "hub", "real"] as const) {
      const { cmd } = buildCommand("codex", config, "câu hỏi?", { ...opts, codexHome: "/homes/x" });
      expect(cmd.slice(0, 2)).toEqual(["codex", "exec"]);
      expect(valuesAfter(cmd, "-s")).toEqual(["read-only"]);
      expect(valuesAfter(cmd, "-C")).toEqual(["/work/repo"]);
      expect(cmd).toContain("--json");
      expect(cmd).toContain("--ephemeral");
      expect(cmd.at(-1)).toBe("câu hỏi?");
    }
  });

  test("codex env carries the isolated CODEX_HOME and needs one", () => {
    expect(buildCommand("codex", "hub", "q", { ...opts, codexHome: "/homes/hub" }).env).toEqual({ CODEX_HOME: "/homes/hub" });
    expect(() => buildCommand("codex", "hub", "q", opts)).toThrow();
  });
});

describe("codex home per configuration", () => {
  const userHome = join(dir, "user-codex");
  mkdirSync(userHome, { recursive: true });
  writeFileSync(join(userHome, "auth.json"), "{}");
  writeFileSync(join(userHome, "config.toml"), [
    "model = \"gpt-x\"",
    "",
    "[hooks]",
    "pre = \"evil\"",
    "",
    "[mcp_servers.hub]",
    "url = \"http://hub.test/mcp\"",
    "",
    "[mcp_servers.hub.env]",
    "TOKEN_VAR = \"HUB_TOKEN\"",
    "",
    "[mcp_servers.extra]",
    "command = \"extra-mcp\"",
    "",
    "[mcp_servers.other]",
    "command = \"other-mcp\"",
    "",
  ].join("\n"));
  const make = (config: ConfigName) =>
    prepareCodexHome(config, { userCodexHome: userHome, hubServer: "hub", extraServers: ["extra"], dir: join(dir, "homes") });

  test("none has no servers, hub only the hub server, real hub plus extras; nothing else is copied", () => {
    const toml = (config: ConfigName) => readFileSync(join(make(config), "config.toml"), "utf8");
    expect(toml("none")).toBe("");
    const hub = toml("hub");
    expect(hub).toContain("[mcp_servers.hub]\nurl = \"http://hub.test/mcp\"");
    expect(hub).toContain("[mcp_servers.hub.env]\nTOKEN_VAR = \"HUB_TOKEN\"");
    expect(hub).not.toContain("extra");
    const real = toml("real");
    expect(real).toContain("[mcp_servers.hub]");
    expect(real).toContain("[mcp_servers.extra]\ncommand = \"extra-mcp\"");
    for (const text of [hub, real]) {
      expect(text).not.toContain("other");
      expect(text).not.toContain("hooks");
      expect(text).not.toContain("model");
    }
  });

  test("auth.json is symlinked from the user home", () => {
    const home = make("hub");
    expect(lstatSync(join(home, "auth.json")).isSymbolicLink()).toBe(true);
    expect(readlinkSync(join(home, "auth.json"))).toBe(join(userHome, "auth.json"));
    expect(home).toBe(join(dir, "homes", "hub"));
  });

  test("a run of a question without a seed keeps the plugin session log off; a seeded one keeps it on", () => {
    for (const config of ["hub", "real"] as const) {
      expect(claude(config, { seeded: false }).env.CTXHUB_SESSION_LOG).toBe("0");
      expect(claude(config, {}).env.CTXHUB_SESSION_LOG).toBe("0");
      expect(claude(config, { seeded: true }).env.CTXHUB_SESSION_LOG).toBeUndefined();
    }
  });
});

describe("hub sandbox tools", () => {
  test("bench hub config allows the sandbox tools, never hub_run or hub_purge; none allows none", () => {
    const hub = fakePlugin("medviet-context-hub", ["context-hub"]);
    const prefix = "mcp__plugin_medviet-context-hub_context-hub__";
    for (const config of ["hub", "real"] as const) {
      const cmd = buildCommand("claude", config, "q", { ...opts, hubPlugin: hub }).cmd;
      for (const t of ["hub_exec", "hub_batch", "hub_index", "hub_fetch", "hub_find_output", "hub_resume", "hub_stats", "hub_doctor"]) expect(cmd).toContain(prefix + t);
      expect(cmd).not.toContain(prefix + "hub_run");
      expect(cmd).not.toContain(prefix + "hub_purge");
    }
    expect(buildCommand("claude", "none", "q", { ...opts, hubPlugin: hub }).cmd.join(" ")).not.toContain("hub_exec");
  });
});
