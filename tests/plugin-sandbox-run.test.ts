import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openStore, type OutputStore } from "../plugin/core/output-store";
import { execTool } from "../plugin/core/tools/exec";
import type { ToolCtx } from "../plugin/core/local-tools";

const ROOT = join(import.meta.dir, "..");
let base: string, cwd: string, prevCfg: string | undefined, store: OutputStore;

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "ctxhub-run-"));
  cwd = join(base, "work");
  mkdirSync(cwd, { recursive: true });
  const cfg = join(base, "cfg");
  mkdirSync(cfg, { recursive: true });
  writeFileSync(join(cfg, "config.json"), JSON.stringify({ server_url: "http://127.0.0.1:1", mode: "local", install_dir: ROOT }));
  prevCfg = process.env.CTXHUB_CONFIG_DIR;
  process.env.CTXHUB_CONFIG_DIR = cfg;
  store = openStore(join(base, "sandbox"));
});
afterEach(() => {
  store.close();
  if (prevCfg === undefined) delete process.env.CTXHUB_CONFIG_DIR;
  else process.env.CTXHUB_CONFIG_DIR = prevCfg;
  rmSync(base, { recursive: true, force: true });
});

type Reply = { id?: string; exit_code: number; bytes: number; stored: boolean; excerpt: string; more?: string };
/** Runs hub_exec's core against a store; an isError result throws its message. */
async function run(st: OutputStore, args: { language: "shell"; code: string; intent?: string; timeout_ms?: number }): Promise<Reply> {
  const ctx: ToolCtx = { cwd, projectDir: cwd, session: "s", store: () => st };
  const r = await execTool(args, ctx);
  if (r.isError) throw new Error(r.content[0].text);
  return JSON.parse(r.content[0].text);
}

test("small output comes back whole and is not stored", async () => {
  const r = await run(store, { language: "shell", code: "echo hi" });
  expect(r).toMatchObject({ exit_code: 0, stored: false, excerpt: "hi\n" });
});
test("large output is stored and the reply stays under 4096 bytes", async () => {
  const r = await run(store, { language: "shell", code: "seq 1 50000" });
  expect(r.stored).toBe(true);
  expect(Buffer.byteLength(JSON.stringify(r))).toBeLessThanOrEqual(4096);
  expect(r.more).toContain(r.id!);
});
test("intent picks matching lines from the middle of the output", async () => {
  const cmd = "seq 1 25000; echo 'order-cancel x'; seq 1 25000";
  const r = await run(store, { language: "shell", code: cmd, intent: "order-cancel" });
  expect(r.excerpt).toContain("order-cancel x");
  const none = await run(store, { language: "shell", code: cmd });
  expect(none.excerpt).not.toContain("order-cancel x");
});
test("intent without a match falls back to head, errors, tail", async () => {
  const r = await run(store, { language: "shell", code: "seq 1 25000; echo 'Error: boom'; seq 25001 50000", intent: "zzzqqq" });
  const ex = r.excerpt;
  expect(ex.startsWith("1\n2\n")).toBe(true);
  expect(ex.indexOf("Error: boom")).toBeGreaterThan(ex.indexOf("\n20\n"));
  expect(ex.indexOf("50000")).toBeGreaterThan(ex.indexOf("Error: boom"));
});
test("null store: large output is not stored and reply stays small", async () => {
  const bare = join(base, "bare");
  mkdirSync(bare, { recursive: true });
  writeFileSync(join(bare, "config.json"), JSON.stringify({ server_url: "http://127.0.0.1:1", mode: "local" }));
  process.env.CTXHUB_CONFIG_DIR = bare;
  const r = await run(store, { language: "shell", code: "seq 1 50000" });
  expect(r.stored).toBe(false);
  expect(r.more).toBeUndefined();
  expect(r.id).toBeUndefined();
  expect(Buffer.byteLength(JSON.stringify(r))).toBeLessThanOrEqual(4096);
  expect(r.excerpt.length).toBeGreaterThan(0);
  expect(store.find("49999").hits.length).toBe(0);
});
test("background child holding the pipes does not cause a timeout", async () => {
  const t = Date.now();
  const r = await run(store, { language: "shell", code: "sleep 30 & echo done" });
  expect(r.exit_code).toBe(0);
  expect(r.excerpt).toContain("done");
  expect(Date.now() - t).toBeLessThan(2000);
});
test("error lines are kept without an intent", async () => {
  const r = await run(store, { language: "shell", code: "seq 1 30000; echo 'Error: boom'; seq 1 30000" });
  expect(r.excerpt).toContain("Error: boom");
});
test("exit code is reported", async () => expect((await run(store, { language: "shell", code: "exit 3" })).exit_code).toBe(3));
test("secret files are refused", async () => {
  await expect(run(store, { language: "shell", code: "cat .env" })).rejects.toThrow("từ chối: file chứa secret");
  await expect(run(store, { language: "shell", code: "cat id_rsa" })).rejects.toThrow("từ chối");
});
test("timeout kills the command and reports 124", async () => {
  const r = await run(store, { language: "shell", code: "sleep 30", timeout_ms: 300 });
  expect(r.exit_code).toBe(124);
});
test("a throwing find falls back to head, errors, tail without losing output", async () => {
  const broken = { ...store, find: () => { throw new Error("db busy"); } } as OutputStore;
  const r = await run(broken, { language: "shell", code: "seq 1 25000; echo 'order-cancel x'; seq 1 25000", intent: "order-cancel" });
  expect(r.stored).toBe(true);
  expect(r.excerpt.startsWith("1\n2\n")).toBe(true);
  expect(r.excerpt).toContain("25000");
});
test("a short label (language, fingerprint, first line, masked and cut by the store) is passed to the store, never the whole command", async () => {
  let seen = "";
  const spy = { ...store, put: async (o: { label: string }) => { seen = o.label; return null; } } as unknown as OutputStore;
  const cmd = "echo " + "a".repeat(300) + "; seq 1 5000";
  await run(spy, { language: "shell", code: cmd });
  expect(seen).toMatch(/^hub_exec shell \[[0-9a-f]{8}\] echo a+/);
  expect(seen).not.toBe(cmd); // the store masks, then cuts it to 150 chars (see plugin-final-fixes.test.ts)
});

