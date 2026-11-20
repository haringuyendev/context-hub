// Fixtures for the large-output sample questions: a generated log file and a local page server. No project data.
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";

export const BIG_LOG_MARKER = "E-7431";
export const PAGE_MARKER = "PX-2290";

/** Writes ~20k deterministic log lines with exactly one ERROR line carrying `E-7431` (not committed: generated into the output dir). */
export function generateBigLog(path: string, lines = 20000): void {
  mkdirSync(dirname(path), { recursive: true });
  const out: string[] = [];
  for (let i = 1; i <= lines; i++) {
    out.push(i === Math.floor(lines * 0.73)
      ? `2026-11-21T10:${String(i % 60).padStart(2, "0")}:00Z ERROR payment-sync code=${BIG_LOG_MARKER} reason="duplicate invoice batch" line=${i}`
      : `2026-11-21T10:${String(i % 60).padStart(2, "0")}:00Z INFO worker-${i % 8} handled request id=${i} status=200 took=${(i * 7) % 90}ms`);
  }
  writeFileSync(path, out.join("\n") + "\n");
}

/** Starts a tiny local server on a free port whose page is long and holds one fact (`PX-2290`). Caller must `stop()` it. */
export function startPageServer(): { url: string; stop: () => void } {
  const rows = Array.from({ length: 600 }, (_, i) => `<li>Release note ${i + 1}: minor wording change in module ${i % 17}.</li>`);
  rows[411] = `<li>Release note 412: the clinic code for the pilot ward is ${PAGE_MARKER}.</li>`;
  const html = `<!doctype html><html><head><title>Release notes</title></head><body><h1>Release notes</h1><ul>${rows.join("\n")}</ul></body></html>`;
  const server = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: () => new Response(html, { headers: { "content-type": "text/html" } }) });
  return { url: `http://127.0.0.1:${server.port}/`, stop: () => void server.stop(true) };
}
