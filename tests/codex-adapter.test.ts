import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { ADAPTERS } from "../plugin/core/adapters";
import { installCodex, uninstallCodex, type AppServer, type HookInfo } from "../codex/install";
import { contextOf, FEATURE, startHarness, type Harness } from "./plugin-hook-harness";

const ROOT = resolve(import.meta.dir, "..");
const HOOK = join(ROOT, "plugin", "hooks", "hook.ts");
const STOP = join(ROOT, "plugin", "hooks", "stop.ts");
const codex = ADAPTERS["codex"]!;

let h: Harness;
// the real install_dir, as in the stop tests: a written note is read through the engine's secret scan
beforeEach(async () => { h = await startHarness(); });
afterEach(() => h.stop());

/** Runs a hook script with `--agent codex` the way the installed `hooks.json` does. */
async function run(script: string, input: unknown, raw?: string) {
  const env: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: h.configDir, CTXHUB_WORKDIR: h.workdir };
  delete env.CTXHUB_TOKEN;
  const started = performance.now();
  const proc = Bun.spawn([process.execPath, script, "--agent", "codex"], {
    env: env as Record<string, string>, stdout: "pipe", stderr: "pipe", stdin: new TextEncoder().encode(raw ?? JSON.stringify(input)),
  });
  const [stdout, code] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
  return { stdout, code, ms: performance.now() - started };
}
const hook = (input: unknown, raw?: string) => run(HOOK, input, raw);
const stop = (input: unknown) => run(STOP, input);

// Field sets exactly as docs/hook-contract.md records them for Codex CLI 0.169.0 (values made up).
const base = (cwd: string, sessionId = "c0dex-0001") =>
  ({ session_id: sessionId, transcript_path: null, cwd, model: "gpt-6.1-sol", permission_mode: "bypassPermissions" });
const sessionStart = (cwd: string, sessionId?: string) => ({ ...base(cwd, sessionId), hook_event_name: "SessionStart", source: "startup" });
const prompt = (cwd: string, text: string) => ({ ...base(cwd), turn_id: "t1", hook_event_name: "UserPromptSubmit", prompt: text });
const postTool = (cwd: string, tool_name: string, tool_input: unknown, sessionId?: string) =>
  ({ ...base(cwd, sessionId), turn_id: "t1", hook_event_name: "PostToolUse", tool_name, tool_input, tool_use_id: "call_1", tool_response: "Exit code: 0" });
const preTool = (cwd: string, tool_name: string, tool_input: unknown) =>
  ({ ...base(cwd), turn_id: "t1", hook_event_name: "PreToolUse", tool_name, tool_input, tool_use_id: "call_2" });
const stopEvent = (cwd: string, active = false) =>
  ({ ...base(cwd), turn_id: "t1", hook_event_name: "Stop", stop_hook_active: active, last_assistant_message: "FAKE" });
const sessionEnd = (cwd: string) => {
  const { model: _m, permission_mode: _p, ...rest } = base(cwd);
  return { ...rest, hook_event_name: "SessionEnd", reason: "other" };
};
const patch = (...lines: string[]) => ({ command: ["*** Begin Patch", ...lines, "*** End Patch", ""].join("\n") });

const journalOf = (sessionId = "c0dex-0001") => JSON.parse(readFileSync(join(h.workdir, "sessions", `${sessionId}.json`), "utf8"));
const hookEventOf = (stdout: string) => JSON.parse(stdout).hookSpecificOutput.hookEventName as string;
const notedFile = (file: string) => h.noteInput(1, {
  refs: { files: [file], symbols: [], features: [], tickets: [] },
  sections: { doing: "đang làm", done: "", decisions: "Giữ chữ ký hàm cũ", abandoned: "", pointers: "", next: "" },
});
const TITLES = ["Đang làm dở", "Đã xong", "Quyết định và lý do", "Đã thử rồi bỏ", "Chỗ cần biết", "Bước tiếp theo"];
const noteText = (doing: string) => TITLES.map((t) => `## ${t}\n${t === "Đang làm dở" ? doing : ""}\n`).join("\n");
async function waitFor<T>(read: () => Promise<T[]>, ms = 4000): Promise<T[]> {
  const end = Date.now() + ms;
  while (Date.now() < end) {
    const n = await read();
    if (n.length > 0) return n;
    await Bun.sleep(50);
  }
  return read();
}
const notes = async () => (await h.state()).notes as any[];

