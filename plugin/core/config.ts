import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

export type HubConfig = { server_url: string; mode: "local" | "remote"; data_dir?: string; install_dir: string; fetch_allow?: string[] };

export function configDir(): string {
  return process.env.CTXHUB_CONFIG_DIR || join(homedir(), ".config", "ctxhub");
}

/** Bare host names only: lower-case, trailing dot removed; entries with a scheme, port, path or non-string are dropped. An allowed host is allowed on every port. */
export function normalizeFetchAllow(list: unknown[]): string[] {
  const out: string[] = [];
  for (const h of list) {
    if (typeof h !== "string") continue;
    const host = h.trim().toLowerCase().replace(/\.+$/, "");
    if (/^[a-z0-9]([a-z0-9._-]*[a-z0-9])?$/.test(host)) out.push(host);
  }
  return out;
}

export function readConfig(): HubConfig | null {
  try {
    const raw = JSON.parse(readFileSync(join(configDir(), "config.json"), "utf8"));
    if (raw === null || typeof raw !== "object") return null;
    if (typeof raw.server_url !== "string" || raw.server_url === "") return null;
    const cfg: HubConfig = {
      server_url: raw.server_url,
      mode: raw.mode === "remote" ? "remote" : "local",
      install_dir: typeof raw.install_dir === "string" ? raw.install_dir : "",
    };
    if (typeof raw.data_dir === "string") cfg.data_dir = raw.data_dir;
    if (Array.isArray(raw.fetch_allow)) cfg.fetch_allow = normalizeFetchAllow(raw.fetch_allow);
    return cfg;
  } catch {
    return null;
  }
}

export function readToken(): string | null {
  const fromEnv = process.env.CTXHUB_TOKEN?.trim();
  if (fromEnv) return fromEnv;
  try {
    return readFileSync(join(configDir(), "token"), "utf8").trim() || null;
  } catch {
    return null;
  }
}

/** Loads `<install_dir>/engine/<name>.ts`; null when there is no config or the module fails to load. */
export async function engineModule<T>(name: string): Promise<T | null> {
  const cfg = readConfig();
  if (!cfg?.install_dir) return null;
  try {
    return (await import(join(cfg.install_dir, "engine", `${name}.ts`))) as T;
  } catch {
    return null;
  }
}
