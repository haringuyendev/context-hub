import { readConfig, readToken } from "../core/config.ts";
import { ensureServer } from "../core/server.ts";

/** stdio MCP bridge: one JSON-RPC message per stdin line goes to `<server_url>/mcp`, the answer goes to stdout. */
const REQUEST_TIMEOUT_MS = 120_000;

type Id = string | number | null;

const write = (message: unknown) => process.stdout.write(JSON.stringify(message) + "\n");
const failure = (id: Id, code: number, message: string) => ({ jsonrpc: "2.0", id, error: { code, message } });

let serverChecked: Promise<boolean> | null = null;

/** Posts one message; null when the hub could not be reached. The token only ever travels in the bearer header. */
async function post(url: string, token: string, line: string): Promise<Response | null> {
  try {
    return await fetch(url, {
      method: "POST",
      headers: { authorization: `Bearer ${token}`, "content-type": "application/json", accept: "application/json, text/event-stream" },
      body: line,
      signal: AbortSignal.timeout(REQUEST_TIMEOUT_MS),
    });
  } catch {
    return null;
  }
}

async function forward(line: string): Promise<void> {
  let id: Id = null;
  let isRequest = true;
  try {
    const message = JSON.parse(line);
    if (message === null || typeof message !== "object" || Array.isArray(message)) throw new Error("not an object");
    isRequest = message.id !== undefined;
    id = message.id ?? null;
  } catch {
    write(failure(null, -32700, "dòng không phải JSON-RPC hợp lệ"));
    return;
  }
  const unreachable = (why: string) => { if (isRequest) write(failure(id, -32000, why)); };

  const cfg = readConfig();
  const token = readToken();
  if (!cfg || !token) return unreachable("chưa có cấu hình hub: chạy `bun <install_dir>/src/admin.ts init` hoặc enrol");
  const url = cfg.server_url.replace(/\/+$/, "") + "/mcp";

  serverChecked ??= ensureServer(cfg);
  await serverChecked;
  let res = await post(url, token, line);
  if (!res && (await ensureServer(cfg))) res = await post(url, token, line); // the hub went away mid-session and came back
  if (!res) return unreachable(`không kết nối được hub ${cfg.server_url}`);

  if (!isRequest) return; // a notification gets no answer
  const text = await res.text();
  let answer: unknown;
  try {
    answer = JSON.parse(text);
  } catch {
    return unreachable(`hub trả lời không đọc được (HTTP ${res.status})`);
  }
  if ((answer as { jsonrpc?: unknown } | null)?.jsonrpc !== "2.0") return unreachable(`hub từ chối yêu cầu (HTTP ${res.status})`);
  write(answer);
}

const pending = new Set<Promise<void>>();
let buffered = "";
const take = (line: string) => {
  if (line.trim() === "") return;
  const job: Promise<void> = forward(line).catch(() => { /* a bridge must outlive any single message */ }).finally(() => pending.delete(job));
  pending.add(job);
};

const decoder = new TextDecoder();
for await (const chunk of Bun.stdin.stream()) {
  buffered += decoder.decode(chunk, { stream: true });
  let newline: number;
  while ((newline = buffered.indexOf("\n")) >= 0) {
    take(buffered.slice(0, newline));
    buffered = buffered.slice(newline + 1);
  }
}
take(buffered);
await Promise.all(pending);
process.exit(0);
