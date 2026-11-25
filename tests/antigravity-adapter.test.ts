import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import { ADAPTERS } from "../plugin/core/adapters";
import { buildPlugin, installAntigravity, PLUGIN_NAME, uninstallAntigravity, type AgyRunner } from "../antigravity/install";
import { FEATURE, startHarness, type Harness } from "./plugin-hook-harness";

const ROOT = resolve(import.meta.dir, "..");
const HOOK = join(ROOT, "plugin", "hooks", "hook.ts");
const STOP = join(ROOT, "plugin", "hooks", "stop.ts");
const agy = ADAPTERS["antigravity"]!;

let h: Harness;
beforeEach(async () => { h = await startHarness(); });
afterEach(() => h.stop());

/** Runs a hook script with `--agent antigravity` the way the installed `hooks.json` does (`cwd` can be the built plugin). */
async function run(script: string, input: unknown, raw?: string, cwd?: string) {
  const env: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: h.configDir, CTXHUB_WORKDIR: h.workdir };
  delete env.CTXHUB_TOKEN;
  const started = performance.now();
  const proc = Bun.spawn([process.execPath, script, "--agent", "antigravity"], {
    env: env as Record<string, string>, stdout: "pipe", stderr: "pipe", cwd,
    stdin: new TextEncoder().encode(raw ?? JSON.stringify(input)),
  });
  const [stdout, stderr, code] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text(), proc.exited]);
  return { stdout, stderr, code, ms: performance.now() - started };
}
const hook = (input: unknown, raw?: string) => run(HOOK, input, raw);
const stop = (input: unknown) => run(STOP, input);

// Field sets as docs/hook-contract.md records them for agy 1.5.10 (values made up).
const CONV = "00000000-0000-0000-0000-00000000a001";
const common = (cwd: string, lastUserInput = "", conv = CONV) => ({
  artifactDirectoryPath: "/tmp/fake/brain/x", conversationId: conv, cwd, lastUserInput, modelName: "gemini-3.1-pro-low",
  transcriptPath: "/tmp/fake/brain/x/transcript_full.jsonl", workspacePaths: [cwd],
});
const sessionStart = (cwd: string, text = "") => ({ ...common(cwd, text), hookEventName: "SessionStart" });
const preInvocation = (cwd: string, text: string, invocationNum = 0) =>
  ({ ...common(cwd, text), hookEventName: "PreInvocation", invocationNum, initialNumSteps: 1 });
const postTool = (cwd: string, name: string, args: unknown, error = "") =>
  ({ ...common(cwd, "edit some files"), hookEventName: "PostToolUse", stepIdx: 3, toolCall: { id: "t1", name, args }, error });
const stopEvent = (cwd: string, executionNum = 0) => ({
  ...common(cwd, "edit some files"), hookEventName: "Stop", executionNum, continuationActive: false, terminationReason: "NO_TOOL_CALL", fullyIdle: true, error: "",
});

const injected = (stdout: string): string => JSON.parse(stdout).injectSteps[0].systemMessage.systemMessage;
const journalOf = (conv = CONV) => JSON.parse(readFileSync(join(h.workdir, "sessions", `${conv}.json`), "utf8"));
const TITLES = ["Đang làm dở", "Đã xong", "Quyết định và lý do", "Đã thử rồi bỏ", "Chỗ cần biết", "Bước tiếp theo"];
const noteText = (doing: string) => TITLES.map((t) => `## ${t}\n${t === "Đang làm dở" ? doing : ""}\n`).join("\n");
const notes = async () => (await h.state()).notes as any[];
const bytes = (s: string) => Buffer.byteLength(s);

