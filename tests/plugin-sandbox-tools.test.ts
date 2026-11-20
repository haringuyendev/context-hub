import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { LOCAL_TOOLS } from "../plugin/core/local-tools";

const ROOT = resolve(import.meta.dir, "..");
const BRIDGE = join(ROOT, "plugin", "bin", "mcp-bridge.ts");

type Seen = { method: string; body: any };
let cfg: string;
let work: string;
let seen: Seen[];
let usage: any[];
let hub: ReturnType<typeof Bun.serve>;
type B = { rpc(method: string, params?: unknown): Promise<any>; stop(): void };
let bridges: B[];

function startBridge(serverUrl: string): B {
  writeFileSync(join(cfg, "config.json"), JSON.stringify({ server_url: serverUrl, mode: "remote", install_dir: ROOT }));
  writeFileSync(join(cfg, "token"), "tok-test");
  const env: Record<string, string> = { ...(process.env as Record<string, string>), CTXHUB_CONFIG_DIR: cfg, HOME: join(cfg, "home") }; // never the real ~/.claude
  mkdirSync(join(cfg, "home", ".claude"), { recursive: true });
  delete env.CTXHUB_TOKEN;
  const proc = Bun.spawn(["bun", BRIDGE], { cwd: work, env, stdin: "pipe", stdout: "pipe", stderr: "pipe" });
  const reader = proc.stdout.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  let n = 0;
  const b: B = {
    rpc: async (method: string, params?: unknown): Promise<any> => {
      proc.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: ++n, method, params }) + "\n");
      proc.stdin.flush();
      const deadline = Date.now() + 20_000;
      for (;;) {
        const i = buffer.indexOf("\n");
        if (i >= 0) {
          const line = buffer.slice(0, i);
          buffer = buffer.slice(i + 1);
          return JSON.parse(line);
        }
        if (Date.now() > deadline) throw new Error("no answer from the bridge");
        const { value, done } = await reader.read();
        if (done) throw new Error("bridge closed");
        buffer += decoder.decode(value);
      }
    },
    stop: () => { try { proc.stdin.end(); } catch { /* closed */ } proc.kill(); },
  };
  bridges.push(b);
  return b;
}

const listTools = async (b: B) => (await b.rpc("tools/list")).result.tools as { name: string }[];
const call = (b: B, name: string, args: unknown) => b.rpc("tools/call", { name, arguments: args });
const hubSaw = (method: string) => seen.filter((s) => s.method === method).length;

beforeEach(() => {
  cfg = mkdtempSync(join(tmpdir(), "ctxhub-cfg-"));
  work = mkdtempSync(join(tmpdir(), "ctxhub-work-"));
  seen = [];
  usage = [];
  bridges = [];
  hub = Bun.serve({
    port: 0,
    hostname: "127.0.0.1",
    async fetch(req) {
      const url = new URL(req.url);
      const body = await req.json().catch(() => ({}));
      if (url.pathname === "/api/usage") {
        usage.push(body);
        return Response.json({ ok: true });
      }
      seen.push({ method: body.method, body });
      if (body.method === "tools/list") return Response.json({ jsonrpc: "2.0", id: body.id, result: { tools: [{ name: "hub", inputSchema: {} }] } });
      return Response.json({ jsonrpc: "2.0", id: body.id, result: { content: [{ type: "text", text: "from hub" }] } });
    },
  });
});
afterEach(() => {
  for (const b of bridges) b.stop();
  hub.stop(true);
  rmSync(cfg, { recursive: true, force: true });
  rmSync(work, { recursive: true, force: true });
});

const withHub = () => startBridge(`http://127.0.0.1:${hub.port}`);

