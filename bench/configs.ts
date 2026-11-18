// Command lines for the benchmark agents. Flags verified 2026-11-18 against the Claude Code and Codex CLIs.
import { writeFileSync } from "node:fs";

export type Agent = "claude" | "codex";
export type ConfigName = "none" | "hub" | "real";

export type CommandOptions = {
  cwd: string;
  hubPlugin: string;
  extraPlugins: string[];
  /** Where the Claude Code settings file (git guard hook) is written. */
  settingsFile: string;
  model?: string;
};

const GUARD_PATH = new URL("./guard-git.ts", import.meta.url).pathname;

// Bash stays open for git (the PreToolUse guard refuses every non-read-only git call) and read-only shell tools.
const READ_ONLY_TOOLS = [
  "Read", "Grep", "Glob", "Bash(git:*)",
  "Bash(ls:*)", "Bash(rg:*)", "Bash(grep:*)", "Bash(find:*)", "Bash(cat:*)", "Bash(head:*)", "Bash(tail:*)", "Bash(wc:*)",
];
const DISALLOWED_TOOLS = ["Edit", "Write", "NotebookEdit", "Agent"];

/** Claude Code settings that route every Bash call through the git guard. */
export function guardSettings(): { hooks: { PreToolUse: { matcher: string; hooks: { type: "command"; command: string }[] }[] } } {
  return { hooks: { PreToolUse: [{ matcher: "Bash", hooks: [{ type: "command", command: `bun ${JSON.stringify(GUARD_PATH)}` }] }] } };
}

function pluginDirs(config: ConfigName, opts: CommandOptions): string[] {
  const dirs = config === "none" ? [] : config === "hub" ? [opts.hubPlugin] : [opts.hubPlugin, ...opts.extraPlugins];
  return dirs.flatMap((dir) => ["--plugin-dir", dir]);
}

/**
 * Builds the argv and environment for one run. For claude it also writes `opts.settingsFile`
 * (the git guard hook), so the file the command points at always exists.
 * Codex has no per-run plugin flags (its MCP servers come from the user's own config), so the
 * command is the same for every configuration; the read-only sandbox is its guard.
 */
export function buildCommand(agent: Agent, config: ConfigName, question: string, opts: CommandOptions): { cmd: string[]; env: Record<string, string> } {
  if (agent === "codex") {
    return {
      cmd: ["codex", "exec", "-s", "read-only", "-C", opts.cwd, "--json", "--ephemeral", ...(opts.model ? ["-m", opts.model] : []), question],
      env: {},
    };
  }
  writeFileSync(opts.settingsFile, JSON.stringify(guardSettings(), null, 2));
  return {
    cmd: [
      "claude", "-p", question, "--setting-sources", "", "--strict-mcp-config",
      "--output-format", "stream-json", "--verbose", "--no-session-persistence",
      ...(opts.model ? ["--model", opts.model] : []),
      "--disallowedTools", ...DISALLOWED_TOOLS,
      "--allowedTools", ...READ_ONLY_TOOLS,
      "--settings", opts.settingsFile,
      ...pluginDirs(config, opts),
    ],
    env: { ENABLE_CLAUDEAI_MCP_SERVERS: "false" },
  };
}
