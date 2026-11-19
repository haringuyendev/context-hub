import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Subprocess } from "bun";
import { createUser } from "../src/auth";
import { openDb } from "../src/db";
import { createApp } from "../src/server";

const DESKTOP = join(import.meta.dir, "..", "desktop");
const PROXY = join(DESKTOP, "node_modules", "mcp-remote", "dist", "proxy.js");
const present = existsSync(PROXY);
if (!present) console.log(`SKIP desktop-bridge: ${PROXY} not found; run "sh desktop/build.sh" first`);

/** The command the manifest declares, with the Claude Desktop placeholders substituted. */
function manifestCommand(vars: { server_url: string; token: string }): { cmd: string[]; env: Record<string, string> } {
  const { command, args, env } = JSON.parse(readFileSync(join(DESKTOP, "manifest.json"), "utf8")).server.mcp_config as {
    command: string;
    args: string[];
    env?: Record<string, string>;
  };
  const sub = (s: string) =>
    s
      .replaceAll("${__dirname}", DESKTOP)
      .replaceAll("${user_config.server_url}", vars.server_url)
      .replaceAll("${user_config.token}", vars.token);
  return {
    cmd: [command, ...args.map(sub)],
    env: Object.fromEntries(Object.entries(env ?? {}).map(([k, v]) => [k, sub(v)])),
  };
}

/** Minimal newline-delimited JSON-RPC client over a child's stdio. */
class StdioClient {
  private buf = "";
  private waiters = new Map<number, (msg: any) => void>();
  private timers = new Set<ReturnType<typeof setTimeout>>();
  private nextId = 1;
  constructor(readonly proc: Subprocess<"pipe", "pipe", "pipe">) {
    void this.pump();
  }
  private async pump() {
    const dec = new TextDecoder();
    for await (const chunk of this.proc.stdout) {
      this.buf += dec.decode(chunk);
      let nl: number;
      while ((nl = this.buf.indexOf("\n")) >= 0) {
        const line = this.buf.slice(0, nl).trim();
        this.buf = this.buf.slice(nl + 1);
        if (!line.startsWith("{")) continue;
        try {
          const msg = JSON.parse(line);
          if (typeof msg.id === "number") this.waiters.get(msg.id)?.(msg);
        } catch {}
      }
    }
  }
  private write(msg: object) {
    this.proc.stdin.write(JSON.stringify(msg) + "\n");
    this.proc.stdin.flush();
  }
  cancelPending() {
    for (const t of this.timers) clearTimeout(t);
    this.timers.clear();
  }
  notify(method: string, params?: object) {
    this.write({ jsonrpc: "2.0", method, params });
  }
  request(method: string, params?: object, ms = 25000): Promise<any> {
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const t = setTimeout(() => reject(new Error(`timeout waiting for ${method}`)), ms);
      this.timers.add(t);
      this.waiters.set(id, (m) => {
        clearTimeout(t);
        this.timers.delete(t);
        resolve(m);
      });
      this.write({ jsonrpc: "2.0", id, method, params });
    });
  }
}

const INIT = {
  protocolVersion: "2025-03-26",
  capabilities: {},
  clientInfo: { name: "desktop-bridge-test", version: "0.0.0" },
};

function spawn({ cmd, env }: { cmd: string[]; env: Record<string, string> }) {
  return Bun.spawn(cmd, { stdin: "pipe", stdout: "pipe", stderr: "pipe", env: { ...process.env, ...env, HOME: homeDir } });
}

let server: ReturnType<typeof Bun.serve>;
let dataDir: string;
let homeDir: string;
let token: string;
const children: Subprocess[] = [];

describe.skipIf(!present)("desktop bridge (mcp-remote via manifest command)", () => {
  beforeAll(() => {
    dataDir = mkdtempSync(join(tmpdir(), "ctxhub-bridge-data-"));
    homeDir = mkdtempSync(join(tmpdir(), "ctxhub-bridge-home-")); // mcp-remote writes auth state under ~/.mcp-auth
    const db = openDb(":memory:");
    token = createUser(db, "linh", "ba").token;
    server = Bun.serve({ port: 0, fetch: createApp({ db, dataDir }).fetch });
  });

  afterAll(() => {
    for (const c of children) c.kill();
    server?.stop(true);
    rmSync(dataDir, { recursive: true, force: true });
    rmSync(homeDir, { recursive: true, force: true });
  });

  test("initialize, tools/list and hub_projects work through the bridge", async () => {
    const spec = manifestCommand({ server_url: `http://localhost:${server.port}`, token });
    expect(spec.cmd.join(" ")).not.toContain(token); // the token travels in env, not in argv (visible to ps)
    expect(spec.env.AUTH_HEADER).toBe(`Bearer ${token}`);
    const proc = spawn(spec);
    children.push(proc);
    const client = new StdioClient(proc);

    const init = await client.request("initialize", INIT);
    expect(init.result.instructions).toContain("Người đang hỏi có vai: ba.");
    client.notify("notifications/initialized");

    const list = await client.request("tools/list", {});
    expect(list.result.tools).toHaveLength(14);

    const call = await client.request("tools/call", { name: "hub_projects", arguments: {} });
    const content = call.result.content;
    expect(content[0].type).toBe("text");
    expect(() => JSON.parse(content[0].text)).not.toThrow();
  }, 30000);

  test("wrong token does not give a working session", async () => {
    const proc = spawn(manifestCommand({ server_url: `http://localhost:${server.port}`, token: "ch_" + "x".repeat(32) }));
    children.push(proc);
    const client = new StdioClient(proc);
    const outcome = await Promise.race([
      client.request("initialize", INIT, 20000).then((m) => (m.error ? "error" : "session")),
      proc.exited.then((code) => (code === 0 ? "clean-exit" : "nonzero-exit")),
    ]).catch(() => "timeout");
    client.cancelPending();
    expect(["error", "nonzero-exit"]).toContain(outcome);
  }, 30000);

  test("unreachable server makes the bridge exit non-zero", async () => {
    const dead = Bun.serve({ port: 0, fetch: () => new Response("") });
    const port = dead.port;
    dead.stop(true);
    const proc = spawn(manifestCommand({ server_url: `http://localhost:${port}`, token }));
    children.push(proc);
    let timer: ReturnType<typeof setTimeout> | undefined;
    const hung = new Promise<"hung">((r) => (timer = setTimeout(() => r("hung"), 25000)));
    const code = await Promise.race([proc.exited, hung]).finally(() => clearTimeout(timer));
    expect(code).not.toBe("hung");
    expect(code).not.toBe(0);
  }, 30000);
});
