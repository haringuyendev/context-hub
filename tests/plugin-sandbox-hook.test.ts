import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { updateJournal } from "../plugin/core/journal";
import { EXEC_TOOL } from "../plugin/core/sandbox-policy";
import { contextOf, startHarness, type Harness } from "./plugin-hook-harness";

let h: Harness;
let repo: string;
let home: string;
let homeEnv: Record<string, string>;
beforeAll(async () => {
  h = await startHarness();
  repo = h.makeRepo();
  home = mkdtempSync(join(tmpdir(), "ctxhub-home-")); // a home without context-mode, whatever the machine's own has
  homeEnv = { HOME: home };
  await h.runHook(h.sessionStart(repo, "sess-a"), homeEnv);
});
afterAll(() => { h.stop(); rmSync(home, { recursive: true, force: true }); });

const pre = (command: string, tool_name = "Bash") => ({ session_id: "sess-a", cwd: repo, hook_event_name: "PreToolUse", tool_name, tool_input: { command } });
const post = (tool_name: string, output: unknown, tool_input: unknown = {}) =>
  ({ session_id: "sess-a", cwd: repo, hook_event_name: "PostToolUse", tool_name, tool_input, tool_response: typeof output === "string" ? { content: [{ type: "text", text: output }] } : output });
const run = async (input: unknown, env: Record<string, string> = {}) => (await h.runHook(input, { ...homeEnv, ...env })).stdout;
const records = (): string => {
  updateJournal({ workdir: h.workdir } as any, "sess-a", () => {});
  return readFileSync(join(h.workdir, "sessions", "sess-a.json"), "utf8");
};

