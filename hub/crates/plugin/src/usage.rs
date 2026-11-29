//! plugin/core/usage.ts: sizes only, never waits, drops errors.
use crate::hub_client::HubClient;
use serde_json::json;
use std::time::Duration;

/// Reports how many bytes a tool served against how many its source held; fire and forget on a detached thread.
pub fn report_usage(tool: &str, served: u64, source: u64) {
    let Some(client) = HubClient::from_env() else {
        return;
    };
    let body = json!({ "tool": tool, "served": served, "source": source });
    // usage is best effort: a process that ends first simply drops it
    std::thread::spawn(move || {
        let _ = client
            .with_timeout(Duration::from_secs(5))
            .post("/api/usage", &body);
    });
}
