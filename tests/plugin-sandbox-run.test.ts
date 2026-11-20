import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openStore, type OutputStore } from "../plugin/core/output-store";
import { runInSandbox } from "../plugin/core/sandbox-run";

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

test("small output comes back whole and is not stored", async () => {
  const r = await runInSandbox({ store, session: "s", cwd, command: "echo hi" });
  expect(r).toMatchObject({ exit_code: 0, stored: false, excerpt: "hi\n" });
});
test("large output is stored and the reply stays under 4096 bytes", async () => {
  const r = await runInSandbox({ store, session: "s", cwd, command: "seq 1 50000" });
  expect(r.stored).toBe(true);
  expect(Buffer.byteLength(JSON.stringify(r))).toBeLessThanOrEqual(4096);
  expect(r.more).toContain(r.id!);
});
test("intent picks matching lines from the middle of the output", async () => {
  const cmd = "seq 1 25000; echo 'order-cancel x'; seq 1 25000";
  const r = await runInSandbox({ store, session: "s", cwd, command: cmd, intent: "order-cancel" });
  expect(r.excerpt).toContain("order-cancel x");
  const none = await runInSandbox({ store, session: "s", cwd, command: cmd });
  expect(none.excerpt).not.toContain("order-cancel x");
});
test("intent without a match falls back to head, errors, tail", async () => {
  const r = await runInSandbox({ store, session: "s", cwd, command: "seq 1 25000; echo 'Error: boom'; seq 25001 50000", intent: "zzzqqq" });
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
  const r = await runInSandbox({ store, session: "s", cwd, command: "seq 1 50000" });
  expect(r.stored).toBe(false);
  expect(r.more).toBeUndefined();
  expect(r.id).toBeUndefined();
  expect(Buffer.byteLength(JSON.stringify(r))).toBeLessThanOrEqual(4096);
  expect(r.excerpt.length).toBeGreaterThan(0);
  expect(store.find("49999").hits.length).toBe(0);
});
test("background child holding the pipes does not cause a timeout", async () => {
  const t = Date.now();
  const r = await runInSandbox({ store, session: "s", cwd, command: "sleep 30 & echo done" });
  expect(r.exit_code).toBe(0);
  expect(r.excerpt).toContain("done");
  expect(Date.now() - t).toBeLessThan(2000);
});
test("output over the cap is cut and the process group killed", async () => {
  const t = Date.now();
  const r = await runInSandbox({ store, session: "s", cwd, command: "yes abcdefghij", maxOutputBytes: 100_000 });
  expect(Date.now() - t).toBeLessThan(5000);
  expect(r.stored).toBe(true);
  expect(r.bytes).toBeLessThan(400_000);
  expect(r.excerpt).toContain("…[dừng: output vượt 50 MB]");
});
test("error lines are kept without an intent", async () => {
  const r = await runInSandbox({ store, session: "s", cwd, command: "seq 1 30000; echo 'Error: boom'; seq 1 30000" });
  expect(r.excerpt).toContain("Error: boom");
});
test("exit code is reported", async () => expect((await runInSandbox({ store, session: "s", cwd, command: "exit 3" })).exit_code).toBe(3));
test("secret files are refused", async () => {
  await expect(runInSandbox({ store, session: "s", cwd, path: ".env" })).rejects.toThrow("từ chối: file chứa secret");
  await expect(runInSandbox({ store, session: "s", cwd, command: "cat id_rsa" })).rejects.toThrow("từ chối");
});
test("binary path is refused", async () => {
  writeFileSync(join(cwd, "a.bin"), Buffer.from([0, 1, 2]));
  await expect(runInSandbox({ store, session: "s", cwd, path: "a.bin" })).rejects.toThrow("file nhị phân");
});
test("both or neither of command/path is an error", async () => {
  await expect(runInSandbox({ store, session: "s", cwd })).rejects.toThrow("cần đúng một");
  await expect(runInSandbox({ store, session: "s", cwd, command: "echo", path: "x" })).rejects.toThrow("cần đúng một");
});
test("text path is read and large files are stored", async () => {
  writeFileSync(join(cwd, "big.txt"), "line\n".repeat(5000));
  const r = await runInSandbox({ store, session: "s", cwd, path: "big.txt" });
  expect(r.stored).toBe(true);
  expect(Buffer.byteLength(JSON.stringify(r))).toBeLessThanOrEqual(4096);
});
test("timeout kills the command and reports 124", async () => {
  const r = await runInSandbox({ store, session: "s", cwd, command: "sleep 30", timeoutMs: 300 });
  expect(r.exit_code).toBe(124);
});
test("a throwing find falls back to head, errors, tail without losing output", async () => {
  const broken = { ...store, find: () => { throw new Error("db busy"); } } as OutputStore;
  const r = await runInSandbox({ store: broken, session: "s", cwd, command: "seq 1 25000; echo 'order-cancel x'; seq 1 25000", intent: "order-cancel" });
  expect(r.stored).toBe(true);
  expect(r.excerpt.startsWith("1\n2\n")).toBe(true);
  expect(r.excerpt).toContain("25000");
});
test("the full command is passed to the store as the label (masking happens there)", async () => {
  let seen = "";
  const spy = { ...store, put: async (o: { label: string }) => { seen = o.label; return null; } } as unknown as OutputStore;
  const cmd = "echo " + "a".repeat(300) + "; seq 1 5000";
  await runInSandbox({ store: spy, session: "s", cwd, command: cmd });
  expect(seen).toBe(cmd);
});

test("reading a file stops at the byte cap and appends the stop marker", async () => {
  writeFileSync(join(cwd, "big.log"), "x".repeat(50) + "\n" + "tail-line-after-cap\n");
  const r = await runInSandbox({ store, session: "s", cwd, path: "big.log", maxOutputBytes: 30 });
  expect(r.bytes).toBeLessThan(80);
  expect(r.excerpt).toContain("…[dừng: output vượt 50 MB]");
  expect(r.excerpt).not.toContain("tail-line-after-cap");
});
