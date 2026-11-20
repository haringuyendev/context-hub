import { readConfig, readToken } from "./config.ts";

/** Sends sizes only, never waits, drops errors. */
export function reportUsage(tool: string, served: number, source: number): void {
  try {
    const cfg = readConfig();
    const token = readToken();
    if (!cfg || !token) return;
    fetch(cfg.server_url.replace(/\/+$/, "") + "/api/usage", {
      method: "POST",
      headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
      body: JSON.stringify({ tool, served, source }),
      signal: AbortSignal.timeout(5000),
    }).then((r) => r.body?.cancel(), () => { /* usage is best effort */ });
  } catch { /* best effort */ }
}
