//! After a shell command failed (plugin/core/events/failure.ts): the fixes earlier sessions found for the same error.
use crate::adapters::{AgentAdapter, CanonicalEvent};
use crate::events::hub_get;
use crate::events::session_start::NO_SESSION;
use crate::frame::{frame_block, FrameLine};
use crate::journal::{load_journal, update_journal};
use crate::repo::{cached_context, real_path, root_of_dir};
use crate::session_log::SourceLabel;
use ctxhub_core::error_line::error_line_of;
use serde_json::Value;
use std::path::Path;

/// The hub gets this long; later, the failure goes on without a hint.
pub const FAILURE_BUDGET_MS: u64 = 150;
/// The whole block, frame included.
pub const FAILURE_BYTES: usize = 1024;

/// The error line of a shell command that exited non-zero, or None (it passed, was interrupted, left no exit code, or printed nothing
/// specific).
pub fn failed_error(a: &AgentAdapter, input: &Value) -> Option<String> {
    let cmd = a.command(input)?;
    if cmd.exit_code.is_none_or(|c| c == 0) {
        return None;
    }
    error_line_of(&a.error_text(input)?)
}

/// After a shell command that exited non-zero with a specific error line, the commands earlier sessions ran right after the same error and
/// that fixed it (at most two). One network call to the hub, held to 150 ms, from the cached repo only (no git); no cached repo, no
/// journal, a line already shown in the session, no match or a slow hub give None. Never touches the agent's command.
pub fn on_failure(a: &AgentAdapter, input: &Value, error_line: &str) -> Option<String> {
    if !a.tool_context() {
        return None;
    }
    let cwd = a.cwd(input);
    if cwd.is_empty() {
        return None;
    }
    let root = root_of_dir(&real_path(Path::new(&cwd)))?;
    let ctx = cached_context(&root)?;
    let session_id = Some(a.session_id(input))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| NO_SESSION.to_string());
    load_journal(&ctx, &session_id)?;
    let found = hub_get(
        "/api/hint",
        &[
            ("kind", "error"),
            ("project", &ctx.cfg.project),
            ("repo", &ctx.cfg.repo),
            ("error_line", error_line),
        ],
        FAILURE_BUDGET_MS,
    )?;
    let lines = found
        .get("lines")
        .and_then(Value::as_array)
        .filter(|l| !l.is_empty())?;
    let signature = found.get("signature").and_then(Value::as_str)?;
    let key = format!("action:error:{signature}");
    let mut fresh = false;
    update_journal(&ctx, &session_id, |j| {
        if !j.injected.contains(&key) {
            j.injected.push(key.clone());
            fresh = true;
        }
    });
    if !fresh {
        return None;
    }
    let mut out = vec![FrameLine::new(
        SourceLabel::Tool,
        "Lỗi này từng gặp; lệnh các phiên trước chạy ngay sau đó và lỗi không lặp lại:",
    )];
    for c in lines.iter().take(2) {
        if let Some(c) = c.as_str().filter(|c| !c.is_empty()) {
            out.push(FrameLine::new(SourceLabel::Tool, format!("- {c}")));
        }
    }
    if out.len() == 1 {
        return None;
    }
    Some(a.context(
        CanonicalEvent::Tool,
        &frame_block("action", &out, FAILURE_BYTES),
        Some(input),
    ))
}
