// Offline probe (no model call, no login): start `codex app-server` over stdio, send ONE request,
// print the raw JSON-RPC response. Used for `hooks/list`, `mcpServerStatus/list`, `config/read`.
// Usage: CODEX_HOME=<tmp dir> bun app-rpc.ts <dummy-repo-dir> <method> '<params-json>'
import { spawn } from "node:child_process";
import { requireTempCodexHome } from "./guard";

requireTempCodexHome();

const [cwd, method, paramsJson = "{}"] = process.argv.slice(2);
if (!cwd || !method || !process.env.CODEX_HOME) {
  console.error("usage: CODEX_HOME=<tmp> bun app-rpc.ts <dummy-repo-dir> <method> '<params-json>'");
  process.exit(2);
}
const p = spawn("codex", ["app-server", "--listen", "stdio://"], { cwd, stdio: ["pipe", "pipe", "ignore"] });
let buf = "";
const pending = new Map<number, (v: unknown) => void>();
p.stdout.setEncoding("utf8");
p.stdout.on("data", (c: string) => {
  buf += c;
  let i: number;
  while ((i = buf.indexOf("\n")) >= 0) {
    const line = buf.slice(0, i);
    buf = buf.slice(i + 1);
    try {
      const m = JSON.parse(line);
      if (m.id !== undefined && pending.has(m.id)) pending.get(m.id)!(m);
    } catch {}
  }
});
const call = (id: number, m: string, params: unknown) =>
  new Promise((res) => {
    pending.set(id, res);
    p.stdin.write(JSON.stringify({ jsonrpc: "2.0", id, method: m, params }) + "\n");
  });

await call(1, "initialize", { clientInfo: { name: "probe", version: "0" }, capabilities: {} });
p.stdin.write(JSON.stringify({ jsonrpc: "2.0", method: "initialized" }) + "\n");
const res = await call(2, method, JSON.parse(paramsJson));
console.log(JSON.stringify(res));
await Bun.sleep(1500); // let lazily started MCP servers write their logs
p.kill();
process.exit(0);
