//! Port of tests/plugin-tool-batch.test.ts
//! The TS cases drive the MCP bridge (Task 26) and LOCAL_TOOLS; here the same inputs go to `batch_tool` directly. The hub_find_output
//! step of the first case reads the stored output through the store. The tools/list case is the catalogue (`local_tools::TOOLS`).
#[path = "common/sdk.rs"]
mod sdk;

use ctxhub_plugin::output_store::{FindOpts, Store};
use ctxhub_plugin::tools::batch::batch_tool;
use ctxhub_plugin::tools::{ToolCtx, ToolResult, ToolStore};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

struct Fix {
    _env: sdk::EnvGuard,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
    cfg: PathBuf,
    work: PathBuf,
}

fn fix_with(server_url: &str) -> Fix {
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
    std::fs::write(
        cfg.join("config.json"),
        json!({"server_url": server_url, "mode": "remote", "install_dir": ""}).to_string(),
    )
    .unwrap();
    std::fs::write(cfg.join("token"), "tok-test").unwrap();
    std::fs::create_dir_all(cfg.join("home").join(".claude")).unwrap();
    let env = sdk::EnvGuard::new(&cfg, &cfg.join("home"));
    Fix {
        _env: env,
        _dirs: (c, w),
        cfg,
        work,
    }
}

fn fix() -> Fix {
    fix_with("http://127.0.0.1:1")
}

impl Fix {
    fn batch(&self, args: Value) -> ToolResult {
        let store = Store::open(&self.cfg.join("sandbox")).ok();
        let get = || store.as_ref().map(|s| s as &dyn ToolStore);
        batch_tool(&args, &ToolCtx::new(&self.work, &self.work, "s", &get))
    }

    fn batch_json(&self, args: Value) -> (String, Value) {
        let r = self.batch(args);
        assert!(!r.is_error, "{}", r.text);
        let v = serde_json::from_str(&r.text).unwrap();
        (r.text, v)
    }
}

fn cmd(label: &str, command: &str) -> Value {
    json!({"label": label, "command": command})
}

#[test]
fn is_listed_served_locally_and_has_no_read_only_hint() {
    // tools/list of the bridge is the catalogue (local_tools::TOOLS) plus the hub's own tools; "served locally" is the routing of local_tools::call
    assert!(ctxhub_plugin::local_tools::is_local_tool("hub_batch"));
    let def = ctxhub_plugin::local_tools::TOOLS
        .iter()
        .find(|t| t.name == "hub_batch")
        .unwrap();
    assert!(def
        .annotations
        .is_none_or(|a| serde_json::from_str::<Value>(a)
            .unwrap()
            .get("readOnlyHint")
            .is_none()));
}

