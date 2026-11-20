import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { isRaw, sandboxMode } from "../plugin/core/sandbox-config";

let base: string, repo: string, home: string;
const writeJson = (file: string, value: unknown) => {
  mkdirSync(join(file, ".."), { recursive: true });
  writeFileSync(file, JSON.stringify(value));
};

beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "ctxhub-sbx-"));
  repo = join(base, "repo");
  home = join(base, "home");
  mkdirSync(join(repo, ".git"), { recursive: true });
  mkdirSync(join(home, ".claude"), { recursive: true });
});
afterEach(() => rmSync(base, { recursive: true, force: true }));

test("CTXHUB_SANDBOX=0 turns it off", () => expect(sandboxMode(repo, { CTXHUB_SANDBOX: "0" }, home)).toBe("off"));
test("ctxhub.json sandbox:false turns it off for that repo", () => { writeJson(join(repo, "ctxhub.json"), { sandbox: false }); expect(sandboxMode(repo, {}, home)).toBe("off"); });
test("context-mode enabled in user settings stands the sandbox down", () => { writeJson(join(home, ".claude/settings.json"), { enabledPlugins: { "context-mode@context-mode": true } }); expect(sandboxMode(repo, {}, home)).toBe("off"); });
test("context-mode enabled in repo settings.local.json stands the sandbox down", () => { writeJson(join(repo, ".claude/settings.local.json"), { enabledPlugins: { "context-mode@x": true } }); expect(sandboxMode(repo, {}, home)).toBe("off"); });
test("CTXHUB_SANDBOX=force wins over context-mode", () => { writeJson(join(home, ".claude/settings.json"), { enabledPlugins: { "context-mode@context-mode": true } }); expect(sandboxMode(repo, { CTXHUB_SANDBOX: "force" }, home)).toBe("on"); });
test("context-mode present but false does not count", () => { writeJson(join(home, ".claude/settings.json"), { enabledPlugins: { "context-mode@context-mode": false } }); expect(sandboxMode(repo, {}, home)).toBe("on"); });
test("broken settings JSON is ignored", () => { writeFileSync(join(home, ".claude/settings.json"), "{"); expect(sandboxMode(repo, {}, home)).toBe("on"); });
test("isRaw sees the prefix only at the start", () => { expect(isRaw("CTXHUB_RAW=1 bun test")).toBe(true); expect(isRaw("echo CTXHUB_RAW=1 bun test")).toBe(false); });
