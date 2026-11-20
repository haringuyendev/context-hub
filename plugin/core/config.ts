import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

export type HubConfig = { server_url: string; mode: "local" | "remote"; data_dir?: string; install_dir: string; fetch_allow?: string[] };

export function configDir(): string {
  return process.env.CTXHUB_CONFIG_DIR || join(homedir(), ".config", "ctxhub");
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
    if (Array.isArray(raw.fetch_allow)) cfg.fetch_allow = raw.fetch_allow.filter((h: unknown): h is string => typeof h === "string" && h.trim() !== "").map((h: string) => h.trim().toLowerCase());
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