#[test]
fn runs_commands_in_order_stores_each_answers_queries_over_them() {
    let f = fix();
    let (_, r) = f.batch_json(json!({"commands": [cmd("a", "seq 1 30000"), cmd("b", "echo needle-9; exit 2")], "queries": ["needle-9"]}));
    let rows: Vec<(Value, Value)> = r["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["label"].clone(), c["exit_code"].clone()))
        .collect();
    assert_eq!(rows, [(json!("a"), json!(0)), (json!("b"), json!(2))]);
    assert!(r["commands"][0]["bytes"].as_u64().unwrap() > 100000);
    assert!(r["commands"]
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["id"].is_string()));
    assert_eq!(r["results"][0]["query"], json!("needle-9"));
    assert_eq!(r["results"][0]["hits"][0]["label"], json!("b"));
    assert!(r["results"][0]["hits"][0]["text"]
        .as_str()
        .unwrap()
        .contains("needle-9"));
    // the stored output is reachable by id (hub_find_output reads the same store)
    let store = Store::open(&f.cfg.join("sandbox")).unwrap();
    let found = store
        .search(
            "needle-9",
            &FindOpts {
                id: r["commands"][1]["id"].as_str().map(String::from),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(found.hits.iter().any(|h| h.text.contains("needle-9")));
}

#[test]
fn commands_run_one_after_another_in_the_same_cwd() {
    let f = fix();
    let (_, r) = f.batch_json(json!({"commands": [cmd("w", "echo one > f.txt"), cmd("r", "cat f.txt")], "queries": ["one"]}));
    let labels: Vec<&str> = r["results"][0]["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["label"].as_str().unwrap())
        .collect();
    assert!(labels.contains(&"r"));
    assert_eq!(
        std::fs::read_to_string(f.work.join("f.txt")).unwrap(),
        "one\n"
    );
}

#[test]
fn reply_4096_bytes_with_20_large_commands_and_many_queries() {
    let f = fix();
    let commands: Vec<Value> = (0..20)
        .map(|i| {
            cmd(
                &format!("cmd-{i}-{}", "x".repeat(30)),
                &format!("seq 1 20000; echo marker-{i}"),
            )
        })
        .collect();
    let (t, r) =
        f.batch_json(json!({"commands": commands, "queries": ["marker", "1999", "no-such-thing"]}));
    assert!(t.len() <= 4096, "{}", t.len());
    assert_eq!(r["commands"].as_array().unwrap().len(), 20);
    assert_eq!(r["results"].as_array().unwrap().len(), 3);
    assert!(!r["results"][0]["hits"].as_array().unwrap().is_empty());
    assert_eq!(r["results"][2]["hits"], json!([]));
}

#[test]
fn wide_cjk_labels_still_give_every_exit_code_within_4096_bytes() {
    let f = fix();
    let commands: Vec<Value> = (0..20u32)
        .map(|i| {
            cmd(
                &char::from_u32(0x4e00 + i).unwrap().to_string().repeat(40),
                &format!("seq 1 20000; exit {}", i % 5),
            )
        })
        .collect();
    // five 60-char CJK queries push commands + queries past 4096 even with no hits, so labels must shrink
    let queries: Vec<String> = (0..5u32)
        .map(|i| char::from_u32(0x6a00 + i).unwrap().to_string().repeat(60))
        .collect();
    let (t, r) = f.batch_json(json!({"commands": commands, "queries": queries}));
    assert!(t.len() <= 4096, "{}", t.len());
    let codes: Vec<i64> = r["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["exit_code"].as_i64().unwrap())
        .collect();
    assert_eq!(codes, (0..20).map(|i| i % 5).collect::<Vec<i64>>());
    assert!(r["commands"].as_array().unwrap().iter().any(|c| c["label"]
        .as_str()
        .unwrap()
        .chars()
        .count()
        < 40));
}

#[test]
fn a_denied_command_stops_the_batch_before_anything_runs() {
    let f = fix();
    std::fs::create_dir_all(f.work.join(".claude")).unwrap();
    std::fs::write(
        f.work.join(".claude").join("settings.json"),
        json!({"permissions": {"deny": ["Bash(git push:*)"]}}).to_string(),
    )
    .unwrap();
    let r = f.batch(json!({"commands": [cmd("x", "touch made"), cmd("y", "git push")]}));
    assert!(r.is_error);
    assert!(r.text.contains("\"y\""), "{}", r.text);
    assert!(!f.work.join("made").exists());
}

#[test]
fn a_secret_file_read_stops_the_batch_before_anything_runs() {
    let f = fix();
    let r = f.batch(json!({"commands": [cmd("x", "touch made"), cmd("env", "cat .env")]}));
    assert!(r.is_error);
    assert!(r.text.contains("\"env\""), "{}", r.text);
    assert!(!f.work.join("made").exists());
}

#[test]
fn more_than_20_commands_none_or_malformed_ones_are_errors() {
    let f = fix();
    let many: Vec<Value> = (0..21).map(|i| cmd(&i.to_string(), "true")).collect();
    assert!(f.batch(json!({"commands": many})).is_error);
    assert!(f.batch(json!({"commands": []})).is_error);
    assert!(f.batch(json!({})).is_error);
    assert!(f.batch(json!({"commands": [{"label": "a"}]})).is_error);
    assert!(
        f.batch(json!({"commands": [cmd("a", "true")], "queries": "x"}))
            .is_error
    );
}

#[test]
fn cwd_must_be_an_existing_directory_inside_the_project() {
    let f = fix();
    std::fs::create_dir(f.work.join("sub")).unwrap();
    std::fs::write(f.work.join("sub").join("here.txt"), "inside\n").unwrap();
    let (_, ok) = f.batch_json(
        json!({"commands": [cmd("c", "cat here.txt")], "queries": ["inside"], "cwd": "sub"}),
    );
    assert!(ok["results"][0]["hits"][0]["text"]
        .as_str()
        .unwrap()
        .contains("inside"));
    assert!(
        f.batch(json!({"commands": [cmd("c", "true")], "cwd": std::env::temp_dir()}))
            .is_error
    );
    assert!(
        f.batch(json!({"commands": [cmd("c", "true")], "cwd": "missing"}))
            .is_error
    );
}

#[test]
fn usage_is_reported_as_hub_batch_with_sizes_only() {
    let usage: Arc<Mutex<Vec<Value>>> = Arc::default();
    let seen = usage.clone();
    let hub = sdk::FakeHttp::start(move |req| {
        let body: Value = serde_json::from_str(&req.body).unwrap_or(Value::Null);
        if req.path == "/api/usage" {
            seen.lock().unwrap().push(body);
            return Some(sdk::json_response(&json!({"ok": true})));
        }
        Some(sdk::json_response(
            &json!({"jsonrpc": "2.0", "id": body["id"], "result": {"tools": []}}),
        ))
    });
    let f = fix_with(&hub.url());
    assert!(
        !f.batch(json!({"commands": [cmd("a", "echo secret-looking-text")]}))
            .is_error
    );
    for _ in 0..60 {
        if !usage.lock().unwrap().is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let u = usage.lock().unwrap();
    let first = u.first().expect("no usage report");
    let keys: Vec<&String> = first.as_object().unwrap().keys().collect();
    assert_eq!(keys.len(), 3);
    assert_eq!(first["tool"], json!("hub_batch"));
    assert!(first["served"].is_number() && first["source"].is_number());
}

#[test]
fn a_failing_command_shows_its_error_lines_without_queries() {
    let f = fix();
    let (_, r) = f.batch_json(json!({"commands": [cmd("ok", "echo fine"), cmd("bad", "echo step; echo 'error: boom' >&2; exit 3")]}));
    assert!(r["commands"][0].get("excerpt").is_none());
    assert_eq!(r["commands"][1]["exit_code"], 3);
    assert!(r["commands"][1]["excerpt"]
        .as_str()
        .unwrap()
        .contains("error: boom"));
}

#[test]
fn twenty_failing_commands_with_big_output_fit_4096_bytes() {
    let f = fix();
    let commands: Vec<Value> = (0..20)
        .map(|i| {
            cmd(
                &format!("c{i}"),
                &format!("seq 1 20000; echo 'lỗi: hỏng {i}'; exit 1"),
            )
        })
        .collect();
    let (t, r) = f.batch_json(json!({"commands": commands, "queries": ["hỏng"]}));
    assert!(t.len() <= 4096, "{}", t.len());
    let rows = r["commands"].as_array().unwrap();
    assert_eq!(rows.len(), 20);
    assert!(rows.iter().all(|c| c["exit_code"] == 1));
    assert!(rows.iter().any(|c| c.get("excerpt").is_some()));
}

#[test]
fn a_timed_out_command_gets_an_excerpt() {
    let f = fix();
    let (_, r) = f
        .batch_json(json!({"commands": [cmd("slow", "echo started; sleep 5")], "timeout_ms": 300}));
    assert_eq!(r["commands"][0]["exit_code"], 124);
    assert!(r["commands"][0]["excerpt"]
        .as_str()
        .unwrap()
        .contains("started"));
}

#[test]
fn parallel_commands_finish_together_and_keep_their_order() {
    let f = fix();
    let t0 = std::time::Instant::now();
    let (_, r) = f.batch_json(json!({"parallel": true, "commands": [cmd("a", "sleep 1; echo a"), cmd("b", "sleep 1; echo b"), cmd("c", "sleep 1; echo c")]}));
    assert!(
        t0.elapsed() < std::time::Duration::from_millis(2000),
        "{:?}",
        t0.elapsed()
    );
    let labels: Vec<&str> = r["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["a", "b", "c"]);
}

#[test]
fn without_parallel_commands_still_run_one_after_another() {
    let f = fix();
    let t0 = std::time::Instant::now();
    f.batch_json(json!({"commands": [cmd("a", "sleep 0.5"), cmd("b", "sleep 0.5")]}));
    assert!(t0.elapsed() >= std::time::Duration::from_millis(1000));
}

#[test]
fn an_exhausted_budget_marks_later_commands_not_run() {
    let f = fix();
    let (_, r) = f.batch_json(json!({"parallel": true, "concurrency": 1, "budget_ms": 500, "commands": [cmd("long", "sleep 2"), cmd("next", "echo next")]}));
    assert_eq!(r["commands"][0]["exit_code"], 124);
    assert_eq!(r["commands"][1]["not_run"], true);
    assert_eq!(r["commands"][1]["exit_code"], -1);
    assert_eq!(r["commands"][1]["bytes"], 0);
    assert!(r["commands"][1].get("id").is_none());
}

#[test]
fn concurrency_out_of_range_is_clamped_not_an_error() {
    let f = fix();
    for c in [json!(0), json!(100), json!("x")] {
        let (_, r) = f.batch_json(
            json!({"parallel": true, "concurrency": c, "commands": [cmd("a", "echo a")]}),
        );
        assert_eq!(r["commands"][0]["exit_code"], 0);
    }
}

#[test]
fn a_denied_command_stops_a_parallel_batch_before_anything_runs() {
    let f = fix();
    std::fs::create_dir_all(f.work.join(".claude")).unwrap();
    std::fs::write(
        f.work.join(".claude").join("settings.json"),
        json!({"permissions": {"deny": ["Bash(git push:*)"]}}).to_string(),
    )
    .unwrap();
    let r = f.batch(
        json!({"parallel": true, "commands": [cmd("x", "touch made"), cmd("y", "git push")]}),
    );
    assert!(r.is_error);
    assert!(r.text.contains("\"y\""), "{}", r.text);
    assert!(!f.work.join("made").exists());
}

fn build_failure(i: usize) -> String {
    format!("for n in $(seq 1 40); do echo \"   Compiling crate$n v0.1.0 (/work/crates/crate$n)\"; done; echo 'error[E0425]: cannot find value x{i}'; echo 'error: could not compile c{i}'; exit 101")
}

#[test]
fn each_failing_build_shows_its_own_error_lines() {
    let f = fix();
    let commands: Vec<Value> = (0..4)
        .map(|i| cmd(&format!("b{i}"), &build_failure(i)))
        .collect();
    let (_, r) = f.batch_json(json!({"commands": commands}));
    for (i, row) in r["commands"].as_array().unwrap().iter().enumerate() {
        let e = row["excerpt"].as_str().unwrap_or("");
        assert!(e.contains(&format!("could not compile c{i}")), "{i}: {e}");
    }
}

#[test]
fn twenty_failing_commands_each_show_their_own_last_line() {
    let f = fix();
    let commands: Vec<Value> = (0..20)
        .map(|i| {
            cmd(
                &format!("c{i}"),
                &format!("seq 1 20000; echo 'lỗi: hỏng {i}'; exit 1"),
            )
        })
        .collect();
    let (t, r) = f.batch_json(json!({"commands": commands}));
    assert!(t.len() <= 4096, "{}", t.len());
    for (i, row) in r["commands"].as_array().unwrap().iter().enumerate() {
        let e = row["excerpt"].as_str().unwrap_or("");
        assert!(e.contains(&format!("hỏng {i}")), "{i}: {e}");
    }
}

#[test]
fn failing_excerpts_use_the_room_they_are_given() {
    let f = fix();
    let commands: Vec<Value> = (0..4)
        .map(|i| cmd(&format!("b{i}"), &build_failure(i)))
        .collect();
    let (t, _) = f.batch_json(json!({"commands": commands}));
    assert!(t.len() >= 3700 && t.len() <= 4096, "{}", t.len());
}

#[test]
fn a_secret_in_a_failing_command_is_masked_in_its_excerpt() {
    let f = fix();
    let token = format!(
        "ghp_{}",
        "a1B2c3D4e5".repeat(4).chars().take(36).collect::<String>()
    );
    let (t, r) = f.batch_json(
        json!({"commands": [cmd("leak", &format!("echo 'GITHUB_TOKEN={token}'; exit 1"))]}),
    );
    assert!(!t.contains(&token), "{t}");
    assert!(r["commands"][0]["excerpt"].as_str().is_some());
}

#[test]
fn a_command_the_runner_cannot_start_gets_a_row_not_a_failed_call() {
    let f = fix();
    std::fs::create_dir_all(f.cfg.join("sandbox")).unwrap();
    std::fs::write(f.cfg.join("sandbox").join("tmp"), "not a directory").unwrap();
    let (_, r) = f.batch_json(
        json!({"parallel": true, "commands": [cmd("a", "echo a"), cmd("b", "echo b")]}),
    );
    let rows = r["commands"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|c| c["exit_code"] == -1));
    assert!(rows
        .iter()
        .all(|c| !c["excerpt"].as_str().unwrap_or("").is_empty()));
}
