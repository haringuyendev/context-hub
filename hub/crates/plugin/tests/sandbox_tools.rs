//! Port of tests/plugin-sandbox-tools.test.ts
//! The TS cases go through the bridge process; here they call `local_tools::call` with the same inputs and read the same answers. What belongs to the
//! bridge itself (the merged tools/list, initialize while the hub is down) is ported as its catalogue half and, for the rest, runs against the real bridge process.
//! Also here: the golden check of the catalogue (names, descriptions, schemas, annotations) against tests/fixtures/local_tools.json, which
//! bun generated from plugin/core/local-tools.ts.
#[path = "common/bridge.rs"]
mod bridge;
mod common;
#[path = "common/sdk.rs"]
mod sdk;

use ctxhub_plugin::local_tools::{call, is_local_tool, tool_list, LocalCtx, TOOLS};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Fix {
    _env: sdk::EnvGuard,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
    cfg: PathBuf,
    work: PathBuf,
    ctx: LocalCtx,
    seen: Arc<Mutex<Vec<(String, String)>>>,
    _hub: sdk::FakeHttp,
}

fn fix() -> Fix {
    let (c, w) = (
        tempfile::Builder::new()
            .prefix("ctxhub-cfg-")
            .tempdir()
            .unwrap(),
        tempfile::Builder::new()
            .prefix("ctxhub-work-")
            .tempdir()
            .unwrap(),
    );
    let (cfg, work) = (
        std::fs::canonicalize(c.path()).unwrap(),
        std::fs::canonicalize(w.path()).unwrap(),
    );
    let seen: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(vec![]));
    let log = seen.clone();
    let hub = sdk::FakeHttp::start(move |req| {
        log.lock()
            .unwrap()
            .push((req.path.clone(), req.body.clone()));
        if req.path == "/api/usage" {
            return Some(sdk::json_response(&json!({"ok": true})));
        }
        let id = serde_json::from_str::<Value>(&req.body)
            .map(|b| b["id"].clone())
            .unwrap_or(Value::Null);
        Some(sdk::json_response(
            &json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": "from hub"}]}}),
        ))
    });
    std::fs::write(
        cfg.join("config.json"),
        json!({"server_url": hub.url(), "mode": "remote", "install_dir": ""}).to_string(),
    )
    .unwrap();
    std::fs::write(cfg.join("token"), "tok-test").unwrap();
    std::fs::create_dir_all(cfg.join("home").join(".claude")).unwrap(); // never the real ~/.claude
    let env = sdk::EnvGuard::new(&cfg, &cfg.join("home"));
    let ctx = LocalCtx::new(&work, &work, "s")
        .with_store_dir(cfg.join("sandbox"))
        .with_hub();
    Fix {
        _env: env,
        _dirs: (c, w),
        cfg,
        work,
        ctx,
        seen,
        _hub: hub,
    }
}

impl Fix {
    fn call(&self, name: &str, args: Value) -> Value {
        call(name, &args, &self.ctx).unwrap()
    }

    fn sh(&self, code: &str) -> Value {
        self.call("hub_exec", json!({"language": "shell", "code": code}))
    }

    /// How many /mcp requests the stub hub saw (the TS `hubSaw("tools/call")`).
    fn hub_calls(&self) -> usize {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|(p, _)| p == "/mcp")
            .count()
    }

    fn write_settings(&self, dir: &std::path::Path, permissions: Value) {
        std::fs::create_dir_all(dir.join(".claude")).unwrap();
        std::fs::write(
            dir.join(".claude").join("settings.json"),
            json!({"permissions": permissions}).to_string(),
        )
        .unwrap();
    }
}

fn text(r: &Value) -> String {
    r["content"][0]["text"].as_str().unwrap().to_string()
}

fn is_error(r: &Value) -> bool {
    r["isError"] == json!(true)
}

fn annotations(name: &str) -> Option<Value> {
    TOOLS
        .iter()
        .find(|t| t.name == name)
        .unwrap()
        .annotations
        .map(|a| serde_json::from_str(a).unwrap())
}

