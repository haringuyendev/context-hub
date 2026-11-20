import { afterAll, beforeAll, expect, test } from "bun:test";
import { mkdtempSync, readdirSync, realpathSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { runScript } from "../plugin/core/script-run.ts";
import { buildExcerpt } from "../plugin/core/sandbox-run.ts";

let root: string, cwd: string, tmpDir: string;
beforeAll(() => {
  root = mkdtempSync(join(tmpdir(), "ctxhub-script-"));
  cwd = join(root, "work");
  tmpDir = join(root, "tmp");
  Bun.spawnSync(["mkdir", "-p", cwd, tmpDir]);
});
afterAll(() => rmSync(root, { recursive: true, force: true }));

test("shell script output and exit code", async () => {
  const r = await runScript({ language: "shell", code: "echo hi; exit 3", cwd, tmpDir });
  expect(r).toMatchObject({ output: "hi\n", exit_code: 3, timed_out: false });
});
test("javascript and typescript run with bun", async () => {
  expect((await runScript({ language: "javascript", code: "console.log(1+1)", cwd, tmpDir })).output).toBe("2\n");
  expect((await runScript({ language: "typescript", code: "const n: number = 3; console.log(n)", cwd, tmpDir })).output).toBe("3\n");
});
test("runs in cwd", async () => expect((await runScript({ language: "shell", code: "pwd", cwd, tmpDir })).output.trim()).toBe(realpathSync(cwd)));
test("timeout kills the group and reports 124", async () => {
  const r = await runScript({ language: "shell", code: "sleep 30 & sleep 30", cwd, tmpDir, timeoutMs: 300 });
  expect(r).toMatchObject({ exit_code: 124, timed_out: true });
});
test("output cap stops a runaway script", async () => {
  const r = await runScript({ language: "shell", code: "yes", cwd, tmpDir, maxOutputBytes: 100_000 });
  expect(r.capped).toBe(true);
  expect(r.output.endsWith("…[dừng: output vượt 50 MB]")).toBe(true);
});
test("temp script file is removed", async () => {
  await runScript({ language: "shell", code: "true", cwd, tmpDir });
  expect(readdirSync(tmpDir)).toEqual([]);
});
test("buildExcerpt is exported and honors intent and budget", () => {
  const text = Array.from({ length: 200 }, (_, i) => (i === 100 ? "needle here" : `line ${i}`)).join("\n");
  const e = buildExcerpt(text, "needle", 400);
  expect(e).toContain("needle here");
  expect(Buffer.byteLength(e)).toBeLessThanOrEqual(400);
});
