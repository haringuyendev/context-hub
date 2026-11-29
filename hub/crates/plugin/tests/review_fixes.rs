//! Port of tests/plugin-review-fixes.test.ts
#[path = "common/sdk.rs"]
mod sdk;

use ctxhub_plugin::adapters::adapter;
use ctxhub_plugin::local_tools::{call, LocalCtx};
use serde_json::{json, Value};

#[test]
fn a_reply_over_the_limit_after_a_stored_run_is_an_error_that_names_the_stored_id_and_hub_find_output(
) {
    let d = tempfile::Builder::new()
        .prefix("ctxhub-fix-")
        .tempdir()
        .unwrap();
    let base = std::fs::canonicalize(d.path()).unwrap();
    let cfg = base.join("cfg");
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::write(
        cfg.join("config.json"),
        json!({"server_url": "http://127.0.0.1:1", "mode": "local", "install_dir": ""}).to_string(),
    )
    .unwrap();
    let _env = sdk::EnvGuard::new(&cfg, &base.join("home"));
    std::fs::write(
        base.join("big.txt"),
        (1..=5000)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    let mut ctx = LocalCtx::new(&base, &base, "s").with_store_dir(cfg.join("sandbox"));
    ctx.reply_limit = Some(10);
    let r: Value = call(
        "hub_exec",
        &json!({"language": "shell", "code": "cat big.txt"}),
        &ctx,
    )
    .unwrap();
    assert_eq!(r["isError"], json!(true));
    let text = r["content"][0]["text"].as_str().unwrap();
    assert!(
        regex::Regex::new(r#"hub_find_output\(\{"q":"…","id":"[0-9a-zA-Z-]+"\}\)"#)
            .unwrap()
            .is_match(text),
        "{text}"
    );
}

#[test]
fn with_output_survives_an_unparseable_context() {
    let out = adapter("claude-code")
        .unwrap()
        .with_output(Some("not json {"), "POINTER");
    let v: Value = serde_json::from_str(&out.expect("an output")).unwrap();
    assert_eq!(
        v["hookSpecificOutput"]["updatedMCPToolOutput"],
        json!("POINTER")
    );
}
