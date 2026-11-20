import { readConfig, readToken } from "../core/config.ts";
import { cachedContext, rootOfDir } from "../core/repo.ts";
import { ensureServer } from "../core/server.ts";
import { LOCAL_TOOLS, callLocalTool, newSession } from "../core/local-tools.ts";

/** stdio MCP bridge: one JSON-RPC message per stdin line goes to `<server_url>/mcp`, the answer goes to stdout. */
const REQUEST_TIMEOUT_MS = 120_000;
const HUB_CALL_TIMEOUT_MS = 1_200; // a local tool never waits longer than this for the hub

type Id = string | number | null;

const write = (message: unknown) => process.stdout.write(JSON.stringify(message) + "\n");
const failure = (id: Id, code: number, message: string) => ({ jsonrpc: "2.0", id, error: { code, message } });

let serverChecked: Promise<boolean> | null = null;
const session = newSession();
const projectDir = process.cwd(); // fixed at start: the root hub_exec must stay inside
const isLocalTool = (name: unknown) => LOCAL_TOOLS.some((t) => t.name === name);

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

/**
 * The `hub` tool called from a local tool: the parsed JSON-RPC `result`, or null on timeout, network failure or missing
 * config, or `{ error }` when the hub answered with a refusal. It never starts the server; the repo comes from the cache the hooks keep, with no hub request and no process.
 */
async function callHub(args: object): Promise<unknown> {
  try {
    const cfg = readConfig();
    const token = readToken();
    if (!cfg || !token) return null;
    const root = rootOfDir(projectDir);
    const repo = root ? cachedContext(root)?.cfg : null;
    const scope = repo ? { project: repo.project, repo: repo.repo } : {};
    const body = JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "hub", arguments: { ...scope, ...args } } });
    const res = await fetch(cfg.server_url.replace(/\/+$/, "") + "/mcp", {
      method: "POST",
      headers: { authorization: `Bearer ${token}`, "content-type": "application/json", accept: "application/json, text/event-stream" },
      body,
      signal: AbortSignal.timeout(HUB_CALL_TIMEOUT_MS),
    });
    // a refusal is a value, not null, so the caller can say why; it never carries the token
    if (!res.ok) return { error: `HTTP ${res.status}` };
    const answer = JSON.parse(await res.text()) as { jsonrpc?: unknown; result?: unknown; error?: { message?: unknown } } | null;
    if (answer?.jsonrpc !== "2.0") return { error: "hub trả lời không phải JSON-RPC" };
    if (answer.error) return { error: typeof answer.error.message === "string" ? answer.error.message : "lỗi JSON-RPC" };
    return answer.result ?? null;
  } catch {
    return null;
  }
}

async function forward(line: string): Promise<void> {
  let id: Id = null;
  let isRequest = true;
  let message: { id?: Id; method?: unknown; params?: any } = {};
  try {
    message = JSON.parse(line);
    if (message === null || typeof message !== "object" || Array.isArray(message)) throw new Error("not an object");
    isRequest = message.id !== undefined;
    id = message.id ?? null;
  } catch {
    write(failure(null, -32700, "dòng không phải JSON-RPC hợp lệ"));
    return;
  }
  // What the bridge can still answer when the hub cannot be reached: its own tools.
  const unreachable = (why: string) => {
    if (!isRequest) return;
    if (message.method === "initialize") {
      write({ jsonrpc: "2.0", id, result: { protocolVersion: message.params?.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "context-hub", version: "0.3.0" } } });
    } else if (message.method === "tools/list") {
      write({ jsonrpc: "2.0", id, result: { tools: LOCAL_TOOLS } });
    } else write(failure(id, -32000, why));
  };

  if (isRequest && message.method === "tools/call" && isLocalTool(message.params?.name)) {
    write({ jsonrpc: "2.0", id, result: await callLocalTool(message.params.name, message.params.arguments, { cwd: projectDir, projectDir, session, callHub }) });
    return;
  }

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
  if (message.method === "tools/list") {
    const result = (answer as { result?: { tools?: unknown } }).result;
    if (result && Array.isArray(result.tools)) result.tools = [...result.tools, ...LOCAL_TOOLS];
  }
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