describe("antigravity adapter", () => {
  test("maps the events the contract observed and nothing else", () => {
    expect(agy.id).toBe("antigravity");
    const of = (input: object) => agy.eventOf(input);
    const file = { toolCall: { name: "edit_file", args: { Path: "/r/a.txt" } }, error: "" };
    expect(of({ hookEventName: "SessionStart" })).toBe("session_start");
    expect(of({ hookEventName: "PreInvocation", invocationNum: 0 })).toBe("prompt");
    expect(of({ hookEventName: "PostToolUse", ...file })).toBe("tool");
    expect(of({ hookEventName: "Stop", executionNum: 0 })).toBe("stop");
    // only the first invocation of a user message is a prompt (a later one, also after a forced continue, is not)
    expect(of({ hookEventName: "PreInvocation", invocationNum: 1 })).toBeNull();
    expect(of({ hookEventName: "PreInvocation", invocationNum: 6 })).toBeNull();
    expect(of({ hookEventName: "PreInvocation" })).toBeNull();
    expect(of({ hookEventName: "PreToolUse", ...file })).toBe("tool_pre");
    // events the contract says do not exist or carry nothing the core needs
    for (const name of ["SessionEnd", "UserPromptSubmit", "PostInvocation", "PreModelRequest", ""]) {
      expect(of({ hookEventName: name, ...file })).toBeNull();
    }
    expect(of({})).toBeNull();
    expect(agy.eventOf(null)).toBeNull();
    // a failed tool, a relative or missing path, a shell command, an MCP call and a name never observed: not a tool event
    expect(of({ hookEventName: "PostToolUse", toolCall: file.toolCall, error: "target content not found in the file" })).toBeNull();
    expect(of({ hookEventName: "PostToolUse", toolCall: { name: "read_file", args: { Path: "a.txt" } }, error: "" })).toBeNull();
    expect(of({ hookEventName: "PostToolUse", toolCall: { name: "edit_file", args: {} }, error: "" })).toBeNull();
    expect(of({ hookEventName: "PostToolUse", toolCall: { name: "edit_file" }, error: "" })).toBeNull();
    expect(of({ hookEventName: "PostToolUse", toolCall: { name: "run_command", args: { CommandLine: "cat /r/a.txt" } }, error: "" })).toBeNull();
    expect(of({ hookEventName: "PostToolUse", toolCall: { name: "call_mcp_tool", args: { ToolName: "hub_state" } }, error: "" })).toBeNull();
    expect(of({ hookEventName: "PostToolUse", toolCall: { name: "view_file", args: { Path: "/r/a.txt" } }, error: "" })).toBeNull();
    expect(of({ hookEventName: "PostToolUse", toolCall: { name: "multi_replace_file_content", args: { Path: "/r/a.txt" } }, error: "" })).toBeNull();
  });

  test("tool() reads one absolute Path from the three file tools", () => {
    const t = (name: string, args: unknown, error = "") => agy.tool({ toolCall: { name, args }, error });
    expect(t("read_file", { Path: "/r/a.txt" })).toEqual({ kind: "read", path: "/r/a.txt" });
    expect(t("edit_file", { Path: "/r/a.txt", Target: "x", Replacement: "y" })).toEqual({ kind: "edit", path: "/r/a.txt" });
    expect(t("write_file", { Path: "/r/src/new.txt", Content: "z" })).toEqual({ kind: "edit", path: "/r/src/new.txt" });
    expect(t("edit_file", { Path: "/r/a.txt" }, "file does not exist")).toBeNull();
    expect(t("edit_file", { Path: "src/a.txt" })).toBeNull();
    expect(t("edit_file", { Path: 5 })).toBeNull();
    expect(t("run_command", { CommandLine: "echo x" })).toBeNull();
    expect(t("toString", { Path: "/r/a.txt" })).toBeNull();
    expect(agy.tool({})).toBeNull();
  });

  test("session id, working directory and prompt come from the Antigravity fields", () => {
    expect(agy.sessionId({ conversationId: CONV, session_id: "other" })).toBe(CONV);
    expect(agy.sessionId({})).toBe("");
    expect(agy.cwd({ cwd: "/r", workspacePaths: ["/w"] })).toBe("/r");
    expect(agy.cwd({ workspacePaths: ["/w", "/v"] })).toBe("/w");
    expect(agy.cwd({ cwd: "", workspacePaths: ["/w"] })).toBe("/w");
    expect(agy.cwd({})).toBe("");
    expect(agy.prompt({ lastUserInput: "sửa tiếp", prompt: "no" })).toBe("sửa tiếp");
    expect(agy.prompt({})).toBe("");
  });

  test("context and block use the contract's shapes; a tool event has no context channel", () => {
    expect(JSON.parse(agy.context("session_start", "x"))).toEqual({ injectSteps: [{ systemMessage: { systemMessage: "x" } }] });
    expect(JSON.parse(agy.context("prompt", "y"))).toEqual({ injectSteps: [{ systemMessage: { systemMessage: "y" } }] });
    expect(agy.context("tool", "z")).toBe("");
    expect(agy.context("stop", "w")).toBe("");
    expect(agy.context("session_end", "w")).toBe("");
    expect(JSON.parse(agy.block("vì sao"))).toEqual({ decision: "continue", reason: "vì sao" });
  });

  test("a stop after a forced continuation is recognised by executionNum above 0, in the adapter", () => {
    expect(agy.stopContinued!({ executionNum: 0, continuationActive: false })).toBe(false);
    expect(agy.stopContinued!({ executionNum: 1, continuationActive: false })).toBe(true);
    expect(agy.stopContinued!({ executionNum: 3 })).toBe(true);
    expect(agy.stopContinued!({ continuationActive: true })).toBe(false); // observed to be false when the docs say true: not used
    expect(agy.stopContinued!({})).toBe(false);
    // the other two adapters keep reading stop_hook_active in stop.ts
    expect(ADAPTERS["claude-code"]!.stopContinued).toBeUndefined();
    expect(ADAPTERS["codex"]!.stopContinued).toBeUndefined();
  });

  test("core/events and stop.ts hold no Antigravity event, field or tool name", () => {
    const dir = resolve(ROOT, "plugin", "core", "events");
    const files = [...readdirSync(dir).filter((f) => f.endsWith(".ts")).map((f) => join(dir, f)), STOP, HOOK];
    const banned = [
      /\bPreInvocation\b/, /\bPostInvocation\b/, /\binvocationNum\b/, /\bexecutionNum\b/, /\bconversationId\b/, /\blastUserInput\b/,
      /\binjectSteps\b/, /\bworkspacePaths\b/, /"read_file"/, /"edit_file"/, /"write_file"/, /"run_command"/, /\bantigravity\b/i,
    ];
    for (const f of files) {
      const src = readFileSync(f, "utf8");
      for (const b of banned) expect({ file: f, has: b.test(src) ? String(b) : null }).toEqual({ file: f, has: null });
    }
  });
});

