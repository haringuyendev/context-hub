import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { startHarness, type Harness } from "./plugin-hook-harness";

const BRIDGE = join(resolve(import.meta.dir, ".."), "plugin", "bin", "mcp-bridge.ts");

let h: Harness;
beforeEach(async () => { h = await startHarness(); });
afterEach(() => h.stop());

type Rpc = { jsonrpc: "2.0"; id?: number | string | null; result?: any; error?: { code: number; message: string } };

/** A bridge process on the harness config dir; `ask` writes one line and reads the next answer line. */
function startBridge() {
  const env: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: h.configDir };
  delete env.CTXHUB_TOKEN;
  const proc = Bun.spawn(["bun", BRIDGE], { env: env as Record<string, string>, stdin: "pipe", stdout: "pipe", stderr: "pipe" });
  const reader = proc.stdout.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  const nextLine = async (): Promise<string> => {
    for (;;) {
      const i = buffer.indexOf("\n");
      if (i >= 0) {
        const line = buffer.slice(0, i);
        buffer = buffer.slice(i + 1);
        return line;
      }
      const { value, done } = await reader.read();
      if (done) throw new Error("bridge closed its stdout");
      buffer += decoder.decode(value);
    }
  };
  const send = (line: string) => { proc.stdin.write(line + "\n"); proc.stdin.flush(); };
  return {
    proc,
    send,
    ask: async (msg: unknown): Promise<Rpc> => { send(JSON.stringify(msg)); return JSON.parse(await Promise.race([nextLine(), Bun.sleep(15_000).then(() => { throw new Error("no answer from the bridge"); })])); },
    nextLine,
    stderr: () => new Response(proc.stderr).text(),
    stop: () => { try { proc.stdin.end(); } catch { /* closed */ } proc.kill(); },
  };
}

const initialize = { jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-03-26", capabilities: {}, clientInfo: { name: "test", version: "0" } } };

describe("mcp bridge", () => {
  test("bridge lists 23 tools over stdio", async () => {
    const b = startBridge();
    try {
      const init = await b.ask(initialize);
      expect(init.id).toBe(1);
      expect(init.result.serverInfo).toBeDefined();
      b.send(JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" })); // a notification: no answer line
      const list = await b.ask({ jsonrpc: "2.0", id: 2, method: "tools/list" });
      expect(list.id).toBe(2);
      expect(list.result.tools.length).toBe(23);
    } finally {
      b.stop();
    }
  });

  test("bridge answers a malformed line with a parse error and keeps going", async () => {
    const b = startBridge();
    try {
      b.send("{not json");
      const bad = JSON.parse(await b.nextLine()) as Rpc;
      expect(bad.error?.code).toBe(-32700);
      expect(bad.id).toBeNull();
      expect((await b.ask({ jsonrpc: "2.0", id: 7, method: "tools/list" })).result.tools.length).toBe(23);
    } finally {
      b.stop();
    }
  });

  test("bridge returns a JSON-RPC error when the hub is unreachable, and does not exit", async () => {
    const dead = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: () => new Response("") });
    const deadPort = dead.port;
    dead.stop(true);
    // remote mode: the bridge must not try to start anything, only report
    writeFileSync(join(h.configDir, "config.json"), JSON.stringify({ server_url: `http://127.0.0.1:${deadPort}`, mode: "remote", install_dir: "/nonexistent" }));
    const b = startBridge();
    try {
      const first = await b.ask({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "hub", arguments: {} } });
      expect(first.id).toBe(1);
      expect(first.error?.code).toBeLessThan(0);
      expect(first.error?.message).toContain("hub");
      expect(JSON.stringify(first)).not.toContain(h.token);
      const second = await b.ask({ jsonrpc: "2.0", id: 2, method: "tools/call", params: { name: "hub", arguments: {} } });
      expect(second.id).toBe(2);
      expect(second.error).toBeDefined();
      expect(b.proc.exitCode).toBeNull(); // still running
    } finally {
      b.stop();
    }
  });
});
