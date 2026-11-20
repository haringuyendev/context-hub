import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { LOCAL_TOOLS } from "../plugin/core/local-tools";
import { checkShell } from "../plugin/core/tools/exec";
import { decidePre, EXEC_TOOL } from "../plugin/core/sandbox-policy";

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

describe("hub_exec", () => {
  test("tools/list has hub_exec, not hub_run, and hub_exec has no readOnlyHint", async () => {
    const names = (await listTools(startBridge())).map((t) => t.name);
    expect(names).toContain("hub_exec");
    expect(names).not.toContain("hub_run");
    expect((LOCAL_TOOLS.find((t) => t.name === "hub_exec")!.annotations as any)?.readOnlyHint).toBeUndefined();
  });

  test("small output comes back whole", async () => {
    const r = JSON.parse(text(await call(startBridge(), "hub_exec", { language: "shell", code: "echo hi" })));
    expect(r).toMatchObject({ exit_code: 0, stored: false, excerpt: "hi\n" });
  });

  test("large output is stored, reply <= 4096 and names hub_find_output", async () => {
    const b = startBridge();
    const t = text(await call(b, "hub_exec", { language: "javascript", code: "for (let i=0;i<50000;i++) console.log(i)", intent: "49999" }));
    expect(Buffer.byteLength(t)).toBeLessThanOrEqual(4096);
    const r = JSON.parse(t);
    expect(r.excerpt).toContain("49999");
    expect(r.stored).toBe(true);
    expect(t).toContain("hub_find_output");
    const found = text(await call(b, "hub_find_output", { q: "49999", id: r.id }));
    expect(found).toContain("49999");
  });

  test("typescript runs and the exit code is reported", async () => {
    const r = JSON.parse(text(await call(startBridge(), "hub_exec", { language: "typescript", code: "const n: number = 3; console.log(n); process.exit(n);" })));
    expect(r).toMatchObject({ exit_code: 3, excerpt: "3\n" });
  });

  test("formerly blocked forms now run (the prompt is the guard)", async () => {
    const b = startBridge();
    for (const code of ["echo a | sort", "echo hi", "ls", "bun test --help >/dev/null; echo done"]) {
      expect([code, JSON.parse(text(await call(b, "hub_exec", { language: "shell", code }))).exit_code]).toEqual([code, 0]);
    }
  });

  test("deny and ask rules and secret files are refused for shell, with the spec messages", async () => {
    mkdirSync(join(work, ".claude"), { recursive: true });
    writeFileSync(join(work, ".claude", "settings.json"), JSON.stringify({ permissions: { deny: ["Bash(git push:*)"], ask: ["Bash(git commit:*)"] } }));
    const b = startBridge();
    for (const code of ["git push", "echo a && git push origin", "echo x; git push"]) {
      const r = await call(b, "hub_exec", { language: "shell", code });
      expect([code, r.result.isError, text(r)]).toEqual([code, true, "từ chối: lệnh bị cấm bởi luật Bash trong settings"]);
    }
    const ask = await call(b, "hub_exec", { language: "shell", code: "git commit -m x" });
    expect(ask.result.isError).toBe(true);
    expect(text(ask)).toBe("lệnh cần anh xác nhận: chạy bằng Bash để Claude Code hỏi anh");
    const secret = await call(b, "hub_exec", { language: "shell", code: "cat .env" });
    expect(secret.result.isError).toBe(true);
    expect(text(secret)).toBe("từ chối: file chứa secret");
  });

  test("javascript is not checked against Bash rules or secrets", async () => {
    mkdirSync(join(work, ".claude"), { recursive: true });
    writeFileSync(join(work, ".claude", "settings.json"), JSON.stringify({ permissions: { deny: ["Bash(git push:*)"] } }));
    const r = await call(startBridge(), "hub_exec", { language: "javascript", code: "console.log('git push', '.env')" });
    expect(r.result.isError).toBeUndefined();
    expect(JSON.parse(text(r)).excerpt).toContain("git push");
  });

  test("cwd outside the project is refused; a nested cwd is used", async () => {
    const b = startBridge();
    const out = await call(b, "hub_exec", { language: "shell", code: "pwd", cwd: tmpdir() });
    expect(out.result.isError).toBe(true);
    expect(text(out)).toContain("cwd phải nằm trong thư mục dự án");
    mkdirSync(join(work, "sub"));
    const inside = JSON.parse(text(await call(b, "hub_exec", { language: "shell", code: "pwd", cwd: "sub" })));
    expect(inside.excerpt.trim()).toBe(join(work, "sub"));
    const missing = await call(b, "hub_exec", { language: "shell", code: "pwd", cwd: "nope" });
    expect(missing.result.isError).toBe(true);
    expect(text(missing)).toContain("cwd");
  });

  test("bad arguments are errors, not crashes", async () => {
    const b = startBridge();
    for (const args of [{ code: "echo" }, { language: "ruby", code: "x" }, { language: "shell" }, { language: "shell", code: "" }]) {
      expect([args, (await call(b, "hub_exec", args)).result.isError]).toEqual([args, true]);
    }
    expect((await listTools(b)).length).toBeGreaterThan(0);
  });

  test("a non-finite timeout_ms falls back to the default and the command runs", async () => {
    const r = await call(startBridge(), "hub_exec", { language: "shell", code: "echo ok", timeout_ms: "soon" });
    expect(JSON.parse(text(r)).excerpt).toBe("ok\n");
  });

  test("a non-string intent gets a normal reply", async () => {
    const r = await call(startBridge(), "hub_exec", { language: "shell", code: "echo ok", intent: 5 });
    expect(r.result.isError).toBeUndefined();
    expect(JSON.parse(text(r)).excerpt).toBe("ok\n");
    const big = await call(startBridge(), "hub_exec", { language: "shell", code: "seq 1 20000", intent: 5 });
    expect(big.result.isError).toBeUndefined();
    expect(JSON.parse(text(big)).stored).toBe(true);
  });

  test("a timeout reports exit code 124", async () => {
    const r = JSON.parse(text(await call(startBridge(), "hub_exec", { language: "shell", code: "sleep 30", timeout_ms: 300 })));
    expect(r.exit_code).toBe(124);
  });

  test("a store that cannot open gives isError, not a crash", async () => {
    writeFileSync(join(cfg, "sandbox"), "a file where the store directory should be");
    const b = startBridge();
    expect((await call(b, "hub_exec", { language: "shell", code: "echo hi" })).result.isError).toBe(true);
    expect((await listTools(b)).length).toBeGreaterThan(0);
  });
});

describe("checkShell", () => {
  const ctx = (projectDir: string) => ({ cwd: projectDir, projectDir, session: "s", store: () => null });
  test("returns null for an allowed command and the refusal text otherwise", () => {
    mkdirSync(join(work, ".claude"), { recursive: true });
    writeFileSync(join(work, ".claude", "settings.json"), JSON.stringify({ permissions: { deny: ["Bash(rm:*)"] } }));
    expect(checkShell("echo hi", ctx(work))).toBeNull();
    expect(checkShell("rm -rf x", ctx(work))).toContain("từ chối");
    expect(checkShell("cat server.pem", ctx(work))).toContain("secret");
  });
});

describe("hook replacement", () => {
  test("hook deny names hub_exec with the hook cwd", () => {
    const d = decidePre("Bash", { command: "bun test" }, work)!;
    expect(d.reason).toContain(`${EXEC_TOOL}({"language":"shell","code":"bun test","cwd":"${work}"`);
    expect(Buffer.byteLength(d.reason)).toBeLessThanOrEqual(600);
    expect(EXEC_TOOL).toBe("mcp__plugin_medviet-context-hub_context-hub__hub_exec");
  });
});
