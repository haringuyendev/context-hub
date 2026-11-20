import { describe, expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { ADAPTERS } from "../plugin/core/adapters";

const claude = ADAPTERS["claude-code"]!;

describe("adapters", () => {
  test("adapter table has claude-code only, and core/events import no Claude event or tool names", () => {
    expect(Object.keys(ADAPTERS)).toEqual(["claude-code", "codex", "antigravity"]);
    expect(claude.id).toBe("claude-code");
    const dir = resolve(import.meta.dir, "..", "plugin", "core", "events");
    const files = readdirSync(dir).filter((f) => f.endsWith(".ts"));
    expect(files.length).toBeGreaterThanOrEqual(2);
    for (const f of files) {
      const src = readFileSync(join(dir, f), "utf8");
      // whole words: the handler is named onSessionStart, which is not the Claude event
      for (const banned of [/\bSessionStart\b/, /\bUserPromptSubmit\b/, /\bPostToolUse\b/, /"Read"/, /"Edit"/]) {
        expect({ file: f, has: banned.test(src) ? String(banned) : null }).toEqual({ file: f, has: null });
      }
    }
  });

  test("maps Claude Code hook names to canonical events", () => {
    const of = (name: string) => claude.eventOf({ hook_event_name: name });
    expect(of("SessionStart")).toBe("session_start");
    expect(of("UserPromptSubmit")).toBe("prompt");
    expect(of("PostToolUse")).toBe("tool");
    expect(of("Stop")).toBe("stop");
    expect(of("SessionEnd")).toBe("session_end");
    expect(of("Notification")).toBeNull();
    expect(claude.eventOf(null)).toBeNull();
    expect(claude.eventOf({})).toBeNull();
  });

  test("reads session, cwd, prompt and tool from the hook input", () => {
    expect(claude.sessionId({ session_id: "abc" })).toBe("abc");
    expect(claude.sessionId({})).toBe("");
    expect(claude.cwd({ cwd: "/x" })).toBe("/x");
    expect(claude.cwd({})).toBe("");
    expect(claude.prompt({ prompt: "hi" })).toBe("hi");
    expect(claude.prompt({})).toBe("");
    expect(claude.tool({ tool_name: "Read", tool_input: { file_path: "/r/a.cs" } })).toEqual({ kind: "read", path: "/r/a.cs" });
    expect(claude.tool({ tool_name: "Edit", tool_input: { file_path: "/r/a.cs" } })).toEqual({ kind: "edit", path: "/r/a.cs" });
    expect(claude.tool({ tool_name: "Write", tool_input: { file_path: "/r/b.cs" } })).toEqual({ kind: "edit", path: "/r/b.cs" });
    expect(claude.tool({ tool_name: "ToolSearch", tool_input: {} })).toBeNull();
    expect(claude.tool({ tool_name: "Read", tool_input: {} })).toBeNull();
  });

  test("context and block use the shapes Task 1 verified", () => {
    expect(JSON.parse(claude.context("session_start", "x"))).toEqual({ hookSpecificOutput: { hookEventName: "SessionStart", additionalContext: "x" } });
    expect(JSON.parse(claude.context("prompt", "y"))).toEqual({ hookSpecificOutput: { hookEventName: "UserPromptSubmit", additionalContext: "y" } });
    expect(JSON.parse(claude.context("tool", "z"))).toEqual({ hookSpecificOutput: { hookEventName: "PostToolUse", additionalContext: "z" } });
    expect(JSON.parse(claude.block("vì sao"))).toEqual({ decision: "block", reason: "vì sao" });
  });
});
