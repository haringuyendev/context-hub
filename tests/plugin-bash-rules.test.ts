import { afterEach, beforeEach, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { bashRuleFor } from "../plugin/core/bash-rules";
import { ADAPTERS } from "../plugin/core/adapters";

let base: string, home: string, repo: string;
beforeEach(() => {
  base = mkdtempSync(join(tmpdir(), "ctxhub-rules-"));
  home = join(base, "home");
  repo = join(base, "repo");
  mkdirSync(join(home, ".claude"), { recursive: true });
  mkdirSync(join(repo, ".git"), { recursive: true });
  mkdirSync(join(repo, ".claude"), { recursive: true });
  mkdirSync(join(repo, "sub"), { recursive: true });
});
afterEach(() => rmSync(base, { recursive: true, force: true }));

const userRules = (p: { deny?: string[]; ask?: string[] }) => writeFileSync(join(home, ".claude", "settings.json"), JSON.stringify({ permissions: p }));

test("no settings, no rule", () => {
  expect(bashRuleFor("bun test", repo, home)).toBeNull();
});

test("bare Bash matches every command", () => {
  userRules({ ask: ["Bash"] });
  expect(bashRuleFor("bun test", repo, home)).toBe("ask");
});

test("exact form matches only that command", () => {
  userRules({ deny: ["Bash(bun test)"] });
  expect(bashRuleFor("bun test", repo, home)).toBe("deny");
  expect(bashRuleFor("bun test --watch", repo, home)).toBeNull();
});

test("prefix form :* matches the command and its arguments", () => {
  userRules({ ask: ["Bash(bun test:*)"] });
  expect(bashRuleFor("bun test", repo, home)).toBe("ask");
  expect(bashRuleFor("bun test tests/a.test.ts", repo, home)).toBe("ask");
  expect(bashRuleFor("bun run serve", repo, home)).toBeNull();
});

test("star wildcards inside the parentheses", () => {
  userRules({ ask: ["Bash(dotnet * --configuration Release)", "Bash(*publish*)"] });
  expect(bashRuleFor("dotnet build --configuration Release", repo, home)).toBe("ask");
  expect(bashRuleFor("dotnet build", repo, home)).toBeNull();
  expect(bashRuleFor("npm publish --tag x", repo, home)).toBe("ask");
});

test("each && || ; | segment is matched, not only the whole command", () => {
  userRules({ deny: ["Bash(git push:*)"] });
  expect(bashRuleFor("cd x && git push origin main", repo, home)).toBe("deny");
  expect(bashRuleFor("echo a; git push", repo, home)).toBe("deny");
  expect(bashRuleFor("true || git push -f", repo, home)).toBe("deny");
  expect(bashRuleFor("git log | head", repo, home)).toBeNull();
});

test("deny beats ask, whichever file holds it", () => {
  userRules({ ask: ["Bash(bun test:*)"] });
  writeFileSync(join(repo, ".claude", "settings.local.json"), JSON.stringify({ permissions: { deny: ["Bash(bun test:*)"] } }));
  expect(bashRuleFor("bun test", repo, home)).toBe("deny");
});

test("project settings are found from a subdirectory; other tools' rules and bad files are skipped", () => {
  writeFileSync(join(repo, ".claude", "settings.json"), JSON.stringify({ permissions: { ask: ["Read(*)", "Bash(make:*)"] } }));
  writeFileSync(join(repo, ".claude", "settings.local.json"), "{ not json");
  userRules({});
  expect(bashRuleFor("make all", join(repo, "sub"), home)).toBe("ask");
  expect(bashRuleFor("ls", join(repo, "sub"), home)).toBeNull();
});

test("PreToolUse leaves a command under a Bash rule to Claude Code", async () => {
  writeFileSync(join(repo, ".claude", "settings.json"), JSON.stringify({ permissions: { ask: ["Bash(bun test:*)"] } }));
  const { onToolPre } = await import("../plugin/core/events/sandbox");
  const adapter = ADAPTERS["claude-code"]!;
  const prevHome = process.env.HOME, prevMode = process.env.CTXHUB_SANDBOX;
  process.env.HOME = home;
  process.env.CTXHUB_SANDBOX = "force";
  try {
    const input = (command: string) => ({ session_id: "s", cwd: repo, hook_event_name: "PreToolUse", tool_name: "Bash", tool_input: { command } });
    expect(await onToolPre(adapter, input("bun test"))).toBeNull();
    expect(JSON.parse((await onToolPre(adapter, input("bunx tsc --noEmit")))!).hookSpecificOutput.permissionDecision).toBe("deny");
  } finally {
    if (prevHome === undefined) delete process.env.HOME; else process.env.HOME = prevHome;
    if (prevMode === undefined) delete process.env.CTXHUB_SANDBOX; else process.env.CTXHUB_SANDBOX = prevMode;
  }
});

test("normalisation: extra spaces, a quoted first word and a single & do not hide a rule", () => {
  userRules({ deny: ["Bash(git push:*)"] });
  for (const c of ["git   push", '"git" push', "echo a & git push", "echo a &git push"]) expect([c, bashRuleFor(c, repo, home)]).toEqual([c, "deny"]);
});

test("projectDir decides which project settings apply, not cwd", () => {
  writeFileSync(join(repo, ".claude", "settings.json"), JSON.stringify({ permissions: { deny: ["Bash(make:*)"] } }));
  userRules({});
  const outside = join(base, "elsewhere");
  mkdirSync(join(outside, ".git"), { recursive: true });
  expect(bashRuleFor("make all", outside, home)).toBeNull();
  expect(bashRuleFor("make all", outside, home, repo)).toBe("deny");
});

test("runnable: a strict whitelist of build/http/print segments and trailing limiters", async () => {
  const { runnable } = await import("../plugin/core/sandbox-policy");
  mkdirSync(join(repo, "sub"), { recursive: true });
  const ok = (c: string) => runnable(c, repo);
  for (const c of ["bun test", "cd sub && npm run build", "bun test 2>&1 | tail -20", "curl -s https://x | head", "cat big.log | grep ERR", "bun test > /dev/null 2>&1", "wget -qO- https://x | wc -l", "head big.log"]) expect([c, ok(c)]).toEqual([c, true]);
  for (const c of ["echo hi", "FOO=1 bun test", "env bun test", "bash -c 'bun test'", "(bun test)", "bun test &", "bun test |& tee x", "echo $(bun test)", "bun test; sudo ls", "bun test 'unclosed",
    "grep x f", "bun test; cd sub", "cd .. && bun test", "cd /etc && bun test", "bun test | tee f", "cat < /etc/hosts", "cat $HOME/x", "bun -e 'fetch(1);Bun.spawn([])'"]) expect([c, ok(c)]).toEqual([c, false]);
});
