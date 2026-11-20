import { describe, expect, test } from "bun:test";
import { parseClaudeStream, parseCodexStream } from "../bench/collect";

const lines = (...events: unknown[]) => events.map((e) => JSON.stringify(e)).join("\n") + "\n";
const toolUse = (id: string, name: string, input: unknown = {}) => ({ type: "assistant", message: { content: [{ type: "tool_use", id, name, input }] } });
const toolResult = (id: string, content: string, isError = false) => ({ type: "user", message: { content: [{ type: "tool_result", tool_use_id: id, content, is_error: isError }] } });
const claudeResult = {
  type: "result", subtype: "success", is_error: false, duration_ms: 18400, num_turns: 4, total_cost_usd: 0.0753253,
  result: "Có hai API.", usage: { input_tokens: 14, cache_creation_input_tokens: 9268, cache_read_input_tokens: 135153, output_tokens: 2471 },
};

describe("parse claude stream", () => {
  test("claude cost is the reported dollars", () => {
    const stats = parseClaudeStream(lines({ type: "system", subtype: "init" }));
    expect(stats.broken).toBe(true); // no result event
    const ok = parseClaudeStream("stderr noise\n" + lines({ type: "system", subtype: "init" }, claudeResult));
    expect(ok.costKind).toBe("usd");
    expect(ok.cost).toBe(0.0753253);
    expect(ok.rounds).toBe(4);
    expect(ok.wallSeconds).toBe(18.4);
    expect(ok.inputTokens).toBe(14 + 9268);
    expect(ok.cachedTokens).toBe(135153);
    expect(ok.outputTokens).toBe(2471);
    expect(ok.answer).toBe("Có hai API.");
    expect(ok.broken).toBe(false);
    expect(ok.gitDenied).toBe(0);
  });

  test("tool calls are counted by tool name for both agents", () => {
    const claude = parseClaudeStream(lines(
      toolUse("1", "Grep"), toolUse("2", "Grep"), toolUse("3", "mcp__plugin_hub__hub_search"), toolUse("4", "Bash", { command: "ls" }),
      claudeResult,
    ));
    expect(claude.toolCalls).toEqual({ Grep: 2, mcp__plugin_hub__hub_search: 1, Bash: 1 });

    const codex = parseCodexStream(lines(
      { type: "thread.started", thread_id: "t" },
      { type: "item.started", item: { type: "command_execution", command: "ls" } },
      { type: "item.completed", item: { type: "command_execution", command: "ls" } },
      { type: "item.completed", item: { type: "command_execution", command: "git log" } },
      { type: "item.completed", item: { type: "mcp_tool_call", server: "context-hub", tool: "hub_search" } },
      { type: "item.completed", item: { type: "error", message: "warn" } },
      { type: "turn.completed", usage: { input_tokens: 10, cached_input_tokens: 4, output_tokens: 2 } },
    ));
    expect(codex.toolCalls).toEqual({ command_execution: 2, "mcp__context-hub__hub_search": 1 });
  });

  test("a denied read-only git command marks the run broken", () => {
    const readOnly = parseClaudeStream(lines(
      toolUse("1", "Bash", { command: "git log --oneline -5" }),
      toolResult("1", "[bench-guard] guard-git could not read the hook input; refusing (fail closed)", true),
      claudeResult,
    ));
    expect(readOnly.gitDenied).toBe(1);
    expect(readOnly.broken).toBe(true);

    // the guard rightly refused a write: not a misfire, the run is sound
    const write = parseClaudeStream(lines(
      toolUse("1", "Bash", { command: "git push origin main" }),
      toolResult("1", "[bench-guard] git push is not read-only", true),
      claudeResult,
    ));
    expect(write.gitDenied).toBe(0);
    expect(write.broken).toBe(false);

    // an ordinary git error is not a guard denial, even if it says permission or hook
    const failed = parseClaudeStream(lines(
      toolUse("1", "Bash", { command: "git show nope" }),
      toolResult("1", "fatal: permission denied, hook blocked: bad object nope", true),
      claudeResult,
    ));
    expect(failed.gitDenied).toBe(0);
    expect(failed.broken).toBe(false);
  });
});

describe("parse codex stream", () => {
  const stream = lines(
    { type: "thread.started", thread_id: "t" },
    { type: "item.completed", item: { type: "reasoning", text: "..." } },
    { type: "item.completed", item: { type: "mcp_tool_call", server: "hub", tool: "hub_state" } },
    { type: "item.completed", item: { type: "reasoning", text: "..." } },
    { type: "item.completed", item: { type: "agent_message", text: "Bản nháp" } },
    { type: "item.completed", item: { type: "agent_message", text: "Câu trả lời cuối" } },
    { type: "turn.completed", usage: { input_tokens: 213846, cached_input_tokens: 162048, output_tokens: 1200, reasoning_output_tokens: 300 } },
  );

  test("codex cost is uncached input plus output, cached tokens kept separately", () => {
    const stats = parseCodexStream(stream);
    expect(stats.costKind).toBe("tokens");
    expect(stats.inputTokens).toBe(213846 - 162048);
    expect(stats.cachedTokens).toBe(162048);
    expect(stats.outputTokens).toBe(1200);
    expect(stats.cost).toBe(213846 - 162048 + 1200);
    expect(stats.broken).toBe(false);
  });

  test("codex rounds are reasoning plus agent messages; the answer is the last message", () => {
    const stats = parseCodexStream(stream);
    expect(stats.rounds).toBe(4);
    expect(stats.answer).toBe("Câu trả lời cuối");
    expect(stats.toolCalls).toEqual({ mcp__hub__hub_state: 1 });
  });

  test("a codex stream that never completes a turn is broken", () => {
    expect(parseCodexStream(lines({ type: "thread.started" })).broken).toBe(true);
  });
});
