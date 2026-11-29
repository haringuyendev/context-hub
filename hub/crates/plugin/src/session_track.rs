//! plugin/core/session-track.ts: tells the local store which session is live in this repo, so hub_resume (served by the MCP bridge, a
//! process that never sees hook input) reads that session's journal. Claude Code only, on a tool event or a session start, and only in a
//! repo the cache already knows: no git, no hub call, and the store is opened only then. Any failure is swallowed; a hook never waits on
//! this (the bridge falls back to the repo's newest journal).
use crate::adapters::{AgentAdapter, CanonicalEvent};
use crate::output_store::Store;
use crate::repo::{cached_context, real_path, root_of_dir};
use serde_json::Value;
use std::path::Path;

pub fn track_session(a: &AgentAdapter, input: &Value, event: Option<CanonicalEvent>) {
    if a.id != "claude-code"
        || !matches!(
            event,
            Some(CanonicalEvent::Tool | CanonicalEvent::SessionStart)
        )
    {
        return;
    }
    let (session, cwd) = (a.session_id(input), a.cwd(input));
    if session.is_empty() || cwd.is_empty() {
        return;
    }
    let Some(root) = root_of_dir(&real_path(Path::new(&cwd))) else {
        return;
    };
    if cached_context(&root).is_none() {
        return;
    }
    if let Ok(store) = Store::open_default() {
        let _ = store.set_current_session(&root.to_string_lossy(), &session);
    }
}
