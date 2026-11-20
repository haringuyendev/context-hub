import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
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

describe("hub_index", () => {
  test("index a project file and find it", async () => {
    const b = startBridge();
    mkdirSync(join(work, "docs"));
    writeFileSync(join(work, "docs", "a.md"), "# A\nthe unique-word-a lives here\n");
    const r = JSON.parse(text(await call(b, "hub_index", { path: "docs/a.md", label: "a" })));
    expect(r.chunks).toBeGreaterThan(0);
    expect(r.bytes).toBeGreaterThan(0);
    expect(typeof r.id).toBe("string");
    expect(r.label).toBe("a");
    expect(text(await call(b, "hub_find_output", { q: "unique-word-a" }))).toContain("unique-word-a");
  });

  test("text is indexed and re-indexing the same label replaces it", async () => {
    const b = startBridge();
    await call(b, "hub_index", { text: "first-version-zzz", label: "note" });
    await call(b, "hub_index", { text: "second-version-qqq", label: "note" });
    expect(text(await call(b, "hub_find_output", { q: "second-version-qqq" }))).toContain("second-version-qqq");
    expect(JSON.parse(text(await call(b, "hub_find_output", { q: "first-version-zzz" }))).output.hits).toEqual([]);
  });

  test("refuses outside paths, secrets, binaries, directories, missing files", async () => {
    const b = startBridge();
    writeFileSync(join(work, ".env"), "TOKEN=abc");
    writeFileSync(join(work, "bin.dat"), Buffer.from([1, 2, 0, 3, 4]));
    mkdirSync(join(work, "d"));
    for (const path of ["/etc/hosts", ".env", "bin.dat", "d", "nope.txt"]) {
      expect((await call(b, "hub_index", { path, label: "x" })).result.isError).toBe(true);
    }
  });

  test("refuses a symlink that leaves the project and a secret behind a symlink", async () => {
    const b = startBridge();
    const outside = mkdtempSync(join(tmpdir(), "ctxhub-out-"));
    try {
      writeFileSync(join(outside, "x.txt"), "outside");
      symlinkSync(join(outside, "x.txt"), join(work, "link.txt"));
      writeFileSync(join(work, "id_rsa"), "key");
      symlinkSync(join(work, "id_rsa"), join(work, "innocent.txt"));
      expect((await call(b, "hub_index", { path: "link.txt", label: "x" })).result.isError).toBe(true);
      expect((await call(b, "hub_index", { path: "innocent.txt", label: "x" })).result.isError).toBe(true);
    } finally { rmSync(outside, { recursive: true, force: true }); }
  });

  test("needs exactly one of path/text and a label", async () => {
    const b = startBridge();
    writeFileSync(join(work, "a.txt"), "x");
    expect((await call(b, "hub_index", { label: "x" })).result.isError).toBe(true);
    expect((await call(b, "hub_index", { path: "a.txt", text: "y", label: "x" })).result.isError).toBe(true);
    expect((await call(b, "hub_index", { text: "y" })).result.isError).toBe(true);
    expect((await call(b, "hub_index", { text: "y", label: "  " })).result.isError).toBe(true);
  });

  test("secrets in the content are masked in the store", async () => {
    const b = startBridge();
    await call(b, "hub_index", { text: "password = hunter2hunter2hunter2\nmarker-line", label: "s" });
    const found = text(await call(b, "hub_find_output", { q: "marker-line" }));
    expect(found).not.toContain("hunter2hunter2"); expect(found).toContain("REDACTED");
  });

  test("a file over 50 MB is refused", async () => {
    const b = startBridge();
    writeFileSync(join(work, "big.txt"), Buffer.alloc(50 * 1024 * 1024 + 1, 97));
    expect((await call(b, "hub_index", { path: "big.txt", label: "big" })).result.isError).toBe(true);
  });

  test("hub_index and hub_fetch are listed, neither has readOnlyHint", async () => {
    const names = (await listTools(startBridge())).map((t) => t.name);
    expect(names).toEqual(expect.arrayContaining(["hub_index", "hub_fetch"]));
    for (const n of ["hub_index", "hub_fetch"]) expect((LOCAL_TOOLS.find((t) => t.name === n)!.annotations as any)?.readOnlyHint).toBeUndefined();
  });
});
