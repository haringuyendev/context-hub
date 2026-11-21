import { readConfig, readToken } from "./config.ts";
import { cachedContext, rootOfDir } from "./repo.ts";

/**
 * The `hub` tool called with a bearer token: the parsed JSON-RPC `result`, or null on timeout, network failure or missing
 * config, or `{ error }` when the hub answered with a refusal. It never starts the server; the repo comes from the cache the
 * hooks keep, with no hub request and no process. The token only travels in the header; no result or error carries it.
 */
export async function callHubTool(projectDir: string, args: object, timeoutMs: number): Promise<unknown> {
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
      signal: AbortSignal.timeout(timeoutMs),
    });
    // a refusal is a value, not null, so the caller can say why
    if (!res.ok) return { error: `HTTP ${res.status}` };
    const answer = JSON.parse(await res.text()) as { jsonrpc?: unknown; result?: unknown; error?: { message?: unknown } } | null;
    if (answer?.jsonrpc !== "2.0") return { error: "hub trả lời không phải JSON-RPC" };
    if (answer.error) return { error: typeof answer.error.message === "string" ? answer.error.message : "lỗi JSON-RPC" };
    return answer.result ?? null;
  } catch {
    return null;
  }
}
