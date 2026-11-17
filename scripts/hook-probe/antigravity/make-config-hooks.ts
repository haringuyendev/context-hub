// Writes extra hook declarations for the timeout / location probes (temp dirs only):
//   bun make-config-hooks.ts <temp-dir> <timeout-seconds|none>
//   <temp-dir>/home/.gemini/config/hooks.json   global hooks: "g-slow" (PreInvocation -> probe Slow, with the given timeout)
//   <temp-dir>/repo/.agents/hooks.json          project hooks: "p-start" (SessionStart -> probe ProjStart)
import { mkdirSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";

const dir = resolve(process.argv[2] ?? "");
if (!process.argv[2] || dir === homedir() || (dir + "/").startsWith(homedir() + "/")) {
  console.error("refusing: pass a temporary directory outside the real home");
  process.exit(2);
}
const timeout = process.argv[3] ?? "none";
const here = dirname(new URL(import.meta.url).pathname);
const probe = (ev: string) => `${process.execPath} ${join(here, "probe.ts")} ${ev}`;

mkdirSync(join(dir, "home/.gemini/config"), { recursive: true });
const slow: Record<string, unknown> = { type: "command", command: probe("Slow") };
if (timeout !== "none") slow.timeout = Number(timeout);
writeFileSync(join(dir, "home/.gemini/config/hooks.json"), JSON.stringify({ "g-slow": { PreInvocation: [slow] } }, null, 2));
mkdirSync(join(dir, "repo/.agents"), { recursive: true });
writeFileSync(join(dir, "repo/.agents/hooks.json"), JSON.stringify({ "p-start": { SessionStart: [{ type: "command", command: probe("ProjStart") }] } }, null, 2));
console.log("written");
