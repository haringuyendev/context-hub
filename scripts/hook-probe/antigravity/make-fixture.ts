// Builds the throwaway fixtures under a directory passed as argv[2] (must be a temp dir, not under the real home):
//   <dir>/plugin/   a native Antigravity plugin: plugin.json, hooks.json (all six documented events + SessionEnd,
//                   which is not documented, to see what `agy plugin validate` says), mcp_config.json,
//                   rules/AGENTS.md, skills/probe-skill/SKILL.md
//   <dir>/repo/     an empty git repo holding only dummy files (a.txt, src/b.txt)
// Everything the plugin points at is an absolute path to this directory's probe scripts.
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { requireTempDir } from "./guard.ts";

const dir = requireTempDir(process.argv[2], { create: true });
const here = dirname(new URL(import.meta.url).pathname);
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
mkdirSync(join(dir, "home", "tmp"), { recursive: true });
const git = (...a: string[]) => Bun.spawnSync(["git", "-C", repo, "-c", "user.name=probe", "-c", "user.email=probe@example.invalid", ...a]);
git("init", "-q");
git("add", "-A");
git("commit", "-qm", "init");

// <dir>/sample/: the hooks.json of the contract's "Cấu hình mẫu", character for character (relative commands, bare
// `bun`, --agent argument, alternation matcher, 5 s / 30 s timeouts); hooks/hook.ts only records how it was run.
const sample = join(dir, "sample");
mkdirSync(join(sample, "hooks"), { recursive: true });
writeFileSync(join(sample, "plugin.json"), JSON.stringify({ name: "sample-plugin", version: "0.0.1", description: "throwaway sample plugin" }, null, 2));
const sh = (script: string) => ({ type: "command", command: `bun ./hooks/${script}`, timeout: 5 });
writeFileSync(
  join(sample, "hooks.json"),
  JSON.stringify(
    {
      "sample-hooks": {
        SessionStart: [{ ...sh("hook.ts --agent antigravity") }],
        PreInvocation: [{ ...sh("hook.ts --agent antigravity") }],
        PostToolUse: [{ matcher: "read_file|edit_file|write_file", hooks: [{ ...sh("hook.ts --agent antigravity") }] }],
        Stop: [{ type: "command", command: "bun ./hooks/stop.ts", timeout: 30 }],
      },
    },
    null,
    2,
  ),
);
const recorder = `import { appendFileSync, mkdirSync } from "node:fs";
const out = process.env.PROBE_OUT;
const stdin = await Bun.stdin.text();
if (out) {
  mkdirSync(out, { recursive: true });
  let ev = "?";
  try { ev = JSON.parse(stdin).hookEventName; } catch {}
  appendFileSync(out + "/sample.log", JSON.stringify({ script: import.meta.file, event: ev, argv: process.argv.slice(2), cwd: process.cwd(), bunOnPath: Bun.which("bun") !== null, pluginRootEnv: process.env.PLUGIN_ROOT ?? null }) + "\\n");
}
console.log("{}");
`;
writeFileSync(join(sample, "hooks", "hook.ts"), recorder);
writeFileSync(join(sample, "hooks", "stop.ts"), recorder);
writeFileSync(join(dir, "stdin.ndjson"), '{"event":"user","message":{"content":[{"type":"text","text":"first prompt"}]}}\n{"event":"user","message":{"content":[{"type":"text","text":"second prompt"}]}}\n');
console.log(JSON.stringify({ plugin, sample, repo, out }));
