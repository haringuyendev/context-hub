import type { AgentAdapter } from "../adapters.ts";
import { sandboxMode } from "../sandbox-config.ts";
import { decidePre } from "../sandbox-policy.ts";
import { responseText } from "../tool-text.ts";
import { NO_SESSION } from "./session-start.ts";
import { onTool } from "./tool.ts";

/** A third-party MCP output up to this size goes through; a bigger one is stored and replaced by a pointer of at most this size. */
const POINTER_BYTES = 4096;
const OWN_TOOLS = "mcp__plugin_medviet-context-hub_";
const HEAD_LINES = 10;
const ERROR_LINES = 3;
const LINE_BYTES = 200;
const ERROR_LINE = /\b(error|exception|failed|fatal|panic)\b/i;
/** The pointer's own scan for error lines stops after this many stored chunks. */
const SCAN_CHUNKS = 50;

const byteLen = (s: string) => Buffer.byteLength(s);
const cutLine = (s: string) => (byteLen(s) <= LINE_BYTES ? s : `${Buffer.from(s).subarray(0, LINE_BYTES).toString("utf8").replace(/�$/, "")}…`);

/** After a usage report the process may exit at once: give the request a moment to leave. */
const FLUSH_MS = 20;

/** Before a tool runs: with the sandbox on, a call that would flood the context is refused with the reason (which names hub_exec). */
export async function onToolPre(a: AgentAdapter, input: any): Promise<string | null> {
  try {
    if (sandboxMode(a.cwd(input)) !== "on") return null;
    const pre = a.preTool ? a.preTool(input) : { tool: String(input?.tool_name ?? ""), input: input?.tool_input };
    if (!pre) return null;
    const decision = decidePre(pre.tool, pre.input, a.cwd(input), a.execCall);
    if (!decision) return null;
    const { reportUsage } = await import("../local-tools.ts");
    reportUsage("hook_deny", byteLen(decision.reason), 0);
    await Bun.sleep(FLUSH_MS);
    return a.deny ? a.deny(decision.reason) : null;
  } catch {
    return null; // on any doubt the call goes through
  }
}

/**
 * After a third-party MCP tool with a big output: stores the output and returns the replacement (a pointer:
 * original size, first lines, error lines, how to search it). Bash, Read and Grep are never replaced (the agent ignores a
 * replacement for them, docs/hook-contract.md row 11). Null when nothing is replaced or the store cannot mask.
 */
export async function replaceAfter(input: any): Promise<string | null> {
  try {
    const tool = typeof input?.tool_name === "string" ? input.tool_name : "";
    if (!tool.startsWith("mcp__") || tool.startsWith(OWN_TOOLS)) return null;
    const out = responseText(input?.tool_response);
    const size = byteLen(out);
    if (size <= POINTER_BYTES) return null;
    if (sandboxMode(typeof input?.cwd === "string" ? input.cwd : "") !== "on") return null;
    const { openStore } = await import("../output-store.ts");
    const store = openStore();
    try {
      const put = await store.put({ session: String(input?.session_id || NO_SESSION), label: tool, text: out });
      if (!put) return null;
      const head: string[] = [];
      const errors: string[] = [];
      for (let seq = 0; seq < Math.min(put.chunks, SCAN_CHUNKS); seq++) { // the stored copy is masked: the pointer never shows a secret
        for (const line of (store.chunk(put.id, seq) ?? "").split("\n")) {
          if (head.length < HEAD_LINES) head.push(cutLine(line));
          if (errors.length < ERROR_LINES && ERROR_LINE.test(line)) errors.push(cutLine(line.trim()));
        }
        if (head.length >= HEAD_LINES && errors.length >= ERROR_LINES) break;
      }
      let pointer = [
        `Output của ${tool} (${size} byte) đã được cất trên máy, không đưa vào ngữ cảnh. id: ${put.id}`,
        `${HEAD_LINES} dòng đầu:`, ...head,
        ...(errors.length ? ["Dòng lỗi:", ...errors] : []),
        `Cần chi tiết: gọi hub_find_output {"q":"<từ khóa>","id":"${put.id}"}`,
      ].join("\n");
      while (byteLen(pointer) > POINTER_BYTES) pointer = pointer.slice(0, Math.floor(pointer.length * 0.9));
      const { reportUsage } = await import("../local-tools.ts");
      reportUsage("hook_replace", byteLen(pointer), size);
      await Bun.sleep(FLUSH_MS);
      return pointer;
    } finally {
      store.close();
    }
  } catch {
    return null;
  }
}

/** The after-tool handler: the usual tool context, plus the replacement for Claude Code's big third-party MCP outputs. */
export async function onPostTool(a: AgentAdapter, input: any): Promise<string | null> {
  const [context, replace] = await Promise.all([onTool(a, input), a.withOutput ? replaceAfter(input) : null]);
  return replace && a.withOutput ? a.withOutput(context, replace) : context;
}