describe("codex adapter", () => {
  test("maps the Codex events the contract confirmed and nothing else", () => {
    expect(codex.id).toBe("codex");
    const of = (input: object) => codex.eventOf(input);
    expect(of({ hook_event_name: "SessionStart" })).toBe("session_start");
    expect(of({ hook_event_name: "UserPromptSubmit" })).toBe("prompt");
    expect(of({ hook_event_name: "PostToolUse", tool_name: "apply_patch" })).toBe("tool");
    expect(of({ hook_event_name: "Stop" })).toBe("stop");
    expect(of({ hook_event_name: "SessionEnd" })).toBe("session_end");
    expect(of({ hook_event_name: "PreToolUse", tool_name: "Bash", tool_input: { command: "cat notes.txt" } })).toBeNull();
    expect(of({ hook_event_name: "PreToolUse", tool_name: "Bash", tool_input: { command: "apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: x\n+x\n*** End Patch\nEOF" } })).toBe("tool");
    expect(of({ hook_event_name: "PreModelRequest" })).toBeNull();
    expect(of({})).toBeNull();
    expect(codex.eventOf(null)).toBeNull();
  });

  test("reads every path of a patch: add, update, delete and both sides of a move", () => {
    const input = { tool_name: "apply_patch", tool_input: patch(
      "*** Update File: notes.txt", "@@", "-a", "+b",
      "*** Add File: sub/new.txt", "+hello",
      "*** Delete File: b.txt",
      "*** Update File: old.txt", "*** Move to: moved.txt", "@@", "-x", "+y",
      "*** Update File: /abs/repo/c.txt", "@@", "-c", "+d",
    ) };
    expect(codex.tools!(input)).toEqual([
      { kind: "edit", path: "notes.txt" }, { kind: "edit", path: "sub/new.txt" }, { kind: "edit", path: "b.txt" },
      { kind: "edit", path: "old.txt" }, { kind: "edit", path: "moved.txt" }, { kind: "edit", path: "/abs/repo/c.txt" },
    ]);
    expect(codex.tool(input)).toEqual({ kind: "edit", path: "notes.txt" });
    // reads cannot be recognised, shell edits other than an apply_patch heredoc neither
    expect(codex.tools!({ tool_name: "Bash", tool_input: { command: "cat notes.txt" } })).toEqual([]);
    expect(codex.tools!({ tool_name: "Bash", tool_input: { command: "sed -i s/a/b/ notes.txt" } })).toEqual([]);
    expect(codex.tools!({ tool_name: "mcp__ctxhub__hub_state", tool_input: { text: "hi" } })).toEqual([]);
    expect(codex.tools!({ tool_name: "apply_patch", tool_input: {} })).toEqual([]);
    expect(codex.tools!({ tool_name: "apply_patch", tool_input: { command: "not a patch" } })).toEqual([]);
    expect(codex.tool({ tool_name: "apply_patch" })).toBeNull();
  });

  test("context and block use Codex's shapes", () => {
    expect(JSON.parse(codex.context("session_start", "x"))).toEqual({ hookSpecificOutput: { hookEventName: "SessionStart", additionalContext: "x" } });
    expect(JSON.parse(codex.context("prompt", "y"))).toEqual({ hookSpecificOutput: { hookEventName: "UserPromptSubmit", additionalContext: "y" } });
    expect(JSON.parse(codex.context("tool", "z"))).toEqual({ hookSpecificOutput: { hookEventName: "PostToolUse", additionalContext: "z" } });
    expect(JSON.parse(codex.context("tool", "z", { hook_event_name: "PreToolUse" }))).toEqual({ hookSpecificOutput: { hookEventName: "PreToolUse", additionalContext: "z" } });
    expect(codex.context("stop", "w")).toBe("");
    expect(JSON.parse(codex.block("vì sao"))).toEqual({ decision: "block", reason: "vì sao" });
  });

  test("core/events still contain no agent event or tool names", () => {
    const dir = resolve(ROOT, "plugin", "core", "events");
    const files = readdirSync(dir).filter((f) => f.endsWith(".ts"));
    expect(files.length).toBeGreaterThanOrEqual(2);
    const banned = [
      /\bSessionStart\b/, /\bUserPromptSubmit\b/, /\bPostToolUse\b/, /"Read"/, /"Edit"/, // Claude Code
      /\bPreToolUse\b/, /\bSessionEnd\b/, /\bapply_patch\b/, /"Bash"/, /\*\*\* (Add|Update|Delete) File/, /\*\*\* Move to/, // Codex
    ];
    for (const f of files) {
      const src = readFileSync(join(dir, f), "utf8");
      for (const b of banned) expect({ file: f, has: b.test(src) ? String(b) : null }).toEqual({ file: f, has: null });
    }
  });
});

