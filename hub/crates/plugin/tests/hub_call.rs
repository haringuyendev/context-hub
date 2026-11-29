//! Task 26 (no TS twin): `call_hub_tool` reads both replies of /mcp, a JSON body and a `text/event-stream` one.
#[path = "common/sdk.rs"]
mod sdk;

use ctxhub_plugin::hub_client::call_hub_tool;
use serde_json::{json, Value};
use std::time::Duration;

fn call_with(
    content_type: &'static str,
    body: impl Fn(&Value) -> String + Send + Sync + 'static,
) -> Option<Value> {
    let (c, w) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (cfg, work) = (
        std::fs::canonicalize(c.path()).unwrap(),
        std::fs::canonicalize(w.path()).unwrap(),
    );
    let hub = sdk::FakeHttp::start(move |req| {
        let id = serde_json::from_str::<Value>(&req.body)
            .map(|b| b["id"].clone())
            .unwrap_or(Value::Null);
        Some(sdk::Response {
            content_type,
            body: body(&id),
        })
    });
    std::fs::write(
        cfg.join("config.json"),
        json!({"server_url": hub.url(), "mode": "remote", "install_dir": ""}).to_string(),
    )
    .unwrap();
    std::fs::write(cfg.join("token"), "tok-test").unwrap();
    std::fs::create_dir_all(cfg.join("home")).unwrap();
    let _env = sdk::EnvGuard::new(&cfg, &cfg.join("home"));
    call_hub_tool(&work, &json!({"mode": "find"}), Duration::from_secs(2))
}

#[test]
fn call_hub_tool_reads_a_json_reply() {
    let r = call_with("application/json", |id| {
        json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": "json"}]}}).to_string()
    });
    assert_eq!(
        r,
        Some(json!({"content": [{"type": "text", "text": "json"}]}))
    );
}

#[test]
fn call_hub_tool_reads_an_event_stream_reply() {
    let r = call_with("text/event-stream", |id| {
        format!(
            "event: message\ndata: {}\n\n",
            json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": "sse"}]}})
        )
    });
    assert_eq!(
        r,
        Some(json!({"content": [{"type": "text", "text": "sse"}]}))
    );
}
