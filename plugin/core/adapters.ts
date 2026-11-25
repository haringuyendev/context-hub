import { createHash } from "node:crypto";
import { isAbsolute } from "node:path";
import { globTerm, regexTerm, searchTerm } from "./events/search.ts";
import { BATCH_TOOL, EXEC_TOOL, type ExecCall } from "./sandbox-policy.ts";
import { lastAssistantText } from "./session-log.ts";
import { responseText } from "./tool-text.ts";

export type CanonicalEvent = "session_start" | "prompt" | "tool" | "tool_pre" | "stop" | "session_end";
/** `line`/`end_line` only for an agent whose tool event says where the edit landed (1-based, the new file). */
export type ToolTouch = { kind: "read" | "edit"; path: string; line?: number; end_line?: number };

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
  /** What the agent expects on stdout to refuse a tool call for `reason` (the model sees the reason); absent when the agent has no such channel. */
  deny?(reason: string): string;
  /** Normalises a PreToolUse input into the Bash/Read shape `decidePre` expects; absent when the agent already uses Claude Code's shape. */
  preTool?(input: any): { tool: string; input: unknown } | null;
  /** Formats the replacement `hub_exec` call shown in a PreToolUse denial; absent when the agent calls `EXEC_TOOL` directly. */
  execCall?: ExecCall;
  /** The tool event's stdout (`context`, or null) with the tool's output replaced by `output`; absent when the agent cannot replace outputs. */
  withOutput?(context: string | null, output: string): string;
  /** What the agent expects on stdout to keep going for `reason`. */
  block(reason: string): string;
  /**
   * For agents whose stop hook says by its own fields that this stop follows a forced continuation; when absent the
   * stop hook reads `stop_hook_active`.
   */
  stopContinued?(input: any): boolean;
  /** The shell command a tool event ran, with its exit code when the event carries one (after the command ran); null for any other event. */
  command?(input: any): { command: string; exit_code?: number } | null;
  /** The text a failed shell command printed (its error output), for the error line; null for any other event. Never stored. */
  errorText?(input: any): string | null;
  /** The name a search the agent ran itself looks for (shell grep/rg/find, or a search tool); null for any other event. */
  search?(input: any): string | null;
  /** The agent's last answer of the turn, at Stop (from the event or its transcript); null when the agent gives none. */
  conclusion?(input: any): string | null;
  /** The summary (or, failing that, the instructions) of a context compaction; null for any other event. */
  compaction?(input: any): string | null;
  /** True when a session-start event is the start that follows a context compaction; absent for an agent whose payload does not say. */
  compacted?(input: any): boolean;
  /** False for an agent whose tool hook has no way to hand context to the model: the tool event then only records. */
  toolContext?: boolean;
};

const EVENTS: Record<string, CanonicalEvent> = {
  SessionStart: "session_start",
  UserPromptSubmit: "prompt",
  PostToolUse: "tool",
  PostToolUseFailure: "tool", // a failed shell command: no file touch, but the error may have a known fix
  Stop: "stop",
  SessionEnd: "session_end",
};
// only Claude Code gets PreToolUse as its own event (the sandbox refusal); Codex keeps its own mapping below
const CLAUDE_EVENTS: Record<string, CanonicalEvent> = { ...EVENTS, PreToolUse: "tool_pre" };
const CONTEXT_EVENT: Partial<Record<CanonicalEvent, string>> = {
  session_start: "SessionStart",
  prompt: "UserPromptSubmit",
  tool: "PostToolUse",
};
const TOOLS: Record<string, "read" | "edit"> = { Read: "read", Edit: "edit", Write: "edit" };

const text = (v: unknown): string => (typeof v === "string" ? v : "");
/** The JSON object a local tool answered with (its `tool_response` text); null when the reply is not one. */
function replyJson(response: unknown): any {
  try {
    const v = JSON.parse(responseText(response));
    return v && typeof v === "object" ? v : null;
  } catch { return null; }
}
/** The first and last new-file line that a Claude Code `structuredPatch` (unified hunks) added or removed; null without hunks. */
function changedRange(patch: unknown): { line: number; end_line: number } | null {
  if (!Array.isArray(patch)) return null;
  let lo = Infinity;
  let hi = 0;
  for (const h of patch) {
    let n = Number(h?.newStart);
    if (!Number.isInteger(n) || !Array.isArray(h?.lines)) continue;
    for (const l of h.lines) {
      const c = typeof l === "string" ? l[0] : "";
      if (c === "+") { lo = Math.min(lo, n); hi = Math.max(hi, n); n++; }
      else if (c === "-") { lo = Math.min(lo, n); hi = Math.max(hi, n); } // a removal sits at the line that took its place
      else n++;
    }
  }
  return hi > 0 ? { line: lo, end_line: hi } : null;
}