describe("codex hooks", () => {
  test("SessionStart: the state block, with a note Claude Code wrote, in Codex's shape", async () => {
    await h.postNote(h.noteInput(1, { agent: "claude-code" }));
    const root = h.makeRepo();
    const r = await hook(sessionStart(root));
    expect(r.code).toBe(0);
    expect(hookEventOf(r.stdout)).toBe("SessionStart");
    expect(contextOf(r.stdout)).toContain("Đang làm dở số 1");
  });

  test("UserPromptSubmit: recall in Codex's shape", async () => {
    await h.postNote(h.noteInput(1, { refs: { files: ["F1.cs"], symbols: [], features: [FEATURE], tickets: [] } }));
    const root = h.makeRepo();
    const r = await hook(prompt(root, `Sửa tiếp ${FEATURE} giúp tôi`));
    expect(r.code).toBe(0);
    expect(hookEventOf(r.stdout)).toBe("UserPromptSubmit");
    expect(contextOf(r.stdout)).toContain("Đang làm dở số 1");
  });

  test("PostToolUse apply_patch: every touched path is journaled, relative and absolute", async () => {
    const root = h.makeRepo();
    const real = realpathSync(root);
    await hook(sessionStart(root));
    const r = await hook(postTool(root, "apply_patch", patch(
      "*** Update File: a.txt", "@@", "-init", "+edited",
      "*** Add File: sub/two.txt", "+second",
      "*** Delete File: gone.txt",
      "*** Update File: old.txt", "*** Move to: moved.txt", "@@", "-x", "+y",
      `*** Update File: ${real}/abs.txt`, "@@", "-c", "+d",
    )));
    expect(r.code).toBe(0);
    expect(r.stdout).toBe("");
    expect(journalOf().edited).toEqual(["a.txt", "sub/two.txt", "gone.txt", "old.txt", "moved.txt", "abs.txt"]);
  });

  test("PostToolUse apply_patch: a file with notes gets its hint once, in Codex's shape", async () => {
    await h.postNote(notedFile("a.cs"));
    const root = h.makeRepo();
    const first = await hook(postTool(root, "apply_patch", patch("*** Update File: a.cs", "@@", "-x", "+y", "*** Add File: b.cs", "+b")));
    expect(hookEventOf(first.stdout)).toBe("PostToolUse");
    expect(contextOf(first.stdout)).toContain("Giữ chữ ký hàm cũ");
    expect((await hook(postTool(root, "apply_patch", patch("*** Update File: a.cs", "@@", "-y", "+z")))).stdout).toBe("");
    expect(journalOf().edited).toEqual(["a.cs", "b.cs"]);
  });

  test("a patch over many noted files keeps its context short; the files left out get their hint next time", async () => {
    const files = ["f1.cs", "f2.cs", "f3.cs", "f4.cs", "f5.cs"];
    for (const f of files) await h.postNote(h.noteInput(1, {
      refs: { files: [f], symbols: [], features: [], tickets: [] },
      sections: { doing: "", done: "", decisions: `Quyết định về ${f}: ` + "giữ nguyên định dạng cũ vì client còn đọc. ".repeat(20), abandoned: "", pointers: "", next: "" },
    }));
    const root = h.makeRepo();
    const all = patch(...files.flatMap((f) => [`*** Add File: ${f}`, "+x"]));
    const first = await hook(postTool(root, "apply_patch", all));
    expect(Buffer.byteLength(contextOf(first.stdout)!)).toBeLessThanOrEqual(2048 + 1024 + 2);
    const hinted = journalOf().file_hinted as string[];
    expect(hinted.length).toBeLessThan(files.length);
    expect(journalOf().edited).toEqual(files);
    const second = await hook(postTool(root, "apply_patch", all));
    expect(contextOf(second.stdout)).toContain(files.find((f) => !hinted.includes(f))!);
  });

  test("a patch reaching a second repo journals each path in its own repo and shows that repo's state", async () => {
    await h.postNote(h.noteInput(2));
    const here = h.makeRepo();
    const other = realpathSync(h.makeRepo());
    await hook(sessionStart(here));
    const r = await hook(postTool(here, "apply_patch", patch("*** Update File: a.txt", "@@", "-i", "+j", `*** Add File: ${other}/x.txt`, "+x")));
    expect(r.code).toBe(0);
    expect(contextOf(r.stdout)).toContain("Đang làm dở số 2");
    expect(journalOf().edited).toEqual(["a.txt", "x.txt"]);
    // both repos share the hub's repo identity (same origin) and the same workdir in tests: one journal, both paths
  });

  test("a path outside every known repo, a plain shell command and an MCP tool leave no trace", async () => {
    const root = h.makeRepo();
    const outside = mkdtempSync(join(tmpdir(), "ctxhub-outside-"));
    try {
      expect((await hook(postTool(root, "apply_patch", patch(`*** Add File: ${outside}/x.txt`, "+x")))).stdout).toBe("");
      expect((await hook(preTool(root, "Bash", { command: "cat a.txt" }))).stdout).toBe("");
      expect((await hook(postTool(root, "Bash", { command: "cat a.txt" }))).stdout).toBe("");
      expect((await hook(postTool(root, "mcp__ctxhub__hub_state", { project: "medviet" }))).stdout).toBe("");
      expect((await hook(postTool(root, "apply_patch", {}))).stdout).toBe("");
      expect((await hook(postTool(root, "apply_patch", { command: "*** Begin Patch\ngarbage" }))).stdout).toBe("");
      expect(existsSync(join(h.workdir, "sessions", "c0dex-0001.json"))).toBe(false);
    } finally {
      rmSync(outside, { recursive: true, force: true });
    }
  });

  const heredoc = (path: string) => ({ command: `apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: ${path}\n+via shell\n*** End Patch\nEOF` });

  test("a shell patch heredoc that is refused leaves no edit in the journal, and the stop hook asks nothing for it", async () => {
    const root = h.makeRepo();
    await hook(sessionStart(root));
    const r = await hook(preTool(root, "Bash", heredoc("heredoc.txt"))); // the command never runs: no file
    expect(r).toMatchObject({ code: 0, stdout: "" });
    expect(journalOf().edited).toEqual([]);
    expect((await stop(stopEvent(root))).stdout).toBe("");
  });

  test("a shell patch heredoc that ran is in the work note through the dirty-file comparison", async () => {
    const root = h.makeRepo();
    await hook(sessionStart(root));
    await hook(preTool(root, "Bash", heredoc("heredoc.txt")));
    writeFileSync(join(root, "heredoc.txt"), "via shell\n"); // what the command does when it runs
    expect(journalOf().edited).toEqual([]);
    const ask = JSON.parse((await stop(stopEvent(root))).stdout);
    expect(ask.decision).toBe("block");
    mkdirSync(join(h.workdir, "notes"), { recursive: true });
    writeFileSync(join(h.workdir, "notes", "c0dex-0001.md"), noteText("chạy patch qua shell"));
    await stop(stopEvent(root, true));
    const all = await notes();
    expect(all).toHaveLength(1);
    expect(all[0].refs.files).toContain("heredoc.txt");
  });

  test("a shell patch heredoc marks the repo as touched", async () => {
    const root = realpathSync(h.makeRepo());
    const parent = resolve(root, "..");
    await hook({ ...preTool(parent, "Bash", heredoc(`${root}/heredoc.txt`)) });
    const index = readFileSync(join(h.configDir, "sessions", "c0dex-0001.json"), "utf8");
    expect(index).toContain(root);
  });

  test("heredoc parsing stops at the terminator line", () => {
    const input = { tool_name: "Bash", tool_input: { command: "apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: a.txt\n+a\n*** End Patch\nEOF\necho '*** Add File: x.txt'" } };
    expect(codex.tools!(input)).toEqual([{ kind: "read", path: "a.txt" }]);
    const unquoted = { tool_name: "Bash", tool_input: { command: "apply_patch << END\n*** Begin Patch\n*** Delete File: b.txt\n*** End Patch\nEND\n*** Update File: y.txt" } };
    expect(codex.tools!(unquoted)).toEqual([{ kind: "read", path: "b.txt" }]);
  });

  test("no session_id and stdin that is not JSON: exit 0, nothing printed", async () => {
    const root = h.makeRepo();
    const { session_id: _s, ...noSession } = postTool(root, "apply_patch", patch("*** Add File: n.txt", "+n"));
    expect((await hook(noSession)).code).toBe(0);
    const bad = await hook(null, "{not json");
    expect(bad).toMatchObject({ code: 0, stdout: "" });
  });

  test("Stop: asks for a note in Codex's block shape, and the note it gets carries agent codex", async () => {
    const root = h.makeRepo();
    await hook(sessionStart(root));
    await hook(postTool(root, "apply_patch", patch("*** Update File: a.txt", "@@", "-init", "+x")));
    const ask = await stop(stopEvent(root));
    expect(ask.code).toBe(0);
    const out = JSON.parse(ask.stdout);
    expect(out.decision).toBe("block");
    const pending = join(h.workdir, "notes", "c0dex-0001.md");
    expect(out.reason).toContain(pending);
    mkdirSync(join(h.workdir, "notes"), { recursive: true });
    writeFileSync(pending, noteText("Codex viết ghi chú này"));
    expect((await stop(stopEvent(root, true))).stdout).toBe("");
    const all = await notes();
    expect(all).toHaveLength(1);
    expect(all[0].agent).toBe("codex");
  });

  test("SessionEnd: exits at once and the automatic note reaches the hub", async () => {
    const root = h.makeRepo();
    await hook(sessionStart(root));
    await hook(postTool(root, "apply_patch", patch("*** Update File: a.txt", "@@", "-init", "+x")));
    const r = await hook(sessionEnd(root));
    expect(r).toMatchObject({ code: 0, stdout: "" });
    const unwritten = await waitFor(async () => ((await h.state()) as any).unwritten as any[]);
    expect(unwritten).toHaveLength(1);
    expect(unwritten[0].files).toEqual(["a.txt"]);
  });

  test("a note written through the codex adapter carries agent codex and is shown to a claude-code session", async () => {
    const root = h.makeRepo();
    await hook(sessionStart(root));
    await hook(postTool(root, "apply_patch", patch("*** Update File: a.txt", "@@", "-init", "+x")));
    await stop(stopEvent(root));
    mkdirSync(join(h.workdir, "notes"), { recursive: true });
    writeFileSync(join(h.workdir, "notes", "c0dex-0001.md"), noteText("Codex đang làm dở phần kê đơn"));
    await stop(stopEvent(root, true));
    const all = await notes();
    expect(all.map((n) => n.agent)).toEqual(["codex"]);

    const claude = await h.runHook(h.sessionStart(root, "claude-sess"));
    expect(contextOf(claude.stdout)).toContain("Codex đang làm dở phần kê đơn");
  });

  test("hub down: every codex hook exits 0 with empty stdout in under 2 s", async () => {
    const root = h.makeRepo();
    h.writeConfig("http://127.0.0.1:1");
    const runs = await Promise.all([
      hook(sessionStart(root)),
      hook(prompt(root, `Sửa tiếp ${FEATURE} giúp tôi`)),
      hook(postTool(root, "apply_patch", patch("*** Update File: a.txt", "@@", "-init", "+x"))),
      hook(preTool(root, "Bash", { command: "apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: h.txt\n+h\n*** End Patch\nEOF" })),
      stop(stopEvent(root, true)),
      hook(sessionEnd(root)),
    ]);
    for (const r of runs) {
      expect(r.code).toBe(0);
      expect(r.stdout).toBe("");
      expect(r.ms).toBeLessThan(2000);
    }
  });
});

