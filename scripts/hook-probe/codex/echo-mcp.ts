// Minimal stdio MCP server (newline-delimited JSON-RPC) with one tool: probe_echo.
// Logs what it receives into $PROBE_OUT/mcp.log (only when PROBE_OUT is set).
import { appendFileSync } from "node:fs";

const log = (m: string) => process.env.PROBE_OUT && appendFileSync(`${process.env.PROBE_OUT}/mcp.log`, m + "\n");
log(`started pid=${process.pid} cwd=${process.cwd()} argv1=${process.argv[1]}`);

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
    const msg = JSON.parse(line);
    log(`recv ${msg.method}`);
    if (msg.method === "initialize") {
      send({ jsonrpc: "2.0", id: msg.id, result: { protocolVersion: msg.params?.protocolVersion ?? "2024-11-05", capabilities: { tools: {} }, serverInfo: { name: "probe-echo", version: "0.0.1" } } });
    } else if (msg.method === "tools/list") {
      send({ jsonrpc: "2.0", id: msg.id, result: { tools: [{ name: "probe_echo", description: "Echo text back", inputSchema: { type: "object", properties: { text: { type: "string" } }, required: ["text"] } }] } });
    } else if (msg.method === "tools/call") {
      send({ jsonrpc: "2.0", id: msg.id, result: { content: [{ type: "text", text: `echo: ${msg.params?.arguments?.text}` }] } });
    } else if (msg.id !== undefined) {
      send({ jsonrpc: "2.0", id: msg.id, result: {} });
    }
  }
});
