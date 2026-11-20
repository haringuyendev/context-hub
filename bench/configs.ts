// Command lines for the benchmark agents. Flags verified 2026-11-18 against the Claude Code and Codex CLIs.
import { existsSync, mkdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

export type Agent = "claude" | "codex";
export type ConfigName = "none" | "hub" | "real";

export type CommandOptions = {
  cwd: string;
  hubPlugin: string;
  extraPlugins: string[];
  /** Claude Code settings file holding the git guard hook (see prepareClaudeSettings). */
  settingsFile: string;
  /** Codex home for this configuration (see prepareCodexHome); required for codex. */
  codexHome?: string;
  model?: string;
  /** The question has a seed: its run keeps the plugin session log on so the seeded handoff is delivered. */
  seeded?: boolean;
};

const GUARD_PATH = fileURLToPath(new URL("./guard-git.ts", import.meta.url));

// Bash stays open for git (the PreToolUse guard refuses every non-read-only git call) and read-only shell tools.
const READ_ONLY_TOOLS = [
  "Read", "Grep", "Glob", "Bash(git:*)",
  "Bash(ls:*)", "Bash(rg:*)", "Bash(grep:*)", "Bash(cat:*)", "Bash(head:*)", "Bash(tail:*)", "Bash(wc:*)",
];
// Read tools of the hub MCP server. Write tools (hub_note, hub_submit, hub_submit_document) are never allowed.
const HUB_READ_TOOLS = [
  "hub_projects", "hub_features", "hub_feature", "hub_search", "hub_symbol", "hub_impact",
  "hub_timeline", "hub_state", "hub_file", "hub_get", "hub",
  // local sandbox tools of the plugin bridge (no hub writes; hub_purge is never allowed)
  "hub_exec", "hub_batch", "hub_index", "hub_fetch", "hub_find_output", "hub_resume", "hub_stats", "hub_doctor",
];
const DISALLOWED_TOOLS = ["Edit", "Write", "NotebookEdit", "Agent"];

const shellQuote = (value: string) => `'${value.replaceAll("'", `'\\''`)}'`;

/** Claude Code settings that route every Bash call through the git guard. */
export function guardSettings(): { hooks: { PreToolUse: { matcher: string; hooks: { type: "command"; command: string }[] }[] } } {
  return { hooks: { PreToolUse: [{ matcher: "Bash", hooks: [{ type: "command", command: `bun ${shellQuote(GUARD_PATH)}` }] }] } };
}

/** Writes the Claude Code settings file that routes every Bash call through the git guard. */
export function prepareClaudeSettings(settingsFile: string): void {
  writeFileSync(settingsFile, JSON.stringify(guardSettings(), null, 2));
}

function pluginDirs(config: ConfigName, opts: CommandOptions): string[] {
  const dirs = config === "none" ? [] : config === "hub" ? [opts.hubPlugin] : [opts.hubPlugin, ...opts.extraPlugins];
  return dirs.flatMap((dir) => ["--plugin-dir", dir]);
}

const readJson = (file: string): Record<string, any> => {
  try { return JSON.parse(readFileSync(file, "utf8")); } catch { return {}; }
};

/**
 * MCP tool-name prefixes a Claude plugin directory brings: `mcp__plugin_<pluginName>_<serverKey>` for each server
 * declared in its .mcp.json and/or under `mcpServers` in .claude-plugin/plugin.json. Never throws: a missing or
 * unreadable file contributes nothing, so a plugin with no servers yields no prefixes.
 */
export function pluginMcpPrefixes(dir: string): string[] {
  const manifest = readJson(join(dir, ".claude-plugin", "plugin.json"));
  const name = manifest.name;
  if (typeof name !== "string" || !name) return [];
  const keys = new Set<string>();
  for (const source of [readJson(join(dir, ".mcp.json")).mcpServers, manifest.mcpServers]) {
    if (source && typeof source === "object" && !Array.isArray(source)) for (const key of Object.keys(source)) keys.add(key);
  }
  return [...keys].map((key) => `mcp__plugin_${name}_${key}`);
}

/** MCP tools a headless run may call: the hub read tools (never writes) and, for real, every tool of the extra plugins. */
function mcpAllowances(config: ConfigName, opts: CommandOptions): string[] {
  if (config === "none") return [];
  const hub = pluginMcpPrefixes(opts.hubPlugin).flatMap((p) => HUB_READ_TOOLS.map((t) => `${p}__${t}`));
  if (config === "hub") return hub;
  return [...hub, ...opts.extraPlugins.flatMap((dir) => pluginMcpPrefixes(dir).map((p) => `${p}__*`))];
}

/** Splits TOML into header-led blocks (block 0 is the text before the first header). */
function tomlBlocks(text: string): { header: string; body: string }[] {
  const blocks: { header: string; body: string }[] = [{ header: "", body: "" }];
  for (const line of text.split("\n")) {
    const header = /^\s*\[([^\[\]]+)\]\s*(#.*)?$/.exec(line);
    if (header) blocks.push({ header: header[1]!.trim(), body: line + "\n" });
    else blocks[blocks.length - 1]!.body += line + "\n";
  }
  return blocks;
}

const isServerBlock = (header: string, name: string) => {
  const bare = header.replaceAll('"', "");
  return bare === `mcp_servers.${name}` || bare.startsWith(`mcp_servers.${name}.`);
};

/**
 * Creates `<dir>/<config>/` as an isolated CODEX_HOME: auth.json symlinked from the user's home, and a config.toml
 * holding only the chosen mcp_servers sections (with their sub-tables) copied verbatim from the user's config.
 * none: no server; hub: hubServer; real: hubServer plus extraServers. No hooks or other settings are carried over.
 * Returns the directory to pass as `codexHome`.
 */
export function prepareCodexHome(
  config: ConfigName,
  opts: { userCodexHome: string; hubServer: string; extraServers: string[]; dir: string },
): string {
  const home = join(opts.dir, config);
  rmSync(home, { recursive: true, force: true });
  mkdirSync(home, { recursive: true });
  const auth = join(opts.userCodexHome, "auth.json");
  if (existsSync(auth)) symlinkSync(auth, join(home, "auth.json"));
  const wanted = config === "none" ? [] : config === "hub" ? [opts.hubServer] : [opts.hubServer, ...opts.extraServers];
  const userConfig = join(opts.userCodexHome, "config.toml");
  const blocks = existsSync(userConfig) ? tomlBlocks(readFileSync(userConfig, "utf8")) : [];
  const kept = blocks.filter((b) => wanted.some((name) => isServerBlock(b.header, name))).map((b) => b.body.trimEnd());
  writeFileSync(join(home, "config.toml"), kept.length ? kept.join("\n\n") + "\n" : "");
  return home;
}

/** Builds the argv and environment for one run; touches no files (see prepareClaudeSettings, prepareCodexHome). */
export function buildCommand(agent: Agent, config: ConfigName, question: string, opts: CommandOptions): { cmd: string[]; env: Record<string, string> } {
  if (agent === "codex") {
    if (!opts.codexHome) throw new Error("codexHome is required for codex (see prepareCodexHome)");
    return {
      cmd: ["codex", "exec", "-s", "read-only", "-C", opts.cwd, "--json", "--ephemeral", ...(opts.model ? ["-m", opts.model] : []), question],
      env: { CODEX_HOME: opts.codexHome },
    };
  }
  return {
    cmd: [
      "claude", "-p", question, "--setting-sources", "",
      "--output-format", "stream-json", "--verbose", "--no-session-persistence",
      ...(opts.model ? ["--model", opts.model] : []),
      "--disallowedTools", ...DISALLOWED_TOOLS,
      "--allowedTools", ...READ_ONLY_TOOLS, ...mcpAllowances(config, opts),
      "--settings", opts.settingsFile,
      ...pluginDirs(config, opts),
    ],
    env: {
      ENABLE_CLAUDEAI_MCP_SERVERS: "false",
      // a run must neither fill the real session log nor read an earlier run's handoff; only a seeded question needs the log
      ...(opts.seeded ? {} : { CTXHUB_SESSION_LOG: "0" }),
    },
  };
}
