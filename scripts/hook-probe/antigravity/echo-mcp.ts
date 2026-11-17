// Throwaway MCP stdio server for the Antigravity probes: answers initialize / tools/list / tools/call over
// newline-delimited JSON-RPC and logs every request into $PROBE_OUT/mcp.log (plus its cwd and argv).
// Declare it in mcp_config.json with env { "PROBE_OUT": "<temp dir>" }.
import { appendFileSync, mkdirSync } from "node:fs";
import { findMarkedTempRoot } from "./guard.ts";

const out = process.env.PROBE_OUT;
// not a marked temp probe directory: write nothing, exit 0, say nothing (the server never starts)
if (!out || !findMarkedTempRoot(out)) process.exit(0);
mkdirSync(out, { recursive: true });
const log = (o: unknown) => appendFileSync(`${out}/mcp.log`, JSON.stringify(o) + "\n");
log({ started: true, cwd: process.cwd(), argv: process.argv.slice(2), envKeys: Object.keys(process.env).filter((k) => /^(PROBE|ANTIGRAVITY|AGY|PLUGIN)/.test(k)) });

const send = (o: unknown) => process.stdout.write(JSON.stringify(o) + "\n");
let buf = "";
process.stdin.setEncoding("utf8");
process.stdin.on("data", (chunk: string) => {
  buf += chunk;
  let i: number;
  while ((i = buf.indexOf("\n")) >= 0) {
    const line = buf.slice(0, i).trim();
    buf = buf.slice(i + 1);
    if (!line) continue;
    let m: { id?: number; method?: string; params?: { name?: string; arguments?: unknown } };
    try {
      m = JSON.parse(line);
    } catch {
      continue;
    }
    log({ method: m.method, id: m.id, params: m.params });
    if (m.method === "initialize") {
      send({ jsonrpc: "2.0", id: m.id, result: { protocolVersion: "2025-03-26", capabilities: { tools: {} }, serverInfo: { name: "probe-echo", version: "0.0.1" } } });
    } else if (m.method === "tools/list") {
      send({ jsonrpc: "2.0", id: m.id, result: { tools: [{ name: "probe_echo", description: "Echo text back (probe).", inputSchema: { type: "object", properties: { text: { type: "string" } }, required: ["text"] } }] } });
    } else if (m.method === "tools/call") {
      const a = (m.params?.arguments ?? {}) as { text?: string };
      send({ jsonrpc: "2.0", id: m.id, result: { content: [{ type: "text", text: `ECHO:${a.text ?? ""}` }] } });
    } else if (m.id !== undefined) {
      send({ jsonrpc: "2.0", id: m.id, error: { code: -32601, message: "method not found" } });
    }
  }
});
