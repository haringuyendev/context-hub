//! plugin/core/events/sandbox.ts: what the sandbox does around a tool. The policy that refuses a call before it runs (sandbox-policy.ts,
//! sandbox-config.ts) and the output store that holds a big third-party output (output-store.ts) are Task 23; until then the pre-tool
//! event passes every call (as the TS does on any doubt) and no output is replaced.
use crate::adapters::AgentAdapter;
use crate::events::tool::on_tool;
use serde_json::Value;

/// Before a tool runs: with the sandbox on, a call that would flood the context is refused with the reason (which names hub_exec).
pub fn on_tool_pre(_a: &AgentAdapter, _input: &Value) -> Option<String> {
    None // Task 23: sandbox_mode(cwd) == on, decide_pre(...), report_usage("hook_deny", ...), a.deny(reason)
}

/// After a third-party MCP tool with a big output: stores the output and returns the replacement (a pointer). None when nothing is replaced
/// or the store cannot mask.
pub fn replace_after(_input: &Value) -> Option<String> {
    None // Task 23: the output store
}

/// The after-tool handler: the usual tool context, plus the replacement for big third-party MCP outputs.
pub fn on_post_tool(a: &AgentAdapter, input: &Value) -> Option<String> {
    let context = on_tool(a, input);
    match replace_after(input) {
        Some(replacement) => a.with_output(context.as_deref(), &replacement),
        None => context,
    }
}