/// A remote-mode config dir pointing at a stub hub whose /mcp answers with `reply(body)`, and a work dir.
fn stub_hub_config(
    reply: impl Fn(&Value) -> Value + Send + Sync + 'static,
) -> (sdk::FakeHttp, PathBuf, PathBuf) {
    let hub = sdk::FakeHttp::start(move |req| {
        Some(sdk::json_response(&reply(
            &serde_json::from_str(&req.body).unwrap_or(Value::Null),
        )))
    });
    let (c, w) = (
        tempfile::Builder::new()
            .prefix("ctxhub-cfg-")
            .tempdir()
            .unwrap(),
        tempfile::Builder::new()
            .prefix("ctxhub-work-")
            .tempdir()
            .unwrap(),
    );
    let (cfg, work) = (
        std::fs::canonicalize(c.path()).unwrap(),
        std::fs::canonicalize(w.path()).unwrap(),
    );
    std::mem::forget((c, w)); // temp dirs of a test process: removed with the OS temp dir
    std::fs::write(
        cfg.join("config.json"),
        json!({"server_url": hub.url(), "mode": "remote", "install_dir": ""}).to_string(),
    )
    .unwrap();
    std::fs::write(cfg.join("token"), "tok-test").unwrap();
    (hub, cfg, work)
}

// ---- bridge local tools

#[test]
fn tools_list_merges_local_tools_with_the_hubs() {
    for n in ["hub_exec", "hub_find_output"] {
        assert!(is_local_tool(n), "{n}");
    }
}

#[test]
fn tools_list_merges_local_tools_with_the_hubs_bridge_half() {
    let (hub, cfg, work) = stub_hub_config(|body| match body["method"].as_str() {
        Some("tools/list") => {
            json!({"jsonrpc": "2.0", "id": body["id"], "result": {"tools": [{"name": "hub"}, {"name": "fast_search"}]}})
        }
        _ => json!({"jsonrpc": "2.0", "id": body["id"], "result": {}}),
    });
    let mut b = bridge::BridgeProc::start(common::binary(), &cfg, &work);
    let list = b.ask(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 2 + TOOLS.len());
    assert_eq!(&names[..2], ["hub", "fast_search"]);
    assert_eq!(
        &names[2..],
        TOOLS.iter().map(|t| t.name).collect::<Vec<_>>().as_slice()
    );
    drop(hub);
}

#[test]
fn hub_exec_has_no_read_only_hint_and_hub_find_output_has_one() {
    assert!(annotations("hub_exec").is_none_or(|a| a.get("readOnlyHint").is_none()));
    assert_eq!(
        annotations("hub_find_output"),
        Some(json!({"readOnlyHint": true}))
    );
}

#[test]
fn with_the_hub_down_initialize_and_tools_list_still_answer_with_local_tools() {
    let names: Vec<&str> = TOOLS.iter().map(|t| t.name).collect();
    assert_eq!(
        names,
        [
            "hub_exec",
            "hub_batch",
            "hub_index",
            "hub_fetch",
            "hub_find_output",
            "hub_resume",
            "hub_stats",
            "hub_doctor",
            "hub_purge"
        ]
    );
}

#[test]
fn with_the_hub_down_initialize_and_tools_list_still_answer_with_local_tools_bridge_half() {
    let (c, w) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (cfg, work) = (
        std::fs::canonicalize(c.path()).unwrap(),
        std::fs::canonicalize(w.path()).unwrap(),
    );
    let dead = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::fs::write(cfg.join("config.json"), json!({"server_url": format!("http://127.0.0.1:{dead}"), "mode": "remote", "install_dir": ""}).to_string()).unwrap();
    std::fs::write(cfg.join("token"), "tok-test").unwrap();
    let mut b = bridge::BridgeProc::start(common::binary(), &cfg, &work);
    let init = b.ask(&bridge::initialize());
    assert_eq!(init["result"]["serverInfo"]["name"], json!("context-hub"));
    assert_eq!(init["result"]["protocolVersion"], json!("2025-03-26"));
    let list = b.ask(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}));
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, TOOLS.iter().map(|t| t.name).collect::<Vec<_>>());
}

