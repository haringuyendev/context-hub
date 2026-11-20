// Run INSIDE sbx.sh: proves the profile blocks an external address, allows loopback, and hides the real config dirs.
// Usage: sbx.sh <temp-home> bun check-sandbox.ts
import { existsSync, readdirSync } from "node:fs";
import { join } from "node:path";

const results: string[] = [];

// 1. external address (TEST-NET-1, reserved, never routed) must fail fast with a permission error
const t0 = Date.now();
try {
  await fetch("http://192.0.2.1:443/", { signal: AbortSignal.timeout(4000) });
  results.push("EXTERNAL: reached (BAD)");
} catch (e) {
  results.push(`EXTERNAL: blocked after ${Date.now() - t0}ms: ${(e as Error).name}/${(e as { code?: string }).code ?? ""}`);
}

// 1b. an external host NAME must not resolve (reserved .invalid TLD: it could never resolve anyway, so the
// useful signal is the error text and the time; a permission-style failure is expected, not an NXDOMAIN answer)
const t1 = Date.now();
try {
  await fetch("http://probe-name-check.invalid/", { signal: AbortSignal.timeout(4000) });
  results.push("NAME: reached (BAD)");
} catch (e) {
  results.push(`NAME: failed after ${Date.now() - t1}ms: ${(e as Error).name}/${(e as { code?: string }).code ?? ""}`);
}

// 2. loopback must work
const srv = Bun.serve({ hostname: "127.0.0.1", port: 0, fetch: () => new Response("ok") });
try {
  const r = await fetch(`http://127.0.0.1:${srv.port}/`);
  results.push(`LOOPBACK: ${r.status} ${await r.text()}`);
} catch (e) {
  results.push(`LOOPBACK: failed (BAD): ${(e as Error).message}`);
}
srv.stop(true);

// 3. real config dirs must be unreadable (names come from the real home passed in REAL_HOME)
const real = process.env.REAL_HOME;
if (real) {
  for (const d of [".gemini", ".antigravity", ".codex", ".agents", ".ctxhub", ".config/ctxhub"]) {
    const p = join(real, d);
    try {
      readdirSync(p);
      results.push(`READ ${d}: allowed (BAD)`);
    } catch (e) {
      results.push(`READ ${d}: ${(e as { code?: string }).code ?? "error"}${existsSync(p) ? "" : " (missing)"}`);
    }
  }
}
console.log(results.join("\n"));
