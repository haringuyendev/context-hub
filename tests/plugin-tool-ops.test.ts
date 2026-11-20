import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { LOCAL_TOOLS } from "../plugin/core/local-tools";
import { doctorTool, DOCTOR_ALLOW } from "../plugin/core/tools/ops";

const ROOT = resolve(import.meta.dir, "..");
const BRIDGE = join(ROOT, "plugin", "bin", "mcp-bridge.ts");

let cfg: string;
let work: string;
let home: string;
let hub: ReturnType<typeof Bun.serve>;
let bridges: { stop(): void }[];
type B = { rpc(method: string, params?: unknown): Promise<any>; stop(): void };

function startBridge(serverUrl: string, opts: { token?: boolean; session?: string; mode?: string } = {}): B {
  writeFileSync(join(cfg, "config.json"), JSON.stringify({ server_url: serverUrl, mode: opts.mode ?? "remote", install_dir: ROOT }));
  if (opts.token !== false) writeFileSync(join(cfg, "token"), "tok-test");
  const env: Record<string, string> = { ...(process.env as Record<string, string>), CTXHUB_CONFIG_DIR: cfg, HOME: home };
  delete env.CTXHUB_TOKEN;
  if (opts.session) env.CLAUDE_SESSION_ID = opts.session;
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
const settings = (dir: string, body: unknown) => { mkdirSync(join(dir, ".claude"), { recursive: true }); writeFileSync(join(dir, ".claude", "settings.json"), JSON.stringify(body)); };

beforeEach(() => {
  cfg = mkdtempSync(join(tmpdir(), "ctxhub-cfg-"));
  work = realpathSync(mkdtempSync(join(tmpdir(), "ctxhub-work-")));
  home = join(cfg, "home");
  mkdirSync(join(home, ".claude"), { recursive: true });
  bridges = [];
  hub = Bun.serve({
    port: 0,
    hostname: "127.0.0.1",
    async fetch(req) {
      const p = new URL(req.url).pathname;
      if (p === "/health") return Response.json({ ok: true });
      if (p === "/api/usage") return Response.json({ ok: true });
      const body = await req.json().catch(() => ({}));
      return Response.json({ jsonrpc: "2.0", id: body.id, result: { content: [{ type: "text", text: "{}" }] } });
    },
  });
});
afterEach(() => {
  for (const b of bridges) b.stop();
  hub.stop(true);
  rmSync(cfg, { recursive: true, force: true });
  rmSync(work, { recursive: true, force: true });
});

const url = () => `http://127.0.0.1:${hub.port}`;

describe("hub_stats", () => {
  test("shows session and 7-day lines and never sums server numbers", async () => {
    const b = startBridge(url(), { session: "s1" });
    await call(b, "hub_index", { text: "alpha beta", label: "one" });
    await call(b, "hub_index", { text: "gamma delta", label: "two" });
    await call(b, "hub_find_output", { q: "alpha" });
    const t = text(await call(b, "hub_stats", {}));
    expect(t).toContain("phiên này");
    expect(t).toContain("7 ngày");
    expect(t).toMatch(/hub_index.*2/);
    expect(t).toMatch(/hub_find_output.*1/);
    expect(t).toContain("kho: 2 mục");
    expect(t).toMatch(/server: không có/);
    expect(t.length).toBeLessThanOrEqual(4096);
  });

  test("an empty store still answers", async () => {
    const t = text(await call(startBridge(url()), "hub_stats", {}));
    expect(t).toContain("phiên này: chưa có lượt gọi");
    expect(t).toContain("kho: 0 mục");
  });
});

describe("hub_doctor", () => {
  test("flags a missing token with a fix command", async () => {
    const t = text(await call(startBridge(url(), { token: false }), "hub_doctor", {}));
    expect(t).toMatch(/LỖI .*token.*bun .*admin/);
  });

  test("flags a missing config", async () => {
    const b = startBridge(url());
    rmSync(join(cfg, "config.json"));
    expect(text(await call(b, "hub_doctor", {}))).toMatch(/LỖI .*cấu hình.*bun .*admin\.ts init/);
  });

  test("an unreachable hub is an error with a fix", async () => {
    const t = text(await call(startBridge("http://127.0.0.1:1", { mode: "local" }), "hub_doctor", {}));
    expect(t).toMatch(/LỖI hub tới được.*bun .*server\.ts/);
    const remote = text(await call(startBridge("http://127.0.0.1:1"), "hub_doctor", {}));
    expect(remote).toContain(`bun -e 'fetch("http://127.0.0.1:1/health").then(r=>console.log(r.status))'`);
    expect(remote).toContain(`sửa server_url trong ${join(cfg, "config.json")}`);
  });

  test("a healthy setup passes the config, hub and store lines", async () => {
    const t = text(await call(startBridge(url()), "hub_doctor", {}));
    expect(t).toContain("ĐẠT cấu hình + token");
    expect(t).toContain("ĐẠT hub tới được");
    expect(t).toContain("ĐẠT kho mở được + FTS5");
  });

  test("notes context-mode", async () => {
    settings(home, { enabledPlugins: { "context-mode@context-mode": true } });
    const t = text(await call(startBridge(url()), "hub_doctor", {}));
    expect(t).toMatch(/CHÚ Ý .*context-mode/);
  });

  test("hook plugin and the five allowed tools", async () => {
    const none = text(await call(startBridge(url()), "hub_doctor", {}));
    expect(none).toMatch(/LỖI hook hub.*enabledPlugins/);
    expect(none).toMatch(/LỖI 5 tool.*permissions\.allow/);
    expect(none).not.toContain("context-mode");
    settings(home, { enabledPlugins: { "medviet-context-hub@context-hub": true }, permissions: { allow: DOCTOR_ALLOW.slice(0, 4) } });
    const part = text(await call(startBridge(url()), "hub_doctor", {}));
    expect(part).toContain("ĐẠT hook hub");
    expect(part).toMatch(/LỖI 5 tool.*hub_index/);
  });

  test("allow list may come from the project settings; direct call takes a home param", async () => {
    settings(home, { enabledPlugins: { "medviet-context-hub@context-hub": true } });
    settings(work, { permissions: { allow: DOCTOR_ALLOW } });
    const t = text(await call(startBridge(url()), "hub_doctor", {}));
    expect(t).toContain("ĐẠT 5 tool");
    const other = mkdtempSync(join(tmpdir(), "ctxhub-home-"));
    try {
      settings(other, { enabledPlugins: { "context-mode@x": true } });
      writeFileSync(join(cfg, "config.json"), JSON.stringify({ server_url: url(), mode: "remote", install_dir: ROOT }));
      const prev = process.env.CTXHUB_CONFIG_DIR;
      process.env.CTXHUB_CONFIG_DIR = cfg;
      try {
        const r = await doctorTool({}, { cwd: work, projectDir: work, session: "d", store: () => null }, other);
        expect(r.content[0]!.text).toContain("CHÚ Ý");
        expect(r.content[0]!.text).toMatch(/LỖI kho/);
        expect(r.content[0]!.text).toContain(`rm -rf ${join(cfg, "sandbox")}`);
      } finally { if (prev === undefined) delete process.env.CTXHUB_CONFIG_DIR; else process.env.CTXHUB_CONFIG_DIR = prev; }
    } finally { rmSync(other, { recursive: true, force: true }); }
  });
});

describe("hub_purge", () => {
  test("needs confirm and exactly one scope", async () => {
    const b = startBridge(url(), { session: "a" });
    await call(b, "hub_index", { text: "one", label: "l1" });
    await call(b, "hub_index", { text: "two", label: "l2" });
    expect((await call(b, "hub_purge", { all: true })).result.isError).toBe(true);
    expect((await call(b, "hub_purge", { confirm: true })).result.isError).toBe(true);
    expect((await call(b, "hub_purge", { confirm: true, all: true, session: "a" })).result.isError).toBe(true);
    expect((await call(b, "hub_stats", {})).result.content[0].text).toContain("kho: 2 mục");
    expect(JSON.parse(text(await call(b, "hub_purge", { confirm: true, session: "a" }))).removed).toBe(2);
    expect(text(await call(b, "hub_stats", {}))).toContain("kho: 0 mục");
  });

  test("session \"current\" means this bridge's session, and hub_stats shows its id", async () => {
    const b = startBridge(url(), { session: "sess-42" });
    await call(b, "hub_index", { text: "one", label: "l1" });
    expect(text(await call(b, "hub_stats", {}))).toContain("sess-42");
    expect(LOCAL_TOOLS.find((t) => t.name === "hub_purge")!.description).toContain("current");
    expect(JSON.parse(text(await call(b, "hub_purge", { confirm: true, session: "current" }))).removed).toBe(1);
    expect(text(await call(b, "hub_stats", {}))).toContain("kho: 0 mục");
  });

  test("purge by label and by all", async () => {
    const b = startBridge(url(), { session: "a" });
    await call(b, "hub_index", { text: "one", label: "l1" });
    await call(b, "hub_index", { text: "two", label: "l2" });
    expect(JSON.parse(text(await call(b, "hub_purge", { confirm: true, label: "l1" }))).removed).toBe(1);
    expect(JSON.parse(text(await call(b, "hub_purge", { confirm: true, all: true }))).removed).toBe(1);
  });

  test("confirm must be the boolean true", async () => {
    const b = startBridge(url());
    expect((await call(b, "hub_purge", { confirm: "true", all: true })).result.isError).toBe(true);
  });
});

test("annotations", () => {
  for (const n of ["hub_stats", "hub_doctor", "hub_resume", "hub_find_output"]) expect(LOCAL_TOOLS.find((t) => t.name === n)!.annotations).toEqual({ readOnlyHint: true });
  expect((LOCAL_TOOLS.find((t) => t.name === "hub_purge")!.annotations as any)?.readOnlyHint).toBeUndefined();
});

test("find and resume record local usage", async () => {
  const b = startBridge(url(), { session: "u1" });
  await call(b, "hub_index", { text: "alpha", label: "x" });
  await call(b, "hub_find_output", { q: "alpha" });
  await call(b, "hub_resume", {});
  const t = text(await call(b, "hub_stats", {}));
  expect(t).toMatch(/hub_find_output.*1/);
  expect(t).toMatch(/hub_resume.*1/);
});

test("hub_purge all does not delete the usage lines hub_stats shows", async () => {
  const b = startBridge(url(), { session: "u2" });
  await call(b, "hub_index", { text: "alpha", label: "x" });
  await call(b, "hub_find_output", { q: "alpha" });
  expect(JSON.parse(text(await call(b, "hub_purge", { confirm: true, all: true }))).removed).toBeGreaterThan(0);
  const t = text(await call(b, "hub_stats", {}));
  expect(t).toMatch(/hub_find_output.*1/);
  expect(t).toMatch(/hub_index.*1/);
});