/**
 * Stand-in for `codex app-server`: hooks/list read from `<home>/hooks.json` with the key shape Codex uses
 * (`<path>:<event>:<group>:<hook>`), and config edits applied to an in-memory table. No Codex binary runs in tests.
 */
function fakeAppServer(home: string, config: Record<string, any>): AppServer & { config: Record<string, any> } {
  const snake = (e: string) => e.replace(/([a-z])([A-Z])/g, "$1_$2").toLowerCase();
  const at = (path: string[], create: boolean) => {
    let o = config;
    for (const k of path) {
      if (o[k] === undefined) { if (!create) return undefined; o[k] = {}; }
      o = o[k];
    }
    return o;
  };
  return {
    config,
    async hooksList(): Promise<HookInfo[]> {
      const file = join(home, "hooks.json");
      if (!existsSync(file)) return [];
      const hooks = JSON.parse(readFileSync(file, "utf8")).hooks ?? {};
      const out: HookInfo[] = [];
      for (const [event, groups] of Object.entries<any[]>(hooks)) {
        groups.forEach((g, gi) => g.hooks.forEach((x: any, hi: number) => out.push({
          key: `${file}:${snake(event)}:${gi}:${hi}`, command: x.command, sourcePath: file,
          currentHash: "sha256:" + createHash("sha256").update(`${g.matcher ?? ""}|${x.command}`).digest("hex"),
          trustStatus: config.hooks?.state?.[`${file}:${snake(event)}:${gi}:${hi}`] ? "trusted" : "untrusted",
        })));
      }
      return out;
    },
    async readConfig() { return structuredClone(config); },
    async batchWrite(edits) {
      for (const e of edits) {
        const path = e.keyPath.split(".");
        const last = path.pop()!;
        const parent = at(path, true)!;
        if (e.value === null) delete parent[last];
        else if (e.mergeStrategy === "upsert" && typeof parent[last] === "object") Object.assign(parent[last], e.value);
        else parent[last] = structuredClone(e.value);
      }
    },
  };
}