describe("bridge local tools", () => {
  test("tools/list merges local tools with the hub's", async () => {
    expect((await listTools(withHub())).map((t) => t.name)).toEqual(expect.arrayContaining(["hub", "hub_run", "hub_find_output"]));
  });

  test("hub_run has no readOnlyHint and hub_find_output has one", () => {
    expect((LOCAL_TOOLS.find((t) => t.name === "hub_run")!.annotations as any)?.readOnlyHint).toBeUndefined();
    expect(LOCAL_TOOLS.find((t) => t.name === "hub_find_output")!.annotations).toEqual({ readOnlyHint: true });
  });

  test("with the hub down, initialize and tools/list still answer with local tools", async () => {
    const b = startBridge("http://127.0.0.1:1");
    const init = await b.rpc("initialize", { protocolVersion: "2025-03-26", capabilities: {} });
    expect(init.result.serverInfo.name).toBe("context-hub");
    expect(init.result.protocolVersion).toBe("2025-03-26");
    expect((await listTools(b)).map((t) => t.name)).toEqual(["hub_run", "hub_find_output"]);
  });

  test("hub_run call is served locally and never reaches the hub", async () => {
    const r = await call(withHub(), "hub_run", { command: "echo hi" });
    expect(r.result.content[0].text).toContain("hi");
    expect(hubSaw("tools/call")).toBe(0);
  });

  test("hub_find_output finds what hub_run stored", async () => {
    const b = withHub();
    await call(b, "hub_run", { command: "seq 1 40000; echo needle-77" });
    const r = await call(b, "hub_find_output", { q: "needle-77" });
    expect(r.result.content[0].text).toContain("needle-77");
    expect(Buffer.byteLength(r.result.content[0].text)).toBeLessThanOrEqual(4096);
  });

  test("usage sizes are posted, never text", async () => {
    await call(withHub(), "hub_run", { command: "seq 1 40000" });
    for (let i = 0; i < 50 && usage.length === 0; i++) await Bun.sleep(50);
    expect(usage[0]).toEqual({ tool: "hub_run", served: expect.any(Number), source: expect.any(Number) });
    expect(Object.keys(usage[0]).sort()).toEqual(["served", "source", "tool"]);
    expect(usage[0].source).toBeGreaterThan(4096);
  });

  test("a refused secret path comes back as isError, not a crash", async () => {
    const b = withHub();
    const r = await call(b, "hub_run", { path: ".env" });
    expect(r.result.isError).toBe(true);
    expect(r.result.content[0].text).toContain("secret");
    expect((await call(b, "hub_run", { command: "echo ok" })).result.isError).toBeUndefined();
  });

  test("a store that cannot open gives isError, not a crash", async () => {
    writeFileSync(join(cfg, "sandbox"), "a file where the store directory should be");
    const b = withHub();
    const r = await call(b, "hub_run", { command: "echo hi" });
    expect(r.result.isError).toBe(true);
    expect((await listTools(b)).length).toBeGreaterThan(0); // still alive
  });
});

describe("hub_run cwd and Bash rules", () => {
  test("cwd runs the command there and resolves a relative path against it", async () => {
    const sub = join(work, "sub");
    mkdirSync(sub);
    writeFileSync(join(sub, "note.txt"), "marker-in-sub\n");
    const b = withHub();
    const pwd = await call(b, "hub_run", { command: "pwd", cwd: sub });
    expect(pwd.result.content[0].text).toContain(realpathSync(sub));
    const file = await call(b, "hub_run", { path: "note.txt", cwd: sub });
    expect(file.result.content[0].text).toContain("marker-in-sub");
  });

  test("a missing or non-directory cwd is an error", async () => {
    writeFileSync(join(work, "f.txt"), "x");
    const b = withHub();
    for (const cwd of [join(work, "nope"), join(work, "f.txt")]) {
      const r = await call(b, "hub_run", { command: "pwd", cwd });
      expect(r.result.isError).toBe(true);
      expect(r.result.content[0].text).toContain("cwd");
    }
  });

  test("hub_run refuses a command under a deny or ask Bash rule and runs an unmatched one", async () => {
    mkdirSync(join(cfg, "home", ".claude"), { recursive: true });
    writeFileSync(join(cfg, "home", ".claude", "settings.json"), JSON.stringify({ permissions: { deny: ["Bash(rm:*)"], ask: ["Bash(echo ask-me:*)"] } }));
    const b = withHub();
    const d = await call(b, "hub_run", { command: "echo x && rm -rf nothing" });
    expect(d.result.isError).toBe(true);
    expect(d.result.content[0].text).toContain("từ chối");
    const a = await call(b, "hub_run", { command: "echo ask-me now" });
    expect(a.result.isError).toBe(true);
    expect(a.result.content[0].text).toContain("CTXHUB_RAW=1");
    const ok = await call(b, "hub_run", { command: "echo fine-to-run" });
    expect(ok.result.isError).toBeUndefined();
    expect(ok.result.content[0].text).toContain("fine-to-run");
  });
});
