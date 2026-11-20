import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ADAPTERS } from "../plugin/core/adapters";
import { callLocalTool } from "../plugin/core/local-tools";

const ROOT = join(import.meta.dir, "..");
let base: string, prevCfg: string | undefined;
beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "ctxhub-fix-"));
  const cfg = join(base, "cfg");
  mkdirSync(cfg, { recursive: true });
  writeFileSync(join(cfg, "config.json"), JSON.stringify({ server_url: "http://127.0.0.1:1", mode: "local", install_dir: ROOT }));
  prevCfg = process.env.CTXHUB_CONFIG_DIR;
  process.env.CTXHUB_CONFIG_DIR = cfg;
});
afterEach(() => {
  if (prevCfg === undefined) delete process.env.CTXHUB_CONFIG_DIR; else process.env.CTXHUB_CONFIG_DIR = prevCfg;
  rmSync(base, { recursive: true, force: true });
});

test("a reply over the limit after a stored run is an error that names the stored id and hub_find_output", async () => {
  writeFileSync(join(base, "big.txt"), Array.from({ length: 5000 }, (_, i) => i + 1).join("\n"));
  const r = await callLocalTool("hub_exec", { language: "shell", code: "cat big.txt" }, { cwd: base, session: "s", replyLimit: 10 } as any);
  expect(r.isError).toBe(true);
  expect(r.content[0].text).toMatch(/hub_find_output\(\{"q":"…","id":"[0-9a-zA-Z-]+"\}\)/);
});

test("withOutput survives an unparseable context", () => {
  const out = JSON.parse(ADAPTERS["claude-code"]!.withOutput!("not json {", "POINTER"));
  expect(out.hookSpecificOutput.updatedMCPToolOutput).toBe("POINTER");
});
