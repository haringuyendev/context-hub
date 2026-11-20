// Fixtures for the large-output sample questions: a generated log file and a local page server. No project data.
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";

export const PAGE_MARKER = "PX-2290";

const WORKERS = 13;
const isWarn = (i: number) => (i % 5 === 0 && (i * i) % WORKERS < 6) || (i % 97 === 0 && i % WORKERS === 4);

/** What the generated log holds, computed with the same rules as the file: distinct worker ids and the worker with most WARN lines. */
export function bigLogFacts(lines = 20000): { workers: number; topWarnWorker: string; topWarnCount: number } {
  const warn = new Map<number, number>();
  const seen = new Set<number>();
  for (let i = 1; i <= lines; i++) {
    seen.add(i % WORKERS);
    if (isWarn(i)) warn.set(i % WORKERS, (warn.get(i % WORKERS) ?? 0) + 1);
  }
  const [top, count] = [...warn].sort((x, y) => y[1] - x[1])[0]!;
  return { workers: seen.size, topWarnWorker: `worker-${top}`, topWarnCount: count };
}

/** Writes ~20k deterministic log lines (not committed: generated into the output dir). Answering needs the whole file: ids and WARN lines are spread over all of it. */
export function generateBigLog(path: string, lines = 20000): void {
  mkdirSync(dirname(path), { recursive: true });
  const out: string[] = [];
  for (let i = 1; i <= lines; i++) {
    const ts = `2026-11-21T10:${String(i % 60).padStart(2, "0")}:00Z`;
    out.push(isWarn(i)
      ? `${ts} WARN worker-${i % WORKERS} slow request id=${i} took=${900 + (i % 90)}ms`
      : `${ts} INFO worker-${i % WORKERS} handled request id=${i} status=200 took=${(i * 7) % 90}ms`);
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