#[test]
fn hub_exec_call_is_served_locally_and_never_reaches_the_hub() {
    let f = fix();
    std::fs::write(f.work.join("hi.txt"), "hello-local\n").unwrap();
    let r = f.sh("cat hi.txt");
    assert!(text(&r).contains("hello-local"));
    assert_eq!(f.hub_calls(), 0);
}

#[test]
fn hub_find_output_finds_what_hub_exec_stored() {
    let f = fix();
    let body: Vec<String> = (1..=40000).map(|i| i.to_string()).collect();
    std::fs::write(
        f.work.join("big.txt"),
        format!("needle-77\n{}", body.join("\n")),
    )
    .unwrap();
    f.sh("cat big.txt");
    let r = f.call("hub_find_output", json!({"q": "needle-77"}));
    assert!(text(&r).contains("needle-77"));
    assert!(text(&r).len() <= 4096);
}

#[test]
fn usage_sizes_are_posted_never_text() {
    let f = fix();
    let body: Vec<String> = (1..=40000).map(|i| i.to_string()).collect();
    std::fs::write(f.work.join("big.txt"), body.join("\n")).unwrap();
    f.sh("cat big.txt");
    let started = Instant::now();
    let usage = loop {
        let posted: Vec<String> = f
            .seen
            .lock()
            .unwrap()
            .iter()
            .filter(|(p, _)| p == "/api/usage")
            .map(|(_, b)| b.clone())
            .collect();
        if let Some(first) = posted.first() {
            break serde_json::from_str::<Value>(first).unwrap();
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "no usage was posted"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(usage["tool"], json!("hub_exec"));
    assert!(usage["served"].is_number());
    assert!(usage["source"].as_u64().unwrap() > 4096);
    let mut keys: Vec<&String> = usage.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["served", "source", "tool"]);
}

#[test]
fn a_refused_secret_path_comes_back_as_is_error_not_a_crash() {
    let f = fix();
    let r = f.sh("cat .env");
    assert!(is_error(&r));
    assert!(text(&r).contains("secret"));
    std::fs::write(f.work.join("ok.txt"), "ok").unwrap();
    assert!(f.sh("cat ok.txt").get("isError").is_none());
}

#[test]
fn a_store_that_cannot_open_gives_is_error_not_a_crash() {
    let f = fix();
    std::fs::write(
        f.cfg.join("sandbox"),
        "a file where the store directory should be",
    )
    .unwrap();
    std::fs::write(f.work.join("hi.txt"), "hi").unwrap();
    assert!(is_error(&f.sh("cat hi.txt")));
    assert!(!tool_list().is_empty()); // still alive
}

#[test]
fn a_store_that_failed_to_open_is_tried_again_on_the_next_call() {
    let f = fix();
    std::fs::write(
        f.cfg.join("sandbox"),
        "a file where the store directory should be",
    )
    .unwrap();
    std::fs::write(f.work.join("hi.txt"), "hi").unwrap();
    assert!(is_error(&f.sh("cat hi.txt")));
    std::fs::remove_file(f.cfg.join("sandbox")).unwrap();
    let r = f.sh("cat hi.txt");
    assert!(r.get("isError").is_none(), "{}", text(&r));
    assert!(text(&r).contains("hi"));
}

// ---- hub_exec cwd and Bash rules

#[test]
fn cwd_runs_the_command_there_and_resolves_a_relative_cwd_against_the_start_directory() {
    let f = fix();
    let sub = f.work.join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("note.txt"), "marker-in-sub\n").unwrap();
    std::fs::write(sub.join("where.txt"), "w").unwrap();
    let pwd = f.call(
        "hub_exec",
        json!({"language": "shell", "code": "cat where.txt", "cwd": sub}),
    );
    assert!(pwd.get("isError").is_none());
    assert!(text(&pwd).contains(r#""excerpt":"w""#), "{}", text(&pwd)); // where.txt exists only in sub
    let file = f.call(
        "hub_exec",
        json!({"language": "shell", "code": "cat note.txt", "cwd": "sub"}),
    );
    assert!(text(&file).contains("marker-in-sub"));
}

#[test]
fn a_missing_or_non_directory_cwd_is_an_error() {
    let f = fix();
    std::fs::write(f.work.join("f.txt"), "x").unwrap();
    for cwd in [f.work.join("nope"), f.work.join("f.txt")] {
        let r = f.call(
            "hub_exec",
            json!({"language": "shell", "code": "cat f.txt", "cwd": cwd}),
        );
        assert!(is_error(&r));
        assert!(text(&r).contains("cwd"));
    }
}

#[test]
fn hub_exec_refuses_a_command_under_a_deny_or_ask_bash_rule_and_runs_an_unmatched_one() {
    let f = fix();
    f.write_settings(
        &f.cfg.join("home"),
        json!({"deny": ["Bash(cat denied.txt)"], "ask": ["Bash(cat ask-me.txt)"]}),
    );
    std::fs::write(f.work.join("fine.txt"), "fine-to-run").unwrap();
    let d = f.sh("cat fine.txt && cat denied.txt");
    assert!(is_error(&d));
    assert!(text(&d).contains("từ chối"));
    let a = f.sh("cat ask-me.txt");
    assert!(is_error(&a));
    assert!(text(&a).contains("Bash"));
    assert!(!text(&a).contains("CTXHUB_RAW"));
    let ok = f.sh("cat fine.txt");
    assert!(ok.get("isError").is_none());
    assert!(text(&ok).contains("fine-to-run"));
}

#[test]
fn every_segment_form_of_the_bash_deny_rule_through_hub_exec_is_refused() {
    // The prompt guards hub_exec itself; the Bash deny rule still covers every && || ; | & segment it can see. Wrappers (bash -c, env, sudo) are not parsed.
    let f = fix();
    f.write_settings(&f.work, json!({"deny": ["Bash(git push:*)"]}));
    for command in [
        "git push",
        "echo hi && git push",
        "echo hi; git push",
        "echo hi || git push",
        "echo hi | git push",
        "echo hi & git push",
        "echo |& git push",
        "git push origin main",
        "ls\ngit push",
    ] {
        assert!(is_error(&f.sh(command)), "{command}");
    }
}

#[test]
fn bun_test_and_cd_sub_npm_run_build_still_run_inside_the_project() {
    let f = fix();
    std::fs::create_dir(f.work.join("sub")).unwrap();
    std::fs::write(
        f.work.join("sub").join("package.json"),
        json!({"scripts": {"build": "echo built-ok"}}).to_string(),
    )
    .unwrap();
    assert!(f.sh("bun test").get("isError").is_none());
    assert!(f.sh("cd sub && npm run build").get("isError").is_none());
}

#[test]
fn a_shell_snippet_that_names_a_secret_file_is_refused_by_the_secret_rule() {
    let f = fix();
    let r = f.sh("cat ~/.ssh/id_rsa");
    assert!(is_error(&r));
    assert_eq!(text(&r), "từ chối: file chứa secret");
}

#[test]
fn a_cwd_outside_the_project_dir_is_refused() {
    let f = fix();
    let outside = tempfile::Builder::new()
        .prefix("ctxhub-outside-")
        .tempdir()
        .unwrap();
    let r = f.call(
        "hub_exec",
        json!({"language": "shell", "code": "bun test", "cwd": outside.path()}),
    );
    assert!(is_error(&r));
    assert!(text(&r).contains("cwd phải nằm trong thư mục dự án"));
}

#[test]
fn a_project_deny_rule_applies_even_when_cwd_is_a_nested_folder_with_its_own_git() {
    let f = fix();
    f.write_settings(&f.work, json!({"deny": ["Bash(bun test:*)"]}));
    std::fs::create_dir_all(f.work.join("nested").join(".git")).unwrap();
    let r = f.call(
        "hub_exec",
        json!({"language": "shell", "code": "bun test", "cwd": f.work.join("nested")}),
    );
    assert!(is_error(&r));
    assert!(text(&r).contains("từ chối"));
}

// ---- the catalogue against the TS one

#[test]
fn catalogue_matches_the_ts_local_tools_golden() {
    let golden: Value = serde_json::from_str(
        &std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/local_tools.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(Value::Array(tool_list()), golden);
    // the order of keys is part of what tools/list prints
    assert_eq!(
        serde_json::to_string(&tool_list()).unwrap(),
        serde_json::to_string(&golden).unwrap()
    );
}
