// Throwaway probe: records stdin of each hook call into $PROBE_OUT/<event>-<n>.json
import { mkdirSync, readdirSync, writeFileSync } from "node:fs";

const event = process.argv[2] ?? "Unknown";
const out = process.env.PROBE_OUT;
if (!out) process.exit(0);
mkdirSync(out, { recursive: true });

const stdin = await Bun.stdin.text();
const n = readdirSync(out).filter((f) => new RegExp(`^${event}-\\d+\\.json$`).test(f)).length + 1;
writeFileSync(`${out}/${event}-${n}.json`, JSON.stringify({ at: Date.now(), argv: process.argv.slice(2), stdin }, null, 2));

const marker = `PROBE-${event.toUpperCase()}-7391`;
if (["SessionStart", "UserPromptSubmit", "PreToolUse", "PostToolUse"].includes(event)) {
  console.log(JSON.stringify({ hookSpecificOutput: { hookEventName: event, additionalContext: marker } }));
} else if (event === "Stop") {
  if (n === 1) console.log(JSON.stringify({ decision: "block", reason: marker }));
} else if (event === "SessionEnd") {
  const t0 = Date.now();
  for (let i = 1; i <= 6; i++) {
    await Bun.sleep(500);
    writeFileSync(`${out}/SessionEnd-tick-${i}.txt`, String(Date.now() - t0));
  }
  writeFileSync(`${out}/SessionEnd-done.txt`, `finished after ${Date.now() - t0}ms`);
}