/** `Exit code: N` (Codex's shell output, Claude Code's failure text) as a number. */
const exitCodeIn = (v: unknown): number | undefined => {
  const m = typeof v === "string" ? /Exit code:?\s*(-?\d+)/i.exec(v) : null;
  return m ? Number(m[1]) : undefined;
};

/** Claude Code's `last_assistant_message`, else the end of the transcript file. */
const finalAnswer = (input: any): string | null => text(input?.last_assistant_message) || lastAssistantText(text(input?.transcript_path)) || null;

const compactionText = (input: any): string | null => {
  const name = text(input?.hook_event_name);
  if (name !== "PreCompact" && name !== "PostCompact") return null;
  return text(input?.compact_summary) || text(input?.summary) || text(input?.custom_instructions) || (text(input?.trigger) ? `compaction: ${text(input.trigger)}` : null);
};

const compactedStart = (input: any): boolean => text(input?.hook_event_name) === "SessionStart" && text(input?.source) === "compact";

const own = <T>(table: Record<string, T>, key: string): T | undefined => (Object.hasOwn(table, key) ? table[key] : undefined);

// Output shapes verified in docs/hook-contract.md.
const claudeCode: AgentAdapter = {
  id: "claude-code",
  eventOf: (input) => own(CLAUDE_EVENTS, text(input?.hook_event_name)) ?? null,
  sessionId: (input) => text(input?.session_id),
  cwd: (input) => text(input?.cwd),
  prompt: (input) => text(input?.prompt),
  tool(input) {
    if (text(input?.hook_event_name) === "PostToolUseFailure") return null; // a failed tool changed nothing
    const kind = own(TOOLS, text(input?.tool_name));
    const path = text(input?.tool_input?.file_path);
    if (!kind || !path) return null;
    const range = kind === "edit" ? changedRange(input?.tool_response?.structuredPatch) : null;
    return range ? { kind, path, ...range } : { kind, path };
  },
  command(input) {
    const name = text(input?.hook_event_name);
    // the sandbox runs count as commands, but the journal never keeps their code: a label (`hub_exec shell #<id>`, `hub_batch: <labels>`) and the exit code from the reply
    if (text(input?.tool_name) === EXEC_TOOL && name === "PostToolUse") {
      if (text(input?.tool_input?.language) !== "shell" || !text(input?.tool_input?.code)) return null;
      const reply = replyJson(input?.tool_response);
      const id = text(reply?.id);
      // a short fingerprint of the code keeps different scripts apart as open-error keys; the code itself is never kept
      const fp = createHash("sha256").update(text(input.tool_input.code)).digest("hex").slice(0, 8);
      const label = `hub_exec shell [${fp}]${id ? ` #${id}` : ""}`;
      return Number.isInteger(reply?.exit_code) ? { command: label, exit_code: reply.exit_code } : { command: label };
    }
    if (text(input?.tool_name) === BATCH_TOOL && name === "PostToolUse") {
      const labels = Array.isArray(input?.tool_input?.commands) ? input.tool_input.commands.map((c: any) => text(c?.label).trim()).filter(Boolean) : [];
      if (labels.length === 0) return null;
      const command = `hub_batch: ${labels.join(", ")}`;
      const rows: any[] = Array.isArray(replyJson(input?.tool_response)?.commands) ? replyJson(input?.tool_response).commands : [];
      if (rows.length === 0 || !rows.every((r) => Number.isInteger(r?.exit_code))) return { command };
      return { command, exit_code: rows.find((r) => r.exit_code !== 0)?.exit_code ?? 0 };
    }
    if (text(input?.tool_name) !== "Bash" || (name !== "PostToolUse" && name !== "PostToolUseFailure")) return null;
    const command = text(input?.tool_input?.command);
    if (!command) return null;
    const r = input?.tool_response;
    const code = [r?.exit_code, r?.exitCode].find((c) => Number.isInteger(c)) ?? exitCodeIn(input?.error) ?? exitCodeIn(r);
    // PostToolUse runs only when the command succeeded; a failure arrives as PostToolUseFailure (its text may omit the code: still
    // non-zero, except an interrupt, which has no exit code)
    if (code !== undefined) return { command, exit_code: code };
    if (name === "PostToolUse") return { command, exit_code: 0 };
    return input?.is_interrupt === true ? { command } : { command, exit_code: 1 };
  },
  errorText(input) {
    if (text(input?.hook_event_name) !== "PostToolUseFailure" || text(input?.tool_name) !== "Bash" || input?.is_interrupt === true) return null;
    return text(input?.error) || text(input?.tool_response?.stderr) || null;
  },
  search(input) {
    if (text(input?.hook_event_name) !== "PostToolUse") return null;
    const name = text(input?.tool_name);
    if (name === "Bash") return searchTerm(text(input?.tool_input?.command));
    if (name === "Grep") return regexTerm(text(input?.tool_input?.pattern));
    if (name === "Glob") return globTerm(text(input?.tool_input?.pattern));
    return null;
  },
  conclusion: finalAnswer,
  compaction: compactionText,
  compacted: compactedStart,
  context(event, body, input) {
    const hookEventName = event === "tool" && text(input?.hook_event_name) === "PostToolUseFailure" ? "PostToolUseFailure" : CONTEXT_EVENT[event];
    return hookEventName ? JSON.stringify({ hookSpecificOutput: { hookEventName, additionalContext: body } }) : "";
  },
  block: (reason) => JSON.stringify({ decision: "block", reason }),
  deny: (reason) => JSON.stringify({ hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: "deny", permissionDecisionReason: reason } }),
  // only an MCP tool's output can be replaced (docs/hook-contract.md row 11)
  withOutput(context, output) {
    let body: any;
    try { body = context ? JSON.parse(context) : null; } catch { body = null; } // an unreadable context is dropped, the replacement still goes out
    if (!body?.hookSpecificOutput) body = { hookSpecificOutput: { hookEventName: "PostToolUse" } };
    body.hookSpecificOutput.updatedMCPToolOutput = output;
    return JSON.stringify(body);
  },
};

