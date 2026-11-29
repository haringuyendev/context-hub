//! plugin/core/events/sandbox.ts: what the sandbox does around a tool. Before a call, the policy (sandbox_policy) refuses one that would flood
//! the context; after a third-party MCP call, a big output is kept in the output store and replaced by a pointer.
use crate::adapters::{AgentAdapter, PreTool, PreToolShape};
use crate::events::session_start::NO_SESSION;
use crate::events::tool::on_tool;
use crate::output_store::{Put, Store};
use crate::sandbox_config::{current_mode, home_dir, Mode};
use crate::sandbox_policy::{decide, SandboxConfig, ToolEvent};
use crate::tool_text::response_text;
use crate::usage::report_usage;
use regex::Regex;
use serde_json::Value;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

/// A third-party MCP output up to this size goes through; a bigger one is stored and replaced by a pointer of at most this size.
const POINTER_BYTES: usize = 4096;
const OWN_TOOLS: &str = "mcp__plugin_context-hub_";
const HEAD_LINES: usize = 10;
const ERROR_LINES: usize = 3;
const LINE_BYTES: usize = 200;
/// The pointer's own scan for error lines stops after this many stored chunks.
const SCAN_CHUNKS: usize = 50;
/// After a usage report the process may exit at once: give the request a moment to leave.
const FLUSH_MS: u64 = 20;

fn cut_line(s: &str) -> String {
    if s.len() <= LINE_BYTES {
        return s.to_string();
    }
    let cut = String::from_utf8_lossy(&s.as_bytes()[..LINE_BYTES]).into_owned();
    format!("{}…", cut.strip_suffix('\u{FFFD}').unwrap_or(&cut))
}

/// Before a tool runs: with the sandbox on, a call that would flood the context is refused with the reason (which names hub_exec).
pub fn on_tool_pre(a: &AgentAdapter, input: &Value) -> Option<String> {
    let cwd = a.cwd(input);
    if current_mode(Path::new(&cwd)) != Mode::On {
        return None;
    }
    let (tool, tool_input) = match a.pre_tool(input) {
        PreToolShape::AsIs => (
            input
                .get("tool_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            input.get("tool_input").cloned().unwrap_or(Value::Null),
        ),
        PreToolShape::Normalised(PreTool { tool, input }) => (tool, input),
        PreToolShape::Other => return None,
    };
    let cfg = SandboxConfig {
        home: home_dir(),
        adapter: Some(a),
    };
    let denial = decide(
        &ToolEvent {
            tool,
            input: tool_input,
            cwd,
        },
        &cfg,
    )?;
    report_usage("hook_deny", denial.reason.len() as u64, 0);
    std::thread::sleep(Duration::from_millis(FLUSH_MS));
    a.deny(&denial.reason)
}

/// After a third-party MCP tool with a big output: stores the output and returns the replacement (a pointer: original size, first lines,
/// error lines, how to search it). Bash, Read and Grep are never replaced (the agent ignores a replacement for them, docs/hook-contract.md
/// row 11). None when nothing is replaced.
pub fn replace_after(input: &Value) -> Option<String> {
    static ERROR_LINE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b(error|exception|failed|fatal|panic)\b").unwrap());
    let tool = input.get("tool_name").and_then(Value::as_str).unwrap_or("");
    if !tool.starts_with("mcp__") || tool.starts_with(OWN_TOOLS) {
        return None;
    }
    let out = response_text(input.get("tool_response").unwrap_or(&Value::Null));
    let size = out.len();
    if size <= POINTER_BYTES {
        return None;
    }
    if current_mode(Path::new(
        input.get("cwd").and_then(Value::as_str).unwrap_or(""),
    )) != Mode::On
    {
        return None;
    }
    let store = Store::open_default().ok()?;
    let session = input
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(NO_SESSION);
    let put = store.put(&Put::new(session, tool, &out)).ok()?;
    let (mut head, mut errors): (Vec<String>, Vec<String>) = (vec![], vec![]);
    for seq in 0..put.chunks.min(SCAN_CHUNKS) {
        // the stored copy is masked: the pointer never shows a secret
        for line in store
            .get(&put.id, seq as i64)
            .ok()
            .flatten()
            .unwrap_or_default()
            .split('\n')
        {
            if head.len() < HEAD_LINES {
                head.push(cut_line(line));
            }
            if errors.len() < ERROR_LINES && ERROR_LINE.is_match(line) {
                errors.push(cut_line(line.trim()));
            }
        }
        if head.len() >= HEAD_LINES && errors.len() >= ERROR_LINES {
            break;
        }
    }
    let mut lines = vec![
        format!(
            "Output của {tool} ({size} byte) đã được cất trên máy, không đưa vào ngữ cảnh. id: {}",
            put.id
        ),
        format!("{HEAD_LINES} dòng đầu:"),
    ];
    lines.extend(head);
    if !errors.is_empty() {
        lines.push("Dòng lỗi:".to_string());
        lines.extend(errors);
    }
    lines.push(format!(
        "Cần chi tiết: gọi hub_find_output {{\"q\":\"<từ khóa>\",\"id\":\"{}\"}}",
        put.id
    ));
    let mut pointer = lines.join("\n");
    while pointer.len() > POINTER_BYTES {
        let keep = pointer.chars().count() * 9 / 10;
        pointer = pointer.chars().take(keep).collect();
    }
    report_usage("hook_replace", pointer.len() as u64, size as u64);
    std::thread::sleep(Duration::from_millis(FLUSH_MS));
    Some(pointer)
}

/// The after-tool handler: the usual tool context, plus the replacement for Claude Code's big third-party MCP outputs.
pub fn on_post_tool(a: &AgentAdapter, input: &Value) -> Option<String> {
    let context = on_tool(a, input);
    match if a.can_replace_output() {
        replace_after(input)
    } else {
        None
    } {
        Some(replacement) => a.with_output(context.as_deref(), &replacement),
        None => context,
    }
}
