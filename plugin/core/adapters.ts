export type CanonicalEvent = "session_start" | "prompt" | "tool" | "stop" | "session_end";

/** Everything that knows one agent's hook vocabulary; the handlers in `events/` see only canonical events. */
export type AgentAdapter = {
  id: string;
  eventOf(input: any): CanonicalEvent | null;
  sessionId(input: any): string;
  cwd(input: any): string;
  prompt(input: any): string;
  tool(input: any): { kind: "read" | "edit"; path: string } | null;
  /** What the agent expects on stdout to receive `text` as extra context; "" when the event has no such channel. */
  context(event: CanonicalEvent, text: string): string;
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

export const ADAPTERS: Record<string, AgentAdapter> = { "claude-code": claudeCode };
