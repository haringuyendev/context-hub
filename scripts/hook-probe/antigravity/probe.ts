// Throwaway Antigravity hook probe. Records the stdin of every call into $PROBE_OUT/<event>-<n>.json
// (with argv, cwd, selected env var names, timestamp) and prints the documented output shape for the event.
// Usage in a hook command:  bun probe.ts <EventName>      (PROBE_OUT must point to a temporary directory)
import { mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { findMarkedTempRoot } from "./guard.ts";

const event = process.argv[2] ?? "Unknown";
const out = process.env.PROBE_OUT;
// a hook must never disturb the agent: not a marked temp probe directory means write nothing, exit 0, say nothing
if (!out || !findMarkedTempRoot(out)) process.exit(0);
mkdirSync(out, { recursive: true });

const stdin = await Bun.stdin.text();
const n = readdirSync(out).filter((f) => new RegExp(`^${event}-\\d+\\.json$`).test(f)).length + 1;
writeFileSync(
  `${out}/${event}-${n}.json`,
  JSON.stringify(
    {
      at: Date.now(),
      argv: process.argv.slice(2),
      cwd: process.cwd(),
      envKeys: Object.keys(process.env).filter((k) => /^(PROBE|ANTIGRAVITY|AGY|PLUGIN|CLAUDE|HOME$)/.test(k)),
      stdin,
    },
    null,
    2,
  ),
);

const marker = `PROBE-${event.toUpperCase()}-7391`;
const say = (m: string) => ({ injectSteps: [{ systemMessage: { systemMessage: m } }] });
switch (event) {
  case "SessionStart":
    console.log(JSON.stringify(say(marker)));
    break;
  case "PreInvocation":
    // only the first call injects, so the transcript shows exactly where one marker lands
    // with PROBE_PRE_ALWAYS=1 it injects on every call instead (marker gets the call number)
    console.log(JSON.stringify(process.env.PROBE_PRE_ALWAYS ? say(`${marker}-N${n}`) : n === 1 ? say(marker) : {}));
    break;
  case "PostInvocation":
    // documented to accept the same injectSteps as PreInvocation; first call only, to see where it lands
    console.log(JSON.stringify(n === 1 ? say(marker) : {}));
    break;
  case "PreToolUse":
    console.log(JSON.stringify({ decision: "allow", reason: marker }));
    break;
  case "PostToolUse":
    // the documented output is {}; the extra injectSteps on the first call tests whether it is honoured anyway
    console.log(JSON.stringify(n === 1 ? say(marker) : {}));
    break;
  case "Stop":
    // first stop is refused once, the second is allowed
    console.log(JSON.stringify(n === 1 ? { decision: "continue", reason: marker } : {}));
    break;
  case "Slow": {
    // timeout probe: ticks every 500 ms for 4 s; a tick missing from the output dir means the process was cut
    const t0 = Date.now();
    const ticks = Number(process.env.PROBE_SLOW_TICKS ?? 8);
    for (let i = 1; i <= ticks; i++) {
      await Bun.sleep(500);
      writeFileSync(`${out}/Slow-tick-${i}.txt`, String(Date.now() - t0));
    }
    console.log(JSON.stringify(say(marker)));
    break;
  }
  case "SessionEnd": {
    const t0 = Date.now();
    for (let i = 1; i <= 6; i++) {
      await Bun.sleep(500);
      writeFileSync(`${out}/SessionEnd-tick-${i}.txt`, String(Date.now() - t0));
    }
    break;
  }
  default:
    console.log("{}");
}
