import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { LOCAL_TOOLS } from "../plugin/core/local-tools";

const ROOT = resolve(import.meta.dir, "..");
const BRIDGE = join(ROOT, "plugin", "bin", "mcp-bridge.ts");

let cfg: string;
let work: string;
let hub: ReturnType<typeof Bun.serve>;
let bridges: { stop(): void }[];
type B = { rpc(method: string, params?: unknown): Promise<any>; stop(): void };

function startBridge(): B {
  writeFileSync(join(cfg, "config.json"), JSON.stringify({ server_url: `http://127.0.0.1:${hub.port}`, mode: "remote", install_dir: ROOT }));
  writeFileSync(join(cfg, "token"), "tok-test");
  mkdirSync(join(cfg, "home", ".claude"), { recursive: true });
  const env: Record<string, string> = { ...(process.env as Record<string, string>), CTXHUB_CONFIG_DIR: cfg, HOME: join(cfg, "home") };
  delete env.CTXHUB_TOKEN;
  const proc = Bun.spawn(["bun", BRIDGE], { cwd: work, env, stdin: "pipe", stdout: "pipe", stderr: "pipe" });
  const reader = proc.stdout.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  let n = 0;
  const b: B = {
    rpc: async (method, params) => {
      proc.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: ++n, method, params }) + "\n");
      proc.stdin.flush();
      const deadline = Date.now() + 20_000;
      for (;;) {
        const i = buffer.indexOf("\n");
        if (i >= 0) { const line = buffer.slice(0, i); buffer = buffer.slice(i + 1); return JSON.parse(line); }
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

const call = (b: B, name: string, args: unknown) => b.rpc("tools/call", { name, arguments: args });
const text = (r: any): string => r.result.content[0].text;
const listTools = async (b: B) => (await b.rpc("tools/list")).result.tools as { name: string }[];

beforeEach(() => {
  cfg = mkdtempSync(join(tmpdir(), "ctxhub-cfg-"));
  work = realpathSync(mkdtempSync(join(tmpdir(), "ctxhub-work-")));
  bridges = [];
  hub = Bun.serve({
    port: 0,
    hostname: "127.0.0.1",
    async fetch(req) {
      const body = await req.json().catch(() => ({}));
      if (new URL(req.url).pathname === "/api/usage") return Response.json({ ok: true });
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

const batch = (b: B, args: unknown) => call(b, "hub_batch", args);

describe("hub_batch", () => {
  test("is listed, served locally, and has no readOnlyHint", async () => {
    expect((await listTools(startBridge())).map((t) => t.name)).toContain("hub_batch");
    expect((LOCAL_TOOLS.find((t) => t.name === "hub_batch")!.annotations as any)?.readOnlyHint).toBeUndefined();
  });

  test("runs commands in order, stores each, answers queries over them", async () => {
    const b = startBridge();
    const r = JSON.parse(text(await batch(b, { commands: [{ label: "a", command: "seq 1 30000" }, { label: "b", command: "echo needle-9; exit 2" }], queries: ["needle-9"] })));
    expect(r.commands.map((c: any) => [c.label, c.exit_code])).toEqual([["a", 0], ["b", 2]]);
    expect(r.commands[0].bytes).toBeGreaterThan(100000);
    expect(r.commands.every((c: any) => typeof c.id === "string")).toBe(true);
    expect(r.results[0].query).toBe("needle-9");
    expect(r.results[0].hits[0].label).toBe("b");
    expect(r.results[0].hits[0].text).toContain("needle-9");
    // the stored output is reachable by id through hub_find_output
    const found = text(await call(b, "hub_find_output", { q: "needle-9", id: r.commands[1].id }));
    expect(found).toContain("needle-9");
  });

  test("commands run one after another in the same cwd", async () => {
    const r = JSON.parse(text(await batch(startBridge(), { commands: [{ label: "w", command: "echo one > f.txt" }, { label: "r", command: "cat f.txt" }], queries: ["one"] })));
    expect(r.results[0].hits.map((h: any) => h.label)).toContain("r");
    expect(readFileSync(join(work, "f.txt"), "utf8")).toBe("one\n");
  });

  test("reply <= 4096 bytes with 20 large commands and many queries", async () => {
    const commands = Array.from({ length: 20 }, (_, i) => ({ label: `cmd-${i}-${"x".repeat(30)}`, command: `seq 1 20000; echo marker-${i}` }));
    const t = text(await batch(startBridge(), { commands, queries: ["marker", "1999", "no-such-thing"] }));
    expect(Buffer.byteLength(t)).toBeLessThanOrEqual(4096);
    const r = JSON.parse(t);
    expect(r.commands).toHaveLength(20);
    expect(r.results).toHaveLength(3);
    expect(r.results[0].hits.length).toBeGreaterThan(0);
    expect(r.results[2].hits).toEqual([]);
  });

  test("wide CJK labels still give every exit code within 4096 bytes", async () => {
    const commands = Array.from({ length: 20 }, (_, i) => ({ label: String.fromCodePoint(0x4e00 + i).repeat(40), command: `seq 1 20000; exit ${i % 5}` }));
    // five 60-char CJK queries push commands + queries past 4096 even with no hits, so labels must shrink
    const queries = Array.from({ length: 5 }, (_, i) => String.fromCodePoint(0x6a00 + i).repeat(60));
    const t = text(await batch(startBridge(), { commands, queries }));
    expect(Buffer.byteLength(t)).toBeLessThanOrEqual(4096);
    const r = JSON.parse(t);
    expect(r.commands.map((c: any) => c.exit_code)).toEqual(commands.map((_, i) => i % 5));
    expect(r.commands.some((c: any) => Array.from(c.label as string).length < 40)).toBe(true);
  });

  test("a denied command stops the batch before anything runs", async () => {
    mkdirSync(join(work, ".claude"), { recursive: true });
    writeFileSync(join(work, ".claude", "settings.json"), JSON.stringify({ permissions: { deny: ["Bash(git push:*)"] } }));
    const b = startBridge();
    const r = await batch(b, { commands: [{ label: "x", command: "touch made" }, { label: "y", command: "git push" }] });
    expect(r.result.isError).toBe(true);
    expect(text(r)).toContain('"y"');
    expect(existsSync(join(work, "made"))).toBe(false);
  });

  test("a secret file read stops the batch before anything runs", async () => {
    const r = await batch(startBridge(), { commands: [{ label: "x", command: "touch made" }, { label: "env", command: "cat .env" }] });
    expect(r.result.isError).toBe(true);
    expect(text(r)).toContain('"env"');
    expect(existsSync(join(work, "made"))).toBe(false);
  });

  test("more than 20 commands, none, or malformed ones are errors", async () => {
    const b = startBridge();
    expect((await batch(b, { commands: Array.from({ length: 21 }, (_, i) => ({ label: String(i), command: "true" })) })).result.isError).toBe(true);
    expect((await batch(b, { commands: [] })).result.isError).toBe(true);
    expect((await batch(b, {})).result.isError).toBe(true);
    expect((await batch(b, { commands: [{ label: "a" }] })).result.isError).toBe(true);
    expect((await batch(b, { commands: [{ label: "a", command: "true" }], queries: "x" })).result.isError).toBe(true);
  });

  test("cwd must be an existing directory inside the project", async () => {
    const b = startBridge();
    mkdirSync(join(work, "sub"));
    writeFileSync(join(work, "sub", "here.txt"), "inside\n");
    const ok = JSON.parse(text(await batch(b, { commands: [{ label: "c", command: "cat here.txt" }], queries: ["inside"], cwd: "sub" })));
    expect(ok.results[0].hits[0].text).toContain("inside");
    expect((await batch(b, { commands: [{ label: "c", command: "true" }], cwd: tmpdir() })).result.isError).toBe(true);
    expect((await batch(b, { commands: [{ label: "c", command: "true" }], cwd: "missing" })).result.isError).toBe(true);
  });

  test("usage is reported as hub_batch with sizes only", async () => {
    const usage: any[] = [];
    hub.stop(true);
    hub = Bun.serve({ port: 0, hostname: "127.0.0.1", async fetch(req) {
      const body = await req.json().catch(() => ({}));
      if (new URL(req.url).pathname === "/api/usage") { usage.push(body); return Response.json({ ok: true }); }
      return Response.json({ jsonrpc: "2.0", id: body.id, result: { tools: [] } });
    } });
    await batch(startBridge(), { commands: [{ label: "a", command: "echo secret-looking-text" }] });
    await Bun.sleep(300);
    expect(usage[0]).toEqual({ tool: "hub_batch", served: expect.any(Number), source: expect.any(Number) });
  });
});
