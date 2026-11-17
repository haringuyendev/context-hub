// Builds the throwaway fixtures under a directory passed as argv[2] (must be a temp dir, not under the real home):
//   <dir>/plugin/   a native Antigravity plugin: plugin.json, hooks.json (all six documented events + SessionEnd,
//                   which is not documented, to see what `agy plugin validate` says), mcp_config.json,
//                   rules/AGENTS.md, skills/probe-skill/SKILL.md
//   <dir>/repo/     an empty git repo holding only dummy files (a.txt, src/b.txt)
// Everything the plugin points at is an absolute path to this directory's probe scripts.
import { mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";

const dir = resolve(process.argv[2] ?? "");
const here = dirname(new URL(import.meta.url).pathname);
if (!process.argv[2] || dir === homedir() || (dir + "/").startsWith(homedir() + "/")) {
  console.error("refusing: pass a temporary directory outside the real home");
  process.exit(2);
}
const bun = process.execPath;
const probe = (ev: string) => `${bun} ${join(here, "probe.ts")} ${ev}`;
const out = join(dir, "out");

const plugin = join(dir, "plugin");
mkdirSync(join(plugin, "rules"), { recursive: true });
mkdirSync(join(plugin, "skills", "probe-skill"), { recursive: true });
writeFileSync(join(plugin, "plugin.json"), JSON.stringify({ name: "probe-plugin", version: "0.0.1", description: "throwaway probe plugin" }, null, 2));
writeFileSync(
  join(plugin, "hooks.json"),
  JSON.stringify(
    {
      "probe-hooks": {
        SessionStart: [{ type: "command", command: probe("SessionStart") }],
        PreInvocation: [{ type: "command", command: probe("PreInvocation") }],
        PostInvocation: [{ type: "command", command: probe("PostInvocation") }],
        PreToolUse: [{ matcher: "*", hooks: [{ type: "command", command: probe("PreToolUse") }] }],
        PostToolUse: [{ matcher: "*", hooks: [{ type: "command", command: probe("PostToolUse") }] }],
        Stop: [{ type: "command", command: probe("Stop") }],
        SessionEnd: [{ type: "command", command: probe("SessionEnd") }],
      },
    },
    null,
    2,
  ),
);
writeFileSync(
  join(plugin, "mcp_config.json"),
  JSON.stringify({ mcpServers: { "plugin-echo": { command: bun, args: [join(here, "echo-mcp.ts")], env: { PROBE_OUT: out } } } }, null, 2),
);
writeFileSync(join(plugin, "rules", "AGENTS.md"), "PROBE-RULE-7391: rule shipped by the probe plugin.\n");
writeFileSync(
  join(plugin, "skills", "probe-skill", "SKILL.md"),
  "---\nname: probe-skill\ndescription: PROBE-SKILL-7391 throwaway skill shipped by the probe plugin.\n---\n\nPROBE-SKILL-BODY-7391\n",
);

const repo = join(dir, "repo");
mkdirSync(join(repo, "src"), { recursive: true });
writeFileSync(join(repo, "a.txt"), "alpha\n");
writeFileSync(join(repo, "src", "b.txt"), "beta\n");
writeFileSync(join(repo, "AGENTS.md"), "PROBE-REPO-AGENTS-7391: instruction file at the repo root.\n");
console.log(JSON.stringify({ plugin, repo, out }));