describe("sandbox hooks", () => {
  test("a build command under a Bash ask rule gets no deny from the hook", async () => {
    mkdirSync(join(home, ".claude"), { recursive: true });
    writeFileSync(join(home, ".claude", "settings.json"), JSON.stringify({ permissions: { ask: ["Bash(bun test:*)"] } }));
    try {
      expect((await run(pre("bun test"))).trim()).toBe("");
      expect(JSON.parse(await run(pre("bunx tsc --noEmit"))).hookSpecificOutput.permissionDecision).toBe("deny");
    } finally { rmSync(join(home, ".claude"), { recursive: true, force: true }); }
  });

  test("PreToolUse on bun test returns a deny naming hub_exec", async () => {
    const out = JSON.parse(await run(pre("bun test")));
    expect(out.hookSpecificOutput.hookEventName).toBe("PreToolUse");
    expect(out.hookSpecificOutput.permissionDecision).toBe("deny");
    expect(out.hookSpecificOutput.permissionDecisionReason).toContain("hub_exec");
  });

  test("a denied command is not logged as run", async () => {
    await run(pre("bun test --denied-marker"));
    expect(records()).not.toContain("denied-marker");
  });

  test("CTXHUB_SANDBOX=0 lets it through", async () => expect(await run(pre("bun test"), { CTXHUB_SANDBOX: "0" })).toBe(""));

  test("a CTXHUB_RAW=1 command lets it through", async () => expect(await run(pre("CTXHUB_RAW=1 bun test"))).toBe(""));

  test("context-mode enabled lets it through", async () => {
    const other = mkdtempSync(join(tmpdir(), "ctxhub-home-"));
    mkdirSync(join(other, ".claude"));
    writeFileSync(join(other, ".claude", "settings.json"), JSON.stringify({ enabledPlugins: { "context-mode@context-mode": true } }));
    try {
      expect(await run(pre("bun test"), { HOME: other })).toBe("");
      expect(await run(post("mcp__other__big", "y".repeat(20000)), { HOME: other })).toBe("");
    } finally { rmSync(other, { recursive: true, force: true }); }
  });

  test("a crashing policy lets the call through with exit 0", async () => {
    const r = await h.runHook(null, homeEnv, "{not json");
    expect(r.code).toBe(0);
    expect(r.stdout).toBe("");
  });

  test("a command the policy does not know lets it through", async () => expect(await run(pre("git status"))).toBe(""));

  test("third-party MCP output over 4096 bytes is replaced by a pointer", async () => {
    const big = "line one\n" + "y".repeat(20000) + "\nERROR: boom\n";
    const out = JSON.parse(await run(post("mcp__other__big", big)));
    const pointer: string = out.hookSpecificOutput.updatedMCPToolOutput;
    expect(out.hookSpecificOutput.hookEventName).toBe("PostToolUse");
    expect(Buffer.byteLength(pointer)).toBeLessThanOrEqual(4096);
    expect(pointer).toContain("hub_find_output");
    expect(pointer).toContain(String(Buffer.byteLength(big)));
    expect(pointer).toContain("line one");
  });

  test("third-party MCP output of 4096 bytes or less is untouched", async () => expect(await run(post("mcp__other__small", "y".repeat(4096)))).toBe(""));

  test("a string tool_response is measured and replaced too", async () => {
    const out = JSON.parse(await run({ ...post("mcp__other__big", ""), tool_response: "z".repeat(9000) }));
    expect(out.hookSpecificOutput.updatedMCPToolOutput).toContain("hub_find_output");
  });

  test("hub's own tools are never replaced", async () =>
    expect(await run(post("mcp__plugin_medviet-context-hub_context-hub__hub_search", "y".repeat(20000)))).not.toContain("updatedMCPToolOutput"));

  test("Bash output is never replaced", async () => expect(await run(post("Bash", { stdout: "y".repeat(20000) }, { command: "ls" }))).not.toContain("updatedMCPToolOutput"));


  test("hub_exec with javascript records no command and never the output", async () => {
    const stdout = await run(post(EXEC_TOOL, JSON.stringify({ exit_code: 0, bytes: 9, stored: true, excerpt: "SECRETOUT" }), { language: "javascript", code: "console.log('js-marker')" }));
    expect(records()).not.toContain("js-marker");
    expect(records()).not.toContain("SECRETOUT");
    expect(stdout).not.toContain("SECRETOUT");
  });

  test("hub_exec with a shell snippet records a label and the store id, never the code or the output", async () => {
    await run(post(EXEC_TOOL, JSON.stringify({ id: "rec01", exit_code: 0, bytes: 9, stored: true, excerpt: "SECRETOUT2" }), { language: "shell", code: "bun run recorded-marker" }));
    const log = records();
    expect(log).toMatch(/hub_exec shell \[[0-9a-f]{8}\] #rec01/);
    expect(log).not.toContain("recorded-marker");
    expect(log).not.toContain("SECRETOUT2");
  });

  test("a deny and a replace report their sizes, never text", async () => {
    const seen: any[] = [];
    const sink = Bun.serve({ port: 0, async fetch(req) { if (new URL(req.url).pathname === "/api/usage") seen.push(await req.json()); return new Response("{}"); } });
    h.writeConfig(`http://localhost:${sink.port}`);
    try {
      const deny = JSON.parse(await run(pre("bun test")));
      const big = "q".repeat(9000);
      const rep = JSON.parse(await run(post("mcp__other__big", big)));
      const end = Date.now() + 3000;
      while (seen.length < 2 && Date.now() < end) await Bun.sleep(25);
      const bytes = (s: string) => Buffer.byteLength(s);
      expect(seen).toContainEqual({ tool: "hook_deny", served: bytes(deny.hookSpecificOutput.permissionDecisionReason), source: 0 });
      expect(seen).toContainEqual({ tool: "hook_replace", served: bytes(rep.hookSpecificOutput.updatedMCPToolOutput), source: 9000 });
    } finally { h.writeConfig(); sink.stop(true); }
  });

  test("codex PreToolUse is unchanged", async () => {
    const heredoc = { command: "apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: heredoc.txt\n+via shell\n*** End Patch\nEOF" };
    const codexPre = { session_id: "c0dex-0001", cwd: repo, turn_id: "t1", hook_event_name: "PreToolUse", tool_name: "Bash", tool_input: heredoc, tool_use_id: "call_2" };
    const r = await h.runHook(codexPre, homeEnv, undefined, "codex");
    expect(r).toMatchObject({ code: 0, stdout: "" }); // the same answer tests/codex-adapter.test.ts expects
    const plain = await h.runHook({ ...codexPre, tool_input: { command: "bun test" } }, homeEnv, undefined, "codex");
    expect(plain).toMatchObject({ code: 0, stdout: "" }); // no sandbox deny for Codex
  });
});
