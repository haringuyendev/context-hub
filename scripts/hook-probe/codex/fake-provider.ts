// Local fake model provider speaking the OpenAI Responses API (SSE), loopback only.
// Usage: bun fake-provider.ts <out-dir> <script.json>
//   <script.json> = array; element n is the list of output items returned for the n-th POST .../responses.
//   After the script runs out, every further request gets a short assistant message.
// Writes <out-dir>/port, <out-dir>/requests/req-<n>.json (raw request bodies) and <out-dir>/server.log.
// Optional 3rd argument <repo-dir>: replaces the token __REPO__ in the script (for absolute-path cases).
// Refuses to run unless CODEX_HOME is set to a temporary directory (not the real ~/.codex).
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { requireTempCodexHome } from "./guard";

requireTempCodexHome();
const [out, scriptPath, repoDir] = process.argv.slice(2);
if (!out || !scriptPath) {
  console.error("usage: CODEX_HOME=<tmp> bun fake-provider.ts <out-dir> <script.json> [<repo-dir>]");
  process.exit(2);
}
mkdirSync(`${out}/requests`, { recursive: true });
const script: unknown[][] = JSON.parse(readFileSync(scriptPath, "utf8").replaceAll("__REPO__", repoDir ?? "__REPO__"));
const log = (m: string) => appendFileSync(`${out}/server.log`, `${new Date().toISOString()} ${m}\n`);
let n = 0;

const sse = (events: unknown[]) =>
  events.map((e: any) => `event: ${e.type}\ndata: ${JSON.stringify(e)}\n\n`).join("");

const server = Bun.serve({
  hostname: "127.0.0.1",
  port: 0,
  async fetch(req) {
    const url = new URL(req.url);
    const body = req.method === "POST" ? await req.text() : "";
    log(`${req.method} ${url.pathname}${url.search} bytes=${body.length}`);
    if (req.method === "POST" && url.pathname.endsWith("/responses")) {
      n += 1;
      writeFileSync(`${out}/requests/req-${n}.json`, body);
      const items = script[n - 1] ?? [
        { type: "message", role: "assistant", content: [{ type: "output_text", text: "FAKE-FINAL" }] },
      ];
      const id = `resp_fake_${n}`;
      const events: unknown[] = [{ type: "response.created", response: { id } }];
      items.forEach((item: any, i) => {
        events.push({ type: "response.output_item.added", output_index: i, item });
        events.push({ type: "response.output_item.done", output_index: i, item });
      });
      events.push({
        type: "response.completed",
        response: { id, usage: { input_tokens: 1, input_tokens_details: null, output_tokens: 1, output_tokens_details: null, total_tokens: 2 } },
      });
      return new Response(sse(events), { headers: { "content-type": "text/event-stream" } });
    }
    if (url.pathname.endsWith("/models")) return Response.json({ models: [] });
    return new Response("not found", { status: 404 });
  },
});
writeFileSync(`${out}/port`, String(server.port));
log(`listening 127.0.0.1:${server.port}`);
