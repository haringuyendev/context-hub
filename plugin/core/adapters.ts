export type CanonicalEvent = "session_start" | "prompt" | "tool" | "stop" | "session_end";
export type ToolTouch = { kind: "read" | "edit"; path: string };

/** Everything that knows one agent's hook vocabulary; the handlers in `events/` see only canonical events. */
export type AgentAdapter = {
  id: string;
  eventOf(input: any): CanonicalEvent | null;
  sessionId(input: any): string;
  cwd(input: any): string;
  prompt(input: any): string;
  tool(input: any): ToolTouch | null;
  /** For agents whose one tool event can touch several files; when absent, `tool` is the only source. */
  tools?(input: any): ToolTouch[];
  /**
   * What the agent expects on stdout to receive `text` as extra context; "" when the event has no such channel.
   * `input`, when given, is the hook input, for agents whose tool context depends on which hook fired.
   */
  context(event: CanonicalEvent, text: string, input?: any): string;
  /** What the agent expects on stdout to keep going for `reason`. */
  block(reason: string): string;
};

const EVENTS: Record<string, CanonicalEvent> = {
  SessionStart: "session_start",
  UserPromptSubmit: "prompt",
  PostToolUse: "tool",
  Stop: "stop",
  SessionEnd: "session_end",
};
const CONTEXT_EVENT: Partial<Record<CanonicalEvent, string>> = {
  session_start: "SessionStart",
  prompt: "UserPromptSubmit",
  tool: "PostToolUse",
};
const TOOLS: Record<string, "read" | "edit"> = { Read: "read", Edit: "edit", Write: "edit" };

const text = (v: unknown): string => (typeof v === "string" ? v : "");
const own = <T>(table: Record<string, T>, key: string): T | undefined => (Object.hasOwn(table, key) ? table[key] : undefined);

// Output shapes verified in docs/hook-contract.md.
const claudeCode: AgentAdapter = {
  id: "claude-code",
  eventOf: (input) => own(EVENTS, text(input?.hook_event_name)) ?? null,
  sessionId: (input) => text(input?.session_id),
  cwd: (input) => text(input?.cwd),
  prompt: (input) => text(input?.prompt),
  tool(input) {
    const kind = own(TOOLS, text(input?.tool_name));
    const path = text(input?.tool_input?.file_path);
    return kind && path ? { kind, path } : null;
  },
  context(event, body) {
    const hookEventName = CONTEXT_EVENT[event];
    return hookEventName ? JSON.stringify({ hookSpecificOutput: { hookEventName, additionalContext: body } }) : "";
  },
  block: (reason) => JSON.stringify({ decision: "block", reason }),
};

// Codex CLI (docs/hook-contract.md, "Codex CLI"): same event names and output shapes as Claude Code, but no read
// tool and one `apply_patch` event can touch several files. A shell `apply_patch <<EOF` heredoc only fires PreToolUse.
const CODEX_EVENTS: Record<string, CanonicalEvent> = { ...EVENTS, PreToolUse: "tool" };
const PATCH_FILE = /^\*\*\* (?:Add File|Update File|Delete File|Move to): (.+)$/;
const SHELL_PATCH = /^\s*apply_patch\s*<</;

/** The patch text of an `apply_patch` call, or of a shell command running one through a heredoc; "" otherwise. */
function codexPatch(input: any): string {
  const name = text(input?.tool_name);
  const command = text(input?.tool_input?.command);
  if (name === "apply_patch") return command;
  if (name === "Bash" && SHELL_PATCH.test(command)) return command;
  return "";
}

const codex: AgentAdapter = {
  id: "codex",
  eventOf(input) {
    const event = own(CODEX_EVENTS, text(input?.hook_event_name)) ?? null;
    // PreToolUse only for the shell heredoc: the apply_patch tool itself is seen on PostToolUse
    if (text(input?.hook_event_name) === "PreToolUse" && !(text(input?.tool_name) === "Bash" && codexPatch(input))) return null;
    return event;
  },
  sessionId: claudeCode.sessionId,
  cwd: claudeCode.cwd,
  prompt: claudeCode.prompt,
  tools(input) {
    const touches: ToolTouch[] = [];
    for (const line of codexPatch(input).split("\n")) {
      const path = PATCH_FILE.exec(line.replace(/\r$/, ""))?.[1]?.trim();
      if (path && !touches.some((t) => t.path === path)) touches.push({ kind: "edit", path }); // a delete is an edit too
    }
    return touches;
  },
  tool(input) { return codex.tools!(input)[0] ?? null; },
  context(event, body, input) {
    const hookEventName = event === "tool" && text(input?.hook_event_name) === "PreToolUse" ? "PreToolUse" : CONTEXT_EVENT[event];
    return hookEventName ? JSON.stringify({ hookSpecificOutput: { hookEventName, additionalContext: body } }) : "";
  },
  block: claudeCode.block,
};

export const ADAPTERS: Record<string, AgentAdapter> = { "claude-code": claudeCode, codex };
