import { readConfig, readToken } from "./config.ts";

/** Calls the hub; null for no config, no token, a non-2xx answer, an error or a timeout. Never throws, never prints. */
export async function hub<T>(method: "GET" | "POST", path: string, body?: unknown, timeoutMs = 2000): Promise<T | null> {
  try {
    const cfg = readConfig();
    const token = readToken();
    if (!cfg || !token) return null;
    const headers: Record<string, string> = { authorization: `Bearer ${token}`, accept: "application/json" };
    if (body !== undefined) headers["content-type"] = "application/json";
    const res = await fetch(cfg.server_url.replace(/\/+$/, "") + path, {
      method, headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(timeoutMs),
    });
    if (!res.ok) return null;
    return (await res.json()) as T;
  } catch {
    return null;
  }
}