describe("antigravity hooks", () => {
  test("SessionStart: the state block, with a note Claude Code wrote, in the injection shape", async () => {
    await h.postNote(h.noteInput(1, { agent: "claude-code" }));
    const root = h.makeRepo();
    const r = await hook(sessionStart(root));
    expect(r).toMatchObject({ code: 0, stderr: "" });
    expect(injected(r.stdout)).toContain("Đang làm dở số 1");
  });

  test("the state block and the recall keep the existing byte caps", async () => {
    for (let n = 1; n <= 9; n++) {
      await h.postNote(h.noteInput(n, {
        refs: { files: [`F${n}.cs`], symbols: [], features: [FEATURE], tickets: [] },
        sections: { doing: `Đang làm dở số ${n} ` + "mô tả dài ".repeat(60), done: "", decisions: "", abandoned: "", pointers: "", next: "" },
      }));
    }
    const root = h.makeRepo();
    const state = await hook(sessionStart(root));
    expect(bytes(injected(state.stdout))).toBeLessThanOrEqual(4096);
    const recall = await hook(preInvocation(root, `Sửa tiếp ${FEATURE} giúp tôi`));
    expect(bytes(injected(recall.stdout))).toBeLessThanOrEqual(2048);
  });

  test("PreInvocation: recall on the first invocation, nothing on the others", async () => {
    await h.postNote(h.noteInput(1, { refs: { files: ["F1.cs"], symbols: [], features: [FEATURE], tickets: [] } }));
    const root = h.makeRepo();
    const later = await hook(preInvocation(root, `Sửa tiếp ${FEATURE} giúp tôi`, 3));
    expect(later).toMatchObject({ code: 0, stdout: "" });
    const first = await hook(preInvocation(root, `Sửa tiếp ${FEATURE} giúp tôi`, 0));
    expect(first.code).toBe(0);
    expect(injected(first.stdout)).toContain("Đang làm dở số 1");
    // a hit shown once is not shown again in the session
    expect((await hook(preInvocation(root, `Sửa tiếp ${FEATURE} giúp tôi`, 0))).stdout).toBe("");
  });

  test("PreInvocation: a prompt that matches nothing prints nothing", async () => {
    const root = h.makeRepo();
    expect(await hook(preInvocation(root, "xin chào"))).toMatchObject({ code: 0, stdout: "" });
  });

  test("PostToolUse: an edit lands in the journal, a read marks the repo touched, neither prints anything", async () => {
    await h.postNote(h.noteInput(1, { refs: { files: ["a.txt"], symbols: [], features: [], tickets: [] } })); // a file hint exists, but cannot be delivered
    const root = h.makeRepo();
    const real = realpathSync(root);
    await hook(sessionStart(root));
    const read = await hook(postTool(root, "read_file", { Path: `${real}/a.txt` }));
    expect(read).toMatchObject({ code: 0, stdout: "", stderr: "" });
    expect(readFileSync(join(h.configDir, "sessions", `${CONV}.json`), "utf8")).toContain(real);
    expect(journalOf().edited).toEqual([]);
    const edit = await hook(postTool(root, "edit_file", { Path: `${real}/a.txt`, Target: "init", Replacement: "x" }));
    expect(edit).toMatchObject({ code: 0, stdout: "", stderr: "" });
    const write = await hook(postTool(root, "write_file", { Path: `${real}/src/new.txt`, Content: "z\n" }));
    expect(write).toMatchObject({ code: 0, stdout: "" });
    expect(journalOf().edited).toEqual(["a.txt", "src/new.txt"]);
  });

  test("PostToolUse: a failed tool, a shell command, an MCP call and a path outside every repo leave no trace", async () => {
    const root = h.makeRepo();
    const real = realpathSync(root);
    await hook(sessionStart(root));
    const outside = h.tmp("outside");
    const quiet = [
      postTool(root, "edit_file", { Path: `${real}/a.txt`, Target: "nope", Replacement: "x" }, "target content not found in the file"),
      postTool(root, "read_file", { Path: `${real}/missing.txt` }, "file does not exist"),
      postTool(root, "edit_file", { Path: "a.txt", Target: "i", Replacement: "x" }),
      postTool(root, "edit_file", {}),
      postTool(root, "run_command", { CommandLine: "echo x > a.txt", WaitMsBeforeAsync: 500 }),
      postTool(root, "call_mcp_tool", { ServerName: "ctxhub_hub", ToolName: "hub_state", Arguments: {} }),
      postTool(root, "edit_file", { Path: `${realpathSync(outside)}/x.txt`, Target: "i", Replacement: "x" }),
    ];
    for (const input of quiet) expect(await hook(input)).toMatchObject({ code: 0, stdout: "", stderr: "" });
    expect(journalOf().edited).toEqual([]);
  });

  test("an unknown event, no conversation id and stdin that is not JSON: exit 0, nothing printed", async () => {
    const root = h.makeRepo();
    expect(await hook({ ...common(root), hookEventName: "SessionEnd" })).toMatchObject({ code: 0, stdout: "" });
    expect(await hook({ ...common(root), hookEventName: "PostInvocation", invocationNum: 0 })).toMatchObject({ code: 0, stdout: "" });
    expect(await hook({ ...common(root), hookEventName: "SomethingNew" })).toMatchObject({ code: 0, stdout: "" });
    const { conversationId: _c, ...noConv } = postTool(root, "edit_file", { Path: `${realpathSync(root)}/a.txt`, Target: "i", Replacement: "x" });
    expect((await hook(noConv)).code).toBe(0);
    expect(await hook(null, "{not json")).toMatchObject({ code: 0, stdout: "" });
    expect(await hook(null, "")).toMatchObject({ code: 0, stdout: "" });
  });

  test("a repo the hub does not know stays silent", async () => {
    const root = h.makeRepo("git@example.com:org/unknown.git");
    for (const input of [
      sessionStart(root), preInvocation(root, `Sửa tiếp ${FEATURE}`),
      postTool(root, "edit_file", { Path: `${realpathSync(root)}/a.txt`, Target: "i", Replacement: "x" }), stopEvent(root),
    ]) {
      const r = await (input.hookEventName === "Stop" ? stop(input) : hook(input));
      expect(r).toMatchObject({ code: 0, stdout: "", stderr: "" });
    }
    expect(existsSync(join(h.workdir, "sessions", `${CONV}.json`))).toBe(false);
  });

  test("the working directory falls back to the first workspace path", async () => {
    await h.postNote(h.noteInput(1));
    const root = h.makeRepo();
    const { cwd: _cwd, ...noCwd } = sessionStart(root);
    expect(injected((await hook(noCwd)).stdout)).toContain("Đang làm dở số 1");
  });

  test("Stop: blocks once with the continue shape when there are unnoted edits, and not again after the continuation", async () => {
    const root = h.makeRepo();
    const real = realpathSync(root);
    await hook(sessionStart(root));
    await hook(postTool(root, "edit_file", { Path: `${real}/a.txt`, Target: "init", Replacement: "x" }));
    const ask = await stop(stopEvent(root, 0));
    expect(ask).toMatchObject({ code: 0, stderr: "" });
    const out = JSON.parse(ask.stdout);
    expect(out.decision).toBe("continue");
    const pending = join(h.workdir, "notes", `${CONV}.md`);
    expect(out.reason).toContain(pending);
    expect(Object.keys(out).sort()).toEqual(["decision", "reason"]);

    // the agent writes the note, the forced continuation ends in a second stop: it submits and does not block again
    mkdirSync(join(h.workdir, "notes"), { recursive: true });
    writeFileSync(pending, noteText("Antigravity viết ghi chú này"));
    const second = await stop(stopEvent(root, 1));
    expect(second).toMatchObject({ code: 0, stdout: "", stderr: "" });
    const all = await notes();
    expect(all).toHaveLength(1);
    expect(all[0].agent).toBe("antigravity");
    expect(all[0].sections.doing).toContain("Antigravity viết ghi chú này");
  });

  test("Stop: a stop with executionNum 1 does not block even with unnoted edits", async () => {
    const root = h.makeRepo();
    await hook(sessionStart(root));
    await hook(postTool(root, "write_file", { Path: `${realpathSync(root)}/new.txt`, Content: "n" }));
    expect(await stop(stopEvent(root, 1))).toMatchObject({ code: 0, stdout: "" });
  });

  test("Stop: nothing edited, nothing to ask", async () => {
    const root = h.makeRepo();
    await hook(sessionStart(root));
    expect(await stop(stopEvent(root, 0))).toMatchObject({ code: 0, stdout: "" });
  });

  test("a note written in an Antigravity session carries agent antigravity and is shown to a claude-code session", async () => {
    const root = h.makeRepo();
    await hook(sessionStart(root));
    await hook(postTool(root, "edit_file", { Path: `${realpathSync(root)}/a.txt`, Target: "init", Replacement: "x" }));
    await stop(stopEvent(root, 0));
    mkdirSync(join(h.workdir, "notes"), { recursive: true });
    writeFileSync(join(h.workdir, "notes", `${CONV}.md`), noteText("Antigravity đang làm dở phần kê đơn"));
    await stop(stopEvent(root, 1));
    expect((await notes()).map((n) => n.agent)).toEqual(["antigravity"]);
    const claude = await h.runHook(h.sessionStart(root, "claude-sess"));
    expect(JSON.parse(claude.stdout).hookSpecificOutput.additionalContext).toContain("Antigravity đang làm dở phần kê đơn");
  });

  test("hub down: every antigravity hook exits 0 with empty stdout in under 2 s", async () => {
    const root = h.makeRepo();
    h.writeConfig("http://127.0.0.1:1");
    const runs = await Promise.all([
      hook(sessionStart(root)),
      hook(preInvocation(root, `Sửa tiếp ${FEATURE} giúp tôi`)),
      hook(postTool(root, "edit_file", { Path: `${realpathSync(root)}/a.txt`, Target: "i", Replacement: "x" })),
      stop(stopEvent(root, 1)),
    ]);
    for (const r of runs) {
      expect(r.code).toBe(0);
      expect(r.stdout).toBe("");
      expect(r.ms).toBeLessThan(2000);
    }
  });

  test("the Claude Code Stop hook still reads stop_hook_active", async () => {
    const root = h.makeRepo();
    await h.runHook({ session_id: "cc-1", cwd: root, hook_event_name: "SessionStart", source: "startup" });
    await h.runHook({ session_id: "cc-1", cwd: root, hook_event_name: "PostToolUse", tool_name: "Edit", tool_input: { file_path: join(realpathSync(root), "a.txt") } });
    const env = { ...process.env, CTXHUB_CONFIG_DIR: h.configDir, CTXHUB_WORKDIR: h.workdir } as Record<string, string>;
    delete env.CTXHUB_TOKEN;
    const runStop = async (active: boolean) => {
      const proc = Bun.spawn([process.execPath, STOP], {
        env, stdout: "pipe", stderr: "pipe", stdin: new TextEncoder().encode(JSON.stringify({ session_id: "cc-1", cwd: root, hook_event_name: "Stop", stop_hook_active: active, executionNum: 5 })),
      });
      return (await new Response(proc.stdout).text()).trim();
    };
    expect(JSON.parse(await runStop(false)).decision).toBe("block"); // executionNum is not Claude Code's field
    expect(await runStop(true)).toBe("");
  });
});

