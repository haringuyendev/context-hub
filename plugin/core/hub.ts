import { readConfig, readToken } from "./config.ts";

/** Calls the hub; null for no config, no token, a non-2xx answer, an error or a timeout. Never throws, never prints. */
export async function hub<T>(method: "GET" | "POST", path: string, body?: unknown, timeoutMs = 2000): Promise<T | null> {
  return (await hubCall<T>(method, path, body, timeoutMs)).body;
}

/** As `hub`, with the HTTP status the hub answered; `status` is null when no answer came (no config, refused, timeout). */
export async function hubCall<T>(method: "GET" | "POST", path: string, body?: unknown, timeoutMs = 2000): Promise<{ status: number | null; body: T | null }> {
  let status: number | null = null;
  try {
    const cfg = readConfig();
    const token = readToken();
    if (!cfg || !token) return { status, body: null };
    const headers: Record<string, string> = { authorization: `Bearer ${token}`, accept: "application/json" };
    if (body !== undefined) headers["content-type"] = "application/json";
    const res = await fetch(cfg.server_url.replace(/\/+$/, "") + path, {
      method, headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(timeoutMs),
    });
    status = res.status;
    if (!res.ok) return { status, body: null };
    return { status, body: (await res.json()) as T };
  } catch {
    return { status, body: null };
  }
}