describe("codex install package", () => {
  test("installing the codex package into a temp config dir keeps an existing config entry", async () => {
    const home = h.tmp("codex-home");
    const userHook = { hooks: [{ type: "command", command: "echo mine" }] };
    writeFileSync(join(home, "hooks.json"), JSON.stringify({ hooks: { Stop: [userHook] } }, null, 2));
    mkdirSync(join(home, "skills", "theirs"), { recursive: true });
    writeFileSync(join(home, "skills", "theirs", "SKILL.md"), "---\nname: theirs\n---\n");
    writeFileSync(join(home, "AGENTS.md"), "# của người dùng\n");
    const userKey = `${join(home, "hooks.json")}:stop:0:0`;
    const app = fakeAppServer(home, { model: "o-user", mcp_servers: { mine: { command: "echo" } }, hooks: { state: { [userKey]: { trusted_hash: "sha256:user" } } } });

    await installCodex(home, app);
    const afterOnce = { hooks: readFileSync(join(home, "hooks.json"), "utf8"), config: JSON.stringify(app.config) };
    await installCodex(home, app); // installing twice changes nothing
    expect(readFileSync(join(home, "hooks.json"), "utf8")).toBe(afterOnce.hooks);
    expect(JSON.stringify(app.config)).toBe(afterOnce.config);

    const hooks = JSON.parse(afterOnce.hooks).hooks;
    expect(hooks.Stop[0]).toEqual(userHook); // the user's entry is kept, first
    expect(Object.keys(hooks).sort()).toEqual(["PostToolUse", "PreToolUse", "SessionEnd", "SessionStart", "Stop", "UserPromptSubmit"]);
    const ours = (await app.hooksList()).filter((x) => x.command.includes("--agent codex"));
    expect(ours).toHaveLength(6);
    for (const x of ours) expect(app.config.hooks.state[x.key]).toEqual({ trusted_hash: x.currentHash });
    expect(hooks.Stop[1].hooks[0].command).toBe(`bun '${join(ROOT, "plugin", "hooks", "stop.ts")}' --agent codex`);
    expect(hooks.SessionEnd[0].hooks[0].timeout).toBe(3);
    expect(hooks.PostToolUse[0].matcher).toBe("apply_patch|^Bash$");
    expect(hooks.PreToolUse[0].matcher).toBe("^Bash$");

    expect(app.config.model).toBe("o-user");
    expect(app.config.mcp_servers.mine).toEqual({ command: "echo" });
    expect(app.config.mcp_servers.ctxhub).toEqual({ command: "bun", args: [join(ROOT, "plugin", "bin", "mcp-bridge.ts")], env_vars: ["CTXHUB_CONFIG_DIR"] });
    expect(app.config.hooks.state[userKey]).toEqual({ trusted_hash: "sha256:user" });
    // no token and no absolute path other than this checkout's in what Codex reads
    const written = afterOnce.hooks + afterOnce.config + readFileSync(join(home, "skills", "ctxhub", "SKILL.md"), "utf8");
    expect(written).not.toContain(h.token);
    for (const p of written.match(/\/[^\s'"]+/g) ?? []) if (p.startsWith("/Users") || p.startsWith("/home") || p.startsWith("/private") || p.startsWith("/var")) {
      expect(p.startsWith(ROOT) || p.startsWith(home) || p.startsWith(realpathSync(home))).toBe(true);
    }
    expect(readFileSync(join(home, "skills", "ctxhub", "SKILL.md"), "utf8")).not.toMatch(/\/(Users|home|private)\//);
    expect(readFileSync(join(home, "AGENTS.md"), "utf8")).toBe("# của người dùng\n");

    await uninstallCodex(home, app);
    expect(JSON.parse(readFileSync(join(home, "hooks.json"), "utf8"))).toEqual({ hooks: { Stop: [userHook] } });
    expect(app.config).toEqual({ model: "o-user", mcp_servers: { mine: { command: "echo" } }, hooks: { state: { [userKey]: { trusted_hash: "sha256:user" } } } });
    expect(existsSync(join(home, "skills", "ctxhub"))).toBe(false);
    expect(existsSync(join(home, "skills", "theirs", "SKILL.md"))).toBe(true);
  });

  test("a hook the user adds after ours keeps its trust through a reinstall and an uninstall", async () => {
    const home = h.tmp("codex-home");
    const app = fakeAppServer(home, {});
    await installCodex(home, app);
    const file = join(home, "hooks.json");
    const theirs = { hooks: [{ type: "command", command: "echo later" }] };
    const withTheirs = JSON.parse(readFileSync(file, "utf8"));
    withTheirs.hooks.Stop.push(theirs);
    writeFileSync(file, JSON.stringify(withTheirs, null, 2) + "\n");
    const theirKey = `${file}:stop:1:0`;
    const theirHash = (await app.hooksList()).find((x) => x.key === theirKey)!.currentHash;
    app.config.hooks.state[theirKey] = { trusted_hash: theirHash };
    const before = readFileSync(file, "utf8");

    await installCodex(home, app);
    expect(readFileSync(file, "utf8")).toBe(before);
    expect(app.config.hooks.state[theirKey]).toEqual({ trusted_hash: theirHash });

    await uninstallCodex(home, app);
    expect(JSON.parse(readFileSync(file, "utf8"))).toEqual({ hooks: { Stop: [theirs] } });
    expect(app.config.hooks.state).toEqual({ [`${file}:stop:0:0`]: { trusted_hash: theirHash } });
  });

  test("an MCP entry of the user's under the same name is not overwritten", async () => {
    const home = h.tmp("codex-home");
    const app = fakeAppServer(home, { mcp_servers: { ctxhub: { command: "node", args: ["their.js"] } } });
    await expect(installCodex(home, app)).rejects.toThrow(/ctxhub/);
    expect(app.config.mcp_servers.ctxhub).toEqual({ command: "node", args: ["their.js"] });
    expect(existsSync(join(home, "hooks.json"))).toBe(false);
  });

  test("uninstall with nothing installed leaves a fresh home as it was", async () => {
    const home = h.tmp("codex-home");
    const app = fakeAppServer(home, {});
    await uninstallCodex(home, app);
    expect(readdirSync(home)).toEqual([]);
    expect(app.config).toEqual({});
  });
});