// Codex CLI (docs/hook-contract.md, "Codex CLI"): same event names and output shapes as Claude Code, but no read
// tool and one `apply_patch` event can touch several files. A shell `apply_patch <<EOF` heredoc only fires PreToolUse.
const CODEX_EVENTS: Record<string, CanonicalEvent> = { ...EVENTS, PreToolUse: "tool" };
const PATCH_FILE = /^\*\*\* (?:Add File|Update File|Delete File|Move to): (.+)$/;
const SHELL_PATCH = /^\s*apply_patch\s*<<-?\s*(['"]?)([A-Za-z_][A-Za-z0-9_]*)\1[^\n]*\n/;

/**
 * The patch text of an `apply_patch` call (an edit), or of a shell command running one through a heredoc, read up to
 * the heredoc's terminator line. The heredoc is seen before it runs and may be refused, so its files count as touched
 * (`read`), not edited: a patch that did run reaches the note through git's dirty-file comparison.
 */
function codexPatch(input: any): { patch: string; kind: ToolTouch["kind"] } {
  const name = text(input?.tool_name);
  const command = text(input?.tool_input?.command);
  if (name === "apply_patch") return { patch: command, kind: "edit" };
  const head = name === "Bash" ? SHELL_PATCH.exec(command) : null;
  if (!head) return { patch: "", kind: "read" };
  const body = command.slice(head[0].length).split("\n");
  const end = body.findIndex((l) => l.replace(/\r$/, "").trim() === head[2]);
  return { patch: (end < 0 ? body : body.slice(0, end)).join("\n"), kind: "read" };
}

const codex: AgentAdapter = {
  id: "codex",
  eventOf(input) {
    const event = own(CODEX_EVENTS, text(input?.hook_event_name)) ?? null;
    // PreToolUse only for the shell heredoc: the apply_patch tool itself is seen on PostToolUse
    if (text(input?.hook_event_name) === "PreToolUse" && !(text(input?.tool_name) === "Bash" && codexPatch(input).patch)) return null;
    // the shell is on PostToolUse for its command record only; its heredoc patch was already seen on PreToolUse
    if (text(input?.hook_event_name) === "PostToolUse" && text(input?.tool_name) === "Bash") return codex.search!(input) ? "tool" : null;
    return event;
  },
  sessionId: claudeCode.sessionId,
  cwd: claudeCode.cwd,
  prompt: claudeCode.prompt,
  tools(input) {
    const touches: ToolTouch[] = [];
    const { patch, kind } = codexPatch(input);
    for (const line of patch.split("\n")) {
      const path = PATCH_FILE.exec(line.replace(/\r$/, ""))?.[1]?.trim();
      if (path && !touches.some((t) => t.path === path)) touches.push({ kind, path }); // a delete is an edit too
    }
    return touches;
  },
  tool(input) { return codex.tools!(input)[0] ?? null; },
  command(input) {
    if (text(input?.hook_event_name) !== "PostToolUse" || text(input?.tool_name) !== "Bash") return null;
    const command = text(input?.tool_input?.command);
    if (!command) return null;
    const code = exitCodeIn(input?.tool_response);
    return { command, ...(code !== undefined ? { exit_code: code } : {}) };
  },
  errorText(input) {
    if (text(input?.hook_event_name) !== "PostToolUse" || text(input?.tool_name) !== "Bash") return null;
    const r = input?.tool_response;
    return (typeof r === "string" ? r : text(r?.stderr) || text(r?.output)) || null;
  },
  search(input) {
    if (text(input?.hook_event_name) !== "PostToolUse" || text(input?.tool_name) !== "Bash") return null;
    return searchTerm(text(input?.tool_input?.command));
  },
  conclusion: finalAnswer,
  compaction: compactionText,
  compacted: compactedStart,
  context(event, body, input) {
    const hookEventName = event === "tool" && text(input?.hook_event_name) === "PreToolUse" ? "PreToolUse" : CONTEXT_EVENT[event];
    return hookEventName ? JSON.stringify({ hookSpecificOutput: { hookEventName, additionalContext: body } }) : "";
  },
  block: claudeCode.block,
};

// Antigravity CLI `agy` (docs/hook-contract.md, "Hợp đồng hook Antigravity CLI"): camelCase fields, no prompt or
// session-end hook (the first `PreInvocation` of a user message stands for the prompt), and tool hooks cannot add context.
// File hints and edits come from the three file tools whose `Path` was seen in a hook input; `run_command` only gives a command record.
const AGY_TOOLS: Record<string, "read" | "edit"> = { read_file: "read", edit_file: "edit", write_file: "edit" };

const antigravity: AgentAdapter = {
  id: "antigravity",
  eventOf(input) {
    switch (text(input?.hookEventName)) {
      case "SessionStart": return "session_start";
      case "PreInvocation": return input?.invocationNum === 0 ? "prompt" : null;
      case "PreToolUse": return "tool_pre";
      case "PostToolUse": return antigravity.tool(input) ? "tool" : null;
      case "Stop": return "stop";
      default: return null;
    }
  },
  sessionId: (input) => text(input?.conversationId),
  cwd: (input) => text(input?.cwd) || text(Array.isArray(input?.workspacePaths) ? input.workspacePaths[0] : ""),
  prompt: (input) => text(input?.lastUserInput),
  tool(input) {
    if (input?.error) return null; // a failed tool changed nothing; `error` is "" when it worked
    const kind = own(AGY_TOOLS, text(input?.toolCall?.name));
    const path = text(input?.toolCall?.args?.Path);
    return kind && isAbsolute(path) ? { kind, path } : null;
  },
  command(input) {
    if (text(input?.hookEventName) !== "PostToolUse" || input?.error || text(input?.toolCall?.name) !== "run_command") return null;
    const command = text(input?.toolCall?.args?.CommandLine);
    return command ? { command } : null; // the hook input has no exit code
  },
  search(input) { // recognised for completeness; with no tool context the hook adds nothing
    if (text(input?.hookEventName) !== "PostToolUse" || input?.error || text(input?.toolCall?.name) !== "run_command") return null;
    return searchTerm(text(input?.toolCall?.args?.CommandLine));
  },
  conclusion: () => null, // Stop carries no answer, and the transcript format is not in the hook contract
  compaction: () => null,
  context(event, body) {
    return event === "session_start" || event === "prompt" ? JSON.stringify({ injectSteps: [{ systemMessage: { systemMessage: body } }] }) : "";
  },
  block: (reason) => JSON.stringify({ decision: "continue", reason }),
  deny: (reason) => JSON.stringify({ decision: "deny", reason }),
  preTool(input) {
    const name = text(input?.toolCall?.name);
    const args = input?.toolCall?.args;
    if (name === "run_command") return { tool: "Bash", input: { command: text(args?.CommandLine) } };
    if (name === "read_file") {
      return {
        tool: "Read",
        input: { file_path: text(args?.Path), offset: args?.StartLine ?? args?.ByteOffset ?? null, limit: args?.EndLine ?? null },
      };
    }
    return null;
  },
  execCall: (args) => `call_mcp_tool(${JSON.stringify({ ServerName: "ctxhub_context-hub", ToolName: "hub_exec", Arguments: args })})`,
  stopContinued: (input) => typeof input?.executionNum === "number" && input.executionNum > 0,
  toolContext: false,
};

export const ADAPTERS: Record<string, AgentAdapter> = { "claude-code": claudeCode, codex, antigravity };
