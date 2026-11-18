import { afterAll, describe, expect, test } from "bun:test";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { buildCommand, type ConfigName } from "../bench/configs";

const dir = mkdtempSync(join(tmpdir(), "bench-configs-"));
afterAll(() => rmSync(dir, { recursive: true, force: true }));

const opts = { cwd: "/work/repo", hubPlugin: "/plugins/hub", extraPlugins: ["/plugins/a", "/plugins/b"], settingsFile: join(dir, "settings.json") };
const claude = (config: ConfigName, extra: Partial<typeof opts> & { model?: string } = {}) => buildCommand("claude", config, "câu hỏi?", { ...opts, ...extra });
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
      expect(cmd).toContain("--strict-mcp-config");
      expect(cmd).toContain("--no-session-persistence");
      expect(valuesAfter(cmd, "--output-format")).toEqual(["stream-json"]);
      expect(env.ENABLE_CLAUDEAI_MCP_SERVERS).toBe("false");
    }
  });

  test("none loads no plugin, hub loads only the hub plugin, real loads hub plus the extra plugins", () => {
    expect(pluginDirs(claude("none").cmd)).toEqual([]);
    expect(pluginDirs(claude("hub").cmd)).toEqual(["/plugins/hub"]);
    expect(pluginDirs(claude("real").cmd)).toEqual(["/plugins/hub", "/plugins/a", "/plugins/b"]);
  });

  test("claude gets the git guard as a pre-tool hook and cannot edit", () => {
    const { cmd } = claude("hub", { model: "sonnet" });
    expect(valuesAfter(cmd, "--settings")).toEqual([opts.settingsFile]);
    expect(valuesAfter(cmd, "--model")).toEqual(["sonnet"]);
    const settings = JSON.parse(readFileSync(opts.settingsFile, "utf8"));
    const hook = settings.hooks.PreToolUse[0];
    expect(hook.matcher).toBe("Bash");
    expect(hook.hooks[0].type).toBe("command");
    expect(hook.hooks[0].command).toContain("bench/guard-git.ts");
    expect(valuesAfter(cmd, "--disallowedTools")).toEqual(["Edit", "Write", "NotebookEdit", "Agent"]);
    expect(valuesAfter(cmd, "--allowedTools")).not.toContain("Edit");
  });

  test("Bash is allowed for git and the read-only shell commands only", () => {
    const allowed = valuesAfter(claude("none").cmd, "--allowedTools");
    const bash = allowed.filter((t) => t.startsWith("Bash"));
    expect(bash).toContain("Bash(git:*)");
    expect(allowed).not.toContain("Bash");
    for (const t of bash) expect(t).toMatch(/^Bash\((git|ls|rg|grep|find|cat|head|tail|wc):\*\)$/);
    for (const forbidden of ["rm", "mv", "cp", "curl", "sed", "bun", "sh"]) expect(bash).not.toContain(`Bash(${forbidden}:*)`);
  });

  test("codex runs in its read-only sandbox", () => {
    for (const config of ["none", "hub", "real"] as const) {
      const { cmd, env } = buildCommand("codex", config, "câu hỏi?", opts);
      expect(cmd.slice(0, 2)).toEqual(["codex", "exec"]);
      expect(valuesAfter(cmd, "-s")).toEqual(["read-only"]);
      expect(valuesAfter(cmd, "-C")).toEqual(["/work/repo"]);
      expect(cmd).toContain("--json");
      expect(cmd).toContain("--ephemeral");
      expect(cmd.at(-1)).toBe("câu hỏi?");
      expect(env).toEqual({});
    }
  });
});
