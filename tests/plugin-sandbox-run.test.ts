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
test("intent picks matching lines", async () => {
  const r = await runInSandbox({ store, session: "s", cwd, command: "seq 1 50000; echo 'FAIL order-cancel'", intent: "order-cancel" });
  expect(r.excerpt).toContain("FAIL order-cancel");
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
  const r = await runInSandbox({ store, session: "s", cwd, command: "sleep 30", timeoutMs: 300 } as never);
  expect(r.exit_code).toBe(124);
});
