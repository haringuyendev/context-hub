// Fake Gemini-API model for the Antigravity probes. Listens on 127.0.0.1 only, logs every request into
// <out>/req-<n>.json (method, path, body; the api-key header value is never written), and answers
// :generateContent / :streamGenerateContent calls from a script of turns.
// Usage: bun fake-gemini.ts <out-dir> <script.json> [port]
//   script.json = { "turns": [ { "text": "..." } | { "call": { "name": "...", "args": {...} } } , ... ] }
// Each model call consumes the next turn; when the script is exhausted the last turn's text "DONE" is repeated.
// Refuses to start when HOME is the real home (the probes must run via sbx.sh with a temporary HOME).
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { findMarkedTempRoot } from "./guard.ts";

const [outDir, scriptPath, portArg] = process.argv.slice(2);
if (!outDir || !scriptPath) {
  console.error("usage: bun fake-gemini.ts <out-dir> <script.json> [port]");
  process.exit(2);
}
if (!process.env.AGY_PROBE_TEMP_HOME) {
  console.error("refusing to run: AGY_PROBE_TEMP_HOME is not set (run the probes through sbx.sh with a temporary HOME)");
  process.exit(2);
}
if (!findMarkedTempRoot(outDir)) {
  console.error("refusing to run: the out dir is not inside a marked temporary probe directory (.agy-probe-root)");
  process.exit(2);
}
mkdirSync(outDir, { recursive: true });
const script = JSON.parse(readFileSync(scriptPath, "utf8")) as { turns: Array<{ text?: string; call?: { name: string; args: unknown } }> };
let n = 0;
let turn = 0;

const MODELS = ["gemini-probe"];
const modelJson = (name: string) => ({
  name: `models/${name}`,
  version: "001",
  displayName: name,
  description: "probe",
  inputTokenLimit: 1000000,
  outputTokenLimit: 65536,
  supportedGenerationMethods: ["generateContent", "streamGenerateContent", "countTokens"],
});

function candidate(t: { text?: string; call?: { name: string; args: unknown } }) {
  const parts = t.call ? [{ functionCall: { name: t.call.name, args: t.call.args } }] : [{ text: t.text ?? "DONE" }];
  return {
    candidates: [{ content: { role: "model", parts }, finishReason: "STOP", index: 0 }],
    usageMetadata: { promptTokenCount: 10, candidatesTokenCount: 5, totalTokenCount: 15 },
    modelVersion: "gemini-probe",
  };
}

const server = Bun.serve({
  hostname: "127.0.0.1",
  port: portArg ? Number(portArg) : 0,
  async fetch(req) {
    const url = new URL(req.url);
    const body = req.method === "POST" ? await req.text() : "";
    n += 1;
    writeFileSync(`${outDir}/req-${String(n).padStart(3, "0")}.json`, JSON.stringify({ at: Date.now(), method: req.method, path: url.pathname, query: url.search.replace(/key=[^&]*/g, "key=<redacted>"), body }, null, 2));
    const p = url.pathname;
    if (req.method === "GET" && /\/models\/?$/.test(p)) return Response.json({ models: MODELS.map(modelJson) });
    if (req.method === "GET" && /\/models\/[^/:]+$/.test(p)) return Response.json(modelJson(p.split("/").pop()!));
    if (req.method === "POST" && p.endsWith(":countTokens")) return Response.json({ totalTokens: 10 });
    if (req.method === "POST" && /:(stream)?[gG]enerateContent$/.test(p)) {
      const t = script.turns[Math.min(turn, script.turns.length - 1)] ?? { text: "DONE" };
      const isLast = turn >= script.turns.length;
      turn += 1;
      const payload = candidate(isLast ? { text: "DONE" } : t);
      if (p.includes(":stream")) {
        return new Response(`data: ${JSON.stringify(payload)}\r\n\r\n`, { headers: { "content-type": "text/event-stream" } });
      }
      return Response.json(payload);
    }
    return Response.json({ error: { code: 404, message: "probe: unknown route", status: "NOT_FOUND" } }, { status: 404 });
  },
});
writeFileSync(`${outDir}/port.txt`, String(server.port));
console.log(`fake-gemini listening on 127.0.0.1:${server.port}`);
