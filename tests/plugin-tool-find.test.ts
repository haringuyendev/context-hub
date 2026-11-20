import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { rankHits } from "../plugin/core/tools/find";

const ROOT = resolve(import.meta.dir, "..");
const BRIDGE = join(ROOT, "plugin", "bin", "mcp-bridge.ts");

let cfg: string;
let work: string;
let hub: ReturnType<typeof Bun.serve>;
let hubCalls: any[];
let hubRaw: ((body: any) => Response) | null;
let hubReply: (body: any) => Promise<unknown> | unknown;
let bridges: { stop(): void }[];
type B = { rpc(method: string, params?: unknown): Promise<any>; stop(): void };

function startBridge(serverUrl: string): B {
  writeFileSync(join(cfg, "config.json"), JSON.stringify({ server_url: serverUrl, mode: "remote", install_dir: ROOT }));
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
const hubSaw = () => hubCalls.filter((c) => c.method === "tools/call").length;
const hubText = (payload: unknown) => ({ content: [{ type: "text", text: JSON.stringify(payload) }] });
const withHub = () => startBridge(`http://127.0.0.1:${hub.port}`);
const store = (b: B, label: string, body: string) => call(b, "hub_index", { text: body, label });

beforeEach(() => {
  cfg = mkdtempSync(join(tmpdir(), "ctxhub-cfg-"));
  work = realpathSync(mkdtempSync(join(tmpdir(), "ctxhub-work-")));
  bridges = [];
  hubCalls = [];
  hubRaw = null;
  hubReply = (body) => ({ content: [{ type: "text", text: "from hub" }], _: body.id });
  hub = Bun.serve({
    port: 0,
    hostname: "127.0.0.1",
    async fetch(req) {
      const body = await req.json().catch(() => ({}));
      if (new URL(req.url).pathname === "/api/usage") return Response.json({ ok: true });
      hubCalls.push({ method: body.method, auth: req.headers.get("authorization"), body });
      if (body.method === "tools/list") return Response.json({ jsonrpc: "2.0", id: body.id, result: { tools: [{ name: "hub", inputSchema: {} }] } });
      if (hubRaw) return hubRaw(body);
      return Response.json({ jsonrpc: "2.0", id: body.id, result: await hubReply(body) });
    },
  });
});
afterEach(() => {
  for (const b of bridges) b.stop();
  hub.stop(true);
  rmSync(cfg, { recursive: true, force: true });
  rmSync(work, { recursive: true, force: true });
});

describe("hub_find_output", () => {
  test("one query returns store hits and code items", async () => {
    hubReply = () => hubText({ staleness: "unknown", items: [{ type: "symbol", name: "AddPrescription", file: "src/rx.ts", line: 12 }] });
    const b = withHub();
    await store(b, "log1", "AddPrescription failed at src/rx.ts:12");
    await store(b, "log2", "AddPrescription retry");
    const r = JSON.parse(text(await call(b, "hub_find_output", { q: "AddPrescription" })));
    expect(r.output.hits.length).toBeGreaterThan(0);
    expect(JSON.stringify(r.code.items)).toContain("src/rx.ts");
    const sent = hubCalls.find((c) => c.method === "tools/call");
    expect(sent.auth).toBe("Bearer tok-test");
    expect(sent.body.params.name).toBe("hub");
    expect(sent.body.params.arguments).toMatchObject({ mode: "symbol", q: "AddPrescription" });
  });

  test("free text uses mode find", async () => {
    hubReply = () => hubText({ items: [{ type: "hit", title: "x" }] });
    const b = withHub();
    await store(b, "n", "kê đơn thuốc lỗi");
    await call(b, "hub_find_output", { q: "kê đơn thuốc" });
    expect(hubCalls.find((c) => c.method === "tools/call").body.params.arguments.mode).toBe("find");
  });

  test("a hub reply without items is wrapped, an error becomes a reason", async () => {
    hubReply = () => hubText({ symbol: { name: "Foo", file: "src/foo.ts" }, callers: [] });
    const b = withHub();
    await store(b, "n", "Foo here");
    const r = JSON.parse(text(await call(b, "hub_find_output", { q: "Foo" })));
    expect(JSON.stringify(r.code.items)).toContain("src/foo.ts");
    hubReply = () => ({ isError: true, content: [{ type: "text", text: "missing_field:project" }] });
    const e = JSON.parse(text(await call(b, "hub_find_output", { q: "Foo" })));
    expect(e.code.reason).toBeTruthy();
    expect(e.output.hits.length).toBe(1);
  });

  test("hits mentioning a code file are ranked first", () => {
    const out = rankHits([{ id: "1", label: "a", seq: 0, text: "noise" }, { id: "2", label: "b", seq: 0, text: "at src/rx.ts:42 failed" }], ["src/rx.ts"]);
    expect(out[0]!.id).toBe("2");
  });

  test("path:line beats a bare mention, and the original order breaks ties", () => {
    const hits = [
      { id: "1", label: "a", seq: 0, text: "other" },
      { id: "2", label: "b", seq: 0, text: "uses src/rx.ts somewhere" },
      { id: "3", label: "c", seq: 0, text: "src/rx.ts:7 boom" },
      { id: "4", label: "d", seq: 0, text: "also src/rx.ts here" },
    ];
    expect(rankHits(hits, ["src/rx.ts"]).map((h) => h.id)).toEqual(["3", "2", "4", "1"]);
    expect(rankHits(hits, []).map((h) => h.id)).toEqual(["1", "2", "3", "4"]);
  });

  test("hub down: store part within 1.5 s and a reason", async () => {
    const b = startBridge("http://127.0.0.1:1");
    await store(b, "n", "needle-down");
    const t0 = Date.now();
    const r = JSON.parse(text(await call(b, "hub_find_output", { q: "needle-down" })));
    expect(Date.now() - t0).toBeLessThan(1500);
    expect(r.code.reason).toBeTruthy();
    expect(r.output.hits.length).toBe(1);
  });

  test("slow hub is cut at 1.2 s", async () => {
    hubReply = async () => { await Bun.sleep(5000); return hubText({ items: [] }); };
    const b = withHub();
    await store(b, "n", "needle-slow");
    const t0 = Date.now();
    const r = JSON.parse(text(await call(b, "hub_find_output", { q: "needle-slow" })));
    const took = Date.now() - t0;
    expect(took).toBeLessThan(2500);
    expect(took).toBeGreaterThanOrEqual(1100);
    expect(r.code.reason).toBeTruthy();
    expect(r.output.hits.length).toBe(1);
  }, 15_000);

  test("with id, no server call and no code key", async () => {
    const b = withHub();
    const put = JSON.parse(text(await store(b, "n", "needle-id here")));
    const before = hubSaw();
    const r = JSON.parse(text(await call(b, "hub_find_output", { q: "needle-id", id: put.id })));
    expect(hubSaw()).toBe(before);
    expect("code" in r).toBe(false);
    expect(r.output.hits[0].id).toBe(put.id);
  });

  test("reply <= 4096 bytes and cursor pages through the ranked list", async () => {
    hubReply = () => hubText({ items: Array.from({ length: 30 }, (_, i) => ({ type: "hit", title: "t".repeat(200), i })) });
    const b = withHub();
    for (let i = 0; i < 60; i++) await store(b, `c${i}`, `pagetoken ${"x".repeat(500)} number-${i}`);
    const seenIds = new Set<string>();
    let cursor: string | undefined;
    let pages = 0;
    do {
      const raw = text(await call(b, "hub_find_output", { q: "pagetoken", ...(cursor ? { cursor } : {}) }));
      expect(Buffer.byteLength(raw)).toBeLessThanOrEqual(4096);
      const r = JSON.parse(raw);
      expect(Buffer.byteLength(JSON.stringify(r.output))).toBeLessThanOrEqual(2500);
      expect(Buffer.byteLength(JSON.stringify(r.code))).toBeLessThanOrEqual(1700);
      expect(r.output.hits.length).toBeGreaterThan(0);
      for (const h of r.output.hits) { expect(seenIds.has(h.id)).toBe(false); seenIds.add(h.id); }
      cursor = r.output.next;
      pages++;
    } while (cursor && pages < 100);
    expect(seenIds.size).toBe(60);
    expect(pages).toBeGreaterThan(1);
  }, 60_000);

  test("an ambiguous symbol keeps its candidates next to the reason", async () => {
    hubReply = () => hubText({ staleness: "unknown", reason: "ambiguous", candidates: [{ name: "Save", file: "src/a/save.ts", line: 3 }, { name: "Save", file: "src/b/save.ts", line: 9 }] });
    const b = withHub();
    await store(b, "n", "Save blew up");
    const r = JSON.parse(text(await call(b, "hub_find_output", { q: "Save" })));
    expect(r.code.reason).toBe("ambiguous");
    expect(JSON.stringify(r.code.items)).toContain("src/b/save.ts");
  });

  test("a large resolved symbol keeps symbol, callers and callees, and ranks by its file", async () => {
    const many = (n: string) => Array.from({ length: 30 }, (_, i) => ({ name: `${n}${i}`, file: `src/${n}/f${i}.ts`, line: i + 1, kind: "method" }));
    hubReply = () => hubText({ staleness: "fresh", symbol: { name: "AddPrescription", file: "src/rx/prescribe.ts", line: 40, kind: "method" }, callers: many("up"), callees: many("down"), notes: [] });
    const b = withHub();
    await store(b, "noise", "AddPrescription noise only");
    await store(b, "hit", "AddPrescription threw at src/rx/prescribe.ts:41");
    await store(b, "newer", "AddPrescription newer noise");
    const raw = text(await call(b, "hub_find_output", { q: "AddPrescription" }));
    const r = JSON.parse(raw);
    expect(Buffer.byteLength(raw)).toBeLessThanOrEqual(4096);
    expect(r.code.items[0].type).toBe("symbol");
    expect(JSON.stringify(r.code.items)).toContain("src/rx/prescribe.ts");
    expect(r.code.items.some((i: any) => i.type === "caller")).toBe(true);
    expect(r.code.items.some((i: any) => i.type === "callee")).toBe(true);
    expect(r.output.hits[0].label).toBe("hit");
  });

  test("a JSON-RPC error and an HTTP 401 are refusals, not silence", async () => {
    const b = withHub();
    await store(b, "n", "needle-err");
    hubRaw = (body) => Response.json({ jsonrpc: "2.0", id: body.id, error: { code: -32000, message: "boom-from-hub" } });
    const e = JSON.parse(text(await call(b, "hub_find_output", { q: "needle-err" })));
    expect(e.code.reason).toContain("hub từ chối");
    expect(e.code.reason).toContain("boom-from-hub");
    hubRaw = () => new Response("nope", { status: 401 });
    const u = JSON.parse(text(await call(b, "hub_find_output", { q: "needle-err" })));
    expect(u.code.reason).toContain("hub từ chối");
    expect(u.code.reason).toContain("401");
    expect(u.code.reason).not.toContain("tok-test");
    expect(e.code.reason).not.toContain("tok-test");
  });

  test("a lone lowercase word uses find; a name with a capital, underscore or dot uses symbol", async () => {
    hubReply = () => hubText({ items: [] });
    const b = withHub();
    const modeOf = async (q: string) => {
      hubCalls.length = 0;
      await call(b, "hub_find_output", { q });
      return hubCalls.find((c) => c.method === "tools/call").body.params.arguments.mode;
    };
    expect(await modeOf("timeout")).toBe("find");
    expect(await modeOf("AddPrescription")).toBe("symbol");
    expect(await modeOf("add_rx")).toBe("symbol");
    expect(await modeOf("Rx.Add")).toBe("symbol");
    expect(await modeOf("src/rx.ts:42")).toBe("symbol");
  });

  test("missing q is an error", async () => {
    const r = await call(withHub(), "hub_find_output", {});
    expect(r.result.isError).toBe(true);
  });
});
