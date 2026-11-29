//! The canonical event handlers (plugin/core/events/*.ts): one module per event. Every handler is synchronous and returns the text the
//! agent expects on stdout (None for nothing); none may fail, so each swallows what it cannot do.
pub mod failure;
pub mod prompt;
pub mod record;
pub mod sandbox;
pub mod search;
pub mod session_end;
pub mod session_start;
pub mod stop;
pub mod tool;

use crate::hub_client::{HubClient, Method};
use serde_json::Value;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// GET with a query (form-encoded by the client) to the hub of the config dir; None for no config, no answer, a non-2xx answer or a
/// timeout.
pub(crate) fn hub_get(path: &str, query: &[(&str, &str)], timeout_ms: u64) -> Option<Value> {
    HubClient::from_env()?
        .with_timeout(Duration::from_millis(timeout_ms))
        .call(Method::Get, path, query, None)
        .body
}

/// Starts this binary again with \`args\` as a process of its own (its own process group, no standard streams), for the work a hook must not
/// wait for. The hook that started it ends at once.
pub(crate) fn spawn_detached(args: &[&str], cwd: Option<&Path>) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    if let Some(cwd) = cwd {
        cmd.current_dir(cwd);
    }
    cmd.spawn().map(|_| ())
}
