import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { configDir, type HubConfig } from "./config.ts";

const PROBE_MS = 400;
const POLL_MS = 40;
const LOCK_STALE_MS = 10_000;
const LOOPBACK = new Set(["127.0.0.1", "localhost", "[::1]"]);

async function isUp(serverUrl: string): Promise<boolean> {
  try {
    const res = await fetch(serverUrl.replace(/\/+$/, "") + "/health", { signal: AbortSignal.timeout(PROBE_MS) });
    return res.ok && (await res.json())?.ok === true;
  } catch {
    return false;
  }
}

/** Takes the "someone is starting the server" lock; false when another process holds a fresh one. */
function takeStartLock(): boolean {
  const file = join(configDir(), "server-start.lock");
  for (let attempt = 0; attempt < 2; attempt++) {
    try {
      mkdirSync(configDir(), { recursive: true, mode: 0o700 });
      writeFileSync(file, String(Date.now()), { flag: "wx" });
      return true;
    } catch {
      try {
        if (Date.now() - Number(readFileSync(file, "utf8")) < LOCK_STALE_MS) return false;
        rmSync(file, { force: true }); // a start that died: take over
      } catch {
        return false;
      }
    }
  }
  return false;
}

const releaseStartLock = () => rmSync(join(configDir(), "server-start.lock"), { force: true });

/** The port of a local `server_url`; null when the address is not this machine or has no usable port. */
function localPort(serverUrl: string): number | null {
  try {
    const url = new URL(serverUrl);
    const port = Number(url.port || (url.protocol === "https:" ? 443 : 80));
    return LOOPBACK.has(url.hostname) && Number.isInteger(port) && port > 0 ? port : null;
  } catch {
    return null;
  }
}

/**
 * True when the hub answers `/health`. In local mode a hub that is down is started as a detached
 * `bun <install_dir>/src/server.ts` on 127.0.0.1 and waited for up to `waitMs`; in remote mode nothing is ever started.
 */
export async function ensureServer(cfg: HubConfig, waitMs = 1500): Promise<boolean> {
  if (await isUp(cfg.server_url)) return true;
  if (cfg.mode !== "local" || !cfg.install_dir || !cfg.data_dir) return false;
  const port = localPort(cfg.server_url);
  if (port === null) return false;

  if (takeStartLock()) {
    try {
      const env: Record<string, string | undefined> = { ...process.env, CTXHUB_DATA: cfg.data_dir, PORT: String(port), HOST: "127.0.0.1" };
      delete env.CTXHUB_TOKEN;
      Bun.spawn([process.execPath, join(cfg.install_dir, "src", "server.ts")], {
        env: env as Record<string, string>, detached: true, stdin: "ignore", stdout: "ignore", stderr: "ignore",
      }).unref();
    } catch {
      releaseStartLock();
      return false;
    }
  }
  const deadline = Date.now() + waitMs;
  while (Date.now() < deadline) {
    await Bun.sleep(POLL_MS);
    if (await isUp(cfg.server_url)) {
      releaseStartLock();
      return true;
    }
  }
  return false; // a lock left behind goes stale by itself
}