describe("antigravity install package", () => {
  const read = (dir: string, rel: string) => readFileSync(join(dir, rel), "utf8");
  const filesUnder = (dir: string): string[] =>
    readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? filesUnder(join(dir, e.name)) : [join(dir, e.name)]));

  test("build mode writes the plugin directory the contract requires", () => {
    const dest = join(h.tmp("agy-plugin"), "ctxhub");
    buildPlugin(dest);
    for (const f of [
      "plugin.json", "hooks.json", "mcp_config.json", "rules/AGENTS.md", "skills/ctxhub/SKILL.md",
      "hooks/hook.ts", "hooks/stop.ts", "bin/mcp-bridge.ts", "core/adapters.ts", "core/events/stop.ts", "templates/work-note.md", "templates/summary.md",
    ]) expect(existsSync(join(dest, f))).toBe(true);
    expect(existsSync(join(dest, "hooks", "hooks.json"))).toBe(false); // agy reads hooks.json at the plugin root only

    const manifest = JSON.parse(read(dest, "plugin.json"));
    expect(manifest.name).toBe(PLUGIN_NAME);
    expect(typeof manifest.version).toBe("string");
    expect(typeof manifest.description).toBe("string");

    const hooks = JSON.parse(read(dest, "hooks.json"));
    expect(Object.keys(hooks)).toHaveLength(1); // one named hook group, never a top-level "hooks" key
    const group = hooks[Object.keys(hooks)[0]!];
    expect(Object.keys(group).sort()).toEqual(["PostToolUse", "PreInvocation", "PreToolUse", "SessionStart", "Stop"]);
    expect(group.SessionStart).toEqual([{ type: "command", command: "bun ./hooks/hook.ts --agent antigravity", timeout: 5 }]);
    expect(group.PreInvocation).toEqual([{ type: "command", command: "bun ./hooks/hook.ts --agent antigravity", timeout: 5 }]);
    expect(group.PreToolUse).toEqual([{ matcher: "read_file|run_command", hooks: [{ type: "command", command: "bun ./hooks/hook.ts --agent antigravity", timeout: 5 }] }]);
    expect(group.PostToolUse).toEqual([{ matcher: "read_file|edit_file|write_file|run_command", hooks: [{ type: "command", command: "bun ./hooks/hook.ts --agent antigravity", timeout: 5 }] }]);
    expect(group.Stop).toEqual([{ type: "command", command: "bun ./hooks/stop.ts --agent antigravity", timeout: 30 }]);

    const mcp = JSON.parse(read(dest, "mcp_config.json"));
    const servers = Object.values<any>(mcp.mcpServers);
    expect(servers).toHaveLength(1);
    expect(servers[0].command).toBe("bun");
    expect(servers[0].args).toEqual(["./bin/mcp-bridge.ts"]);
    expect(servers[0].env ?? {}).toEqual({}); // no environment variable for the user to set
  });

  test("the built package has no absolute path under the home directory and no token", () => {
    const dest = join(h.tmp("agy-plugin"), "ctxhub");
    buildPlugin(dest);
    const home = homedir();
    const files = filesUnder(dest);
    expect(files.length).toBeGreaterThan(20);
    for (const f of files) {
      const text = readFileSync(f, "utf8");
      expect({ f, home: text.includes(home) }).toEqual({ f, home: false });
      expect({ f, token: text.includes(h.token) }).toEqual({ f, token: false });
      expect({ f, users: /\/(Users|home)\/[A-Za-z0-9._-]+\//.test(text) }).toEqual({ f, users: false });
    }
    for (const f of ["rules/AGENTS.md", "skills/ctxhub/SKILL.md"]) expect(read(dest, f)).not.toMatch(/\/(Users|home|private)\//);
  });

  test("the package carries instructions that make up for the hooks Antigravity lacks", () => {
    const dest = join(h.tmp("agy-plugin"), "ctxhub");
    buildPlugin(dest);
    const rules = read(dest, "rules/AGENTS.md");
    const skill = read(dest, "skills/ctxhub/SKILL.md");
    expect(skill).toMatch(/^---\nname: ctxhub\ndescription: .+\n---\n/);
    for (const text of [rules, skill]) {
      expect(text).toContain("`hub`"); // ask the hub about a file before editing it
      expect(text).toContain("hub_note"); // write a work note before finishing
      expect(text).toContain("call_mcp_tool");
      expect(text).toContain('"antigravity"');
    }
  });

  test("the built copy runs on its own: the hooks work from the plugin directory", async () => {
    const dest = join(h.tmp("agy-plugin"), "ctxhub");
    buildPlugin(dest);
    await h.postNote(h.noteInput(1, { agent: "claude-code" }));
    const root = h.makeRepo();
    const start = await run(join(dest, "hooks", "hook.ts"), sessionStart(root), undefined, dest);
    expect(injected(start.stdout)).toContain("Đang làm dở số 1");
    await run(join(dest, "hooks", "hook.ts"), postTool(root, "edit_file", { Path: `${realpathSync(root)}/a.txt`, Target: "init", Replacement: "x" }), undefined, dest);
    const ask = await run(join(dest, "hooks", "stop.ts"), stopEvent(root, 0), undefined, dest);
    const out = JSON.parse(ask.stdout);
    expect(out.decision).toBe("continue");
    expect(out.reason).toContain(join(dest, "templates", "work-note.md")); // the template it names is inside the package
    expect(existsSync(join(dest, "templates", "work-note.md"))).toBe(true);
  });

  test("the built bridge, started from the plugin directory with a relative path, answers MCP initialize", async () => {
    const dest = join(h.tmp("agy-plugin"), "ctxhub");
    buildPlugin(dest);
    const env = { ...process.env, CTXHUB_CONFIG_DIR: h.configDir } as Record<string, string>;
    const proc = Bun.spawn(["bun", "./bin/mcp-bridge.ts"], { cwd: dest, env, stdin: "pipe", stdout: "pipe", stderr: "ignore" });
    proc.stdin.write(JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-03-26", capabilities: {}, clientInfo: { name: "t", version: "0" } } }) + "\n");
    proc.stdin.flush();
    const reader = proc.stdout.getReader();
    const first = await Promise.race([reader.read(), Bun.sleep(8000).then(() => null)]);
    proc.kill();
    expect(first).not.toBeNull();
    const line = new TextDecoder().decode(first!.value).split("\n")[0]!;
    expect(JSON.parse(line).result.serverInfo).toBeDefined();
  });

  test("building twice gives the same files; a directory that is not ours is not overwritten", () => {
    const parent = h.tmp("agy-plugin");
    const dest = join(parent, "ctxhub");
    buildPlugin(dest);
    const before = filesUnder(dest).map((f) => [f, readFileSync(f, "utf8")]);
    buildPlugin(dest);
    expect(filesUnder(dest).map((f) => [f, readFileSync(f, "utf8")])).toEqual(before);

    const mine = join(parent, "mine");
    mkdirSync(mine);
    writeFileSync(join(mine, "notes.txt"), "của tôi\n");
    expect(() => buildPlugin(mine)).toThrow();
    expect(readdirSync(mine)).toEqual(["notes.txt"]);
    expect(() => buildPlugin("relative-dir")).toThrow(); // must be absolute
  });

  test("a rebuild drops files the new build no longer has", () => {
    const dest = join(h.tmp("agy-plugin"), "ctxhub");
    buildPlugin(dest);
    writeFileSync(join(dest, "stale.txt"), "x");
    mkdirSync(join(dest, "core", "old"), { recursive: true });
    writeFileSync(join(dest, "core", "old", "gone.ts"), "x");
    buildPlugin(dest);
    expect(existsSync(join(dest, "stale.txt"))).toBe(false);
    expect(existsSync(join(dest, "core", "old"))).toBe(false);
  });

  test("the command line: `build <dir>` writes the directory and runs no agy", async () => {
    const dest = join(h.tmp("agy-plugin"), "ctxhub");
    const proc = Bun.spawn([process.execPath, join(ROOT, "antigravity", "install.ts"), "build", dest], { stdout: "pipe", stderr: "pipe", env: { ...process.env, PATH: "/nonexistent" } });
    const [out, code] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
    expect(code).toBe(0);
    expect(out).toContain(dest);
    expect(statSync(join(dest, "hooks.json")).isFile()).toBe(true);
    const usage = Bun.spawn([process.execPath, join(ROOT, "antigravity", "install.ts")], { stdout: "pipe", stderr: "pipe" });
    expect(await usage.exited).toBe(2);
    rmSync(dest, { recursive: true, force: true });
  });

  test("install and uninstall drive `agy plugin` through the runner they are given (a stand-in here; agy is never started)", async () => {
    const calls: string[][] = [];
    let built: string | null = null;
    const runner: AgyRunner = async (args) => {
      calls.push(args);
      if (args[1] === "install") built = args[2]!;
      if (args[1] === "install") expect(existsSync(join(args[2]!, "plugin.json"))).toBe(true); // the directory exists while agy reads it
      return { code: 0, out: "" };
    };
    await installAntigravity(runner);
    expect(calls.map((c) => c.slice(0, 2).join(" "))).toEqual(["plugin validate", "plugin install"]);
    expect(calls[0]).toContain("--strict");
    expect(calls[0]![2]).toBe(calls[1]![2]);
    expect(built).not.toBeNull();
    expect(existsSync(built!)).toBe(false); // the temporary build is removed afterwards

    calls.length = 0;
    await uninstallAntigravity(runner);
    expect(calls).toEqual([["plugin", "uninstall", PLUGIN_NAME]]);

    const failing: AgyRunner = async (args) => ({ code: args[1] === "validate" ? 1 : 0, out: "bad" });
    calls.length = 0;
    await expect(installAntigravity(async (a) => { calls.push(a); return failing(a); })).rejects.toThrow();
    expect(calls.map((c) => c[1])).toEqual(["validate"]); // a failed validation stops before install
  });

  test("PreToolUse denies heavy run_command and big data read_file with hub_exec guidance", async () => {
    const repo = h.makeRepo();
    const pre = (name: string, args: unknown) => ({ ...common(repo, "run tests"), hookEventName: "PreToolUse", stepIdx: 1, toolCall: { id: "t1", name, args } });

    const denyRun = await hook(pre("run_command", { CommandLine: "bun test" }));
    expect(denyRun.code).toBe(0);
    const runOut = JSON.parse(denyRun.stdout);
    expect(runOut.decision).toBe("deny");
    expect(runOut.reason).toContain("call_mcp_tool(");
    expect(runOut.reason).toContain('"ToolName":"hub_exec"');

    const rawRun = await hook(pre("run_command", { CommandLine: "CTXHUB_RAW=1 bun test" }));
    expect(rawRun.stdout.trim()).toBe("");

    const bigJson = join(repo, "big.json");
    writeFileSync(bigJson, "x".repeat(20_000));
    const denyRead = await hook(pre("read_file", { Path: bigJson }));
    expect(JSON.parse(denyRead.stdout).decision).toBe("deny");

    const partialRead = await hook(pre("read_file", { Path: bigJson, StartLine: 1, EndLine: 50 }));
    expect(partialRead.stdout.trim()).toBe("");
  });
});
