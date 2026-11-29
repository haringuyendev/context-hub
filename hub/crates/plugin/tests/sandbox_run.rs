//! Port of tests/plugin-sandbox-run.test.ts
//! "null store" is a store whose `put` fails: the Rust `put` never answers null (the masker is linked in), so a failing put is the same
//! situation for hub_exec (nothing stored, a small reply).
#[path = "common/sdk.rs"]
mod sdk;

use ctxhub_plugin::output_store::{FindOpts, FindResult, Put, PutResult, Store};
use ctxhub_plugin::tools::exec::exec_tool;
use ctxhub_plugin::tools::{ToolCtx, ToolStore};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Mutex;

struct Fix {
    _env: sdk::EnvGuard,
    _base: tempfile::TempDir,
    cwd: PathBuf,
    store: Store,
}

fn fix() -> Fix {
    let base = tempfile::Builder::new()
        .prefix("ctxhub-run-")
        .tempdir()
        .unwrap();
    let root = std::fs::canonicalize(base.path()).unwrap();
    let cwd = root.join("work");
    let cfg = root.join("cfg");
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::write(
        cfg.join("config.json"),
        json!({"server_url": "http://127.0.0.1:1", "mode": "local", "install_dir": root})
            .to_string(),
    )
    .unwrap();
    let env = sdk::EnvGuard::new(&cfg, &root.join("home"));
    let store = Store::open(&root.join("sandbox")).unwrap();
    Fix {
        _env: env,
        _base: base,
        cwd,
        store,
    }
}

/// Runs hub_exec's core against a store; an isError result is an Err with its message.
fn run(f: &Fix, st: &dyn ToolStore, args: Value) -> Result<Value, String> {
    let get = || Some(st);
    let ctx = ToolCtx::new(&f.cwd, &f.cwd, "s", &get);
    let r = exec_tool(&args, &ctx);
    if r.is_error {
        Err(r.text)
    } else {
        Ok(serde_json::from_str(&r.text).unwrap())
    }
}

fn sh(code: &str) -> Value {
    json!({"language": "shell", "code": code})
}

fn sh_intent(code: &str, intent: &str) -> Value {
    json!({"language": "shell", "code": code, "intent": intent})
}

#[test]
fn small_output_comes_back_whole_and_is_not_stored() {
    let f = fix();
    let r = run(&f, &f.store, sh("echo hi")).unwrap();
    assert_eq!(
        (
            r["exit_code"].clone(),
            r["stored"].clone(),
            r["excerpt"].clone()
        ),
        (json!(0), json!(false), json!("hi\n"))
    );
}

#[test]
fn large_output_is_stored_and_the_reply_stays_under_4096_bytes() {
    let f = fix();
    let r = run(&f, &f.store, sh("seq 1 50000")).unwrap();
    assert_eq!(r["stored"], json!(true));
    assert!(r.to_string().len() <= 4096);
    assert!(r["more"]
        .as_str()
        .unwrap()
        .contains(r["id"].as_str().unwrap()));
}

#[test]
fn intent_picks_matching_lines_from_the_middle_of_the_output() {
    let f = fix();
    let cmd = "seq 1 25000; echo 'order-cancel x'; seq 1 25000";
    let r = run(&f, &f.store, sh_intent(cmd, "order-cancel")).unwrap();
    assert!(r["excerpt"].as_str().unwrap().contains("order-cancel x"));
    let none = run(&f, &f.store, sh(cmd)).unwrap();
    assert!(!none["excerpt"].as_str().unwrap().contains("order-cancel x"));
}

#[test]
fn intent_without_a_match_falls_back_to_head_errors_tail() {
    let f = fix();
    let r = run(
        &f,
        &f.store,
        sh_intent("seq 1 25000; echo 'Error: boom'; seq 25001 50000", "zzzqqq"),
    )
    .unwrap();
    let ex = r["excerpt"].as_str().unwrap();
    assert!(ex.starts_with("1\n2\n"));
    assert!(ex.find("Error: boom").unwrap() > ex.find("\n20\n").unwrap());
    assert!(ex.find("50000").unwrap() > ex.find("Error: boom").unwrap());
}

/// A store whose put fails (what a null put was in the TS test).
struct NoPut<'a>(&'a Store);

impl ToolStore for NoPut<'_> {
    fn put(&self, _: &Put) -> anyhow::Result<PutResult> {
        anyhow::bail!("cannot store")
    }
    fn search(&self, q: &str, o: &FindOpts) -> anyhow::Result<FindResult> {
        self.0.search(q, o)
    }
    fn record_usage(&self, s: &str, t: &str, a: i64, b: i64) -> anyhow::Result<()> {
        self.0.record_usage(s, t, a, b)
    }
}

#[test]
fn null_store_large_output_is_not_stored_and_reply_stays_small() {
    let f = fix();
    let r = run(&f, &NoPut(&f.store), sh("seq 1 50000")).unwrap();
    assert_eq!(r["stored"], json!(false));
    assert!(r.get("more").is_none());
    assert!(r.get("id").is_none());
    assert!(r.to_string().len() <= 4096);
    assert!(!r["excerpt"].as_str().unwrap().is_empty());
    assert_eq!(
        f.store
            .search("49999", &FindOpts::default())
            .unwrap()
            .hits
            .len(),
        0
    );
}

#[test]
fn background_child_holding_the_pipes_does_not_cause_a_timeout() {
    let f = fix();
    let t = std::time::Instant::now();
    let r = run(&f, &f.store, sh("sleep 30 & echo done")).unwrap();
    assert_eq!(r["exit_code"], json!(0));
    assert!(r["excerpt"].as_str().unwrap().contains("done"));
    assert!(t.elapsed().as_millis() < 2000);
}

#[test]
fn error_lines_are_kept_without_an_intent() {
    let f = fix();
    let r = run(
        &f,
        &f.store,
        sh("seq 1 30000; echo 'Error: boom'; seq 1 30000"),
    )
    .unwrap();
    assert!(r["excerpt"].as_str().unwrap().contains("Error: boom"));
}

#[test]
fn exit_code_is_reported() {
    let f = fix();
    assert_eq!(
        run(&f, &f.store, sh("exit 3")).unwrap()["exit_code"],
        json!(3)
    );
}

#[test]
fn secret_files_are_refused() {
    let f = fix();
    assert!(run(&f, &f.store, sh("cat .env"))
        .unwrap_err()
        .contains("từ chối: file chứa secret"));
    assert!(run(&f, &f.store, sh("cat id_rsa"))
        .unwrap_err()
        .contains("từ chối"));
}

#[test]
fn timeout_kills_the_command_and_reports_124() {
    let f = fix();
    let r = run(
        &f,
        &f.store,
        json!({"language": "shell", "code": "sleep 30", "timeout_ms": 300}),
    )
    .unwrap();
    assert_eq!(r["exit_code"], json!(124));
}

/// A store whose search throws.
struct BrokenFind<'a>(&'a Store);

impl ToolStore for BrokenFind<'_> {
    fn put(&self, o: &Put) -> anyhow::Result<PutResult> {
        self.0.put(o)
    }
    fn search(&self, _: &str, _: &FindOpts) -> anyhow::Result<FindResult> {
        anyhow::bail!("db busy")
    }
    fn record_usage(&self, s: &str, t: &str, a: i64, b: i64) -> anyhow::Result<()> {
        self.0.record_usage(s, t, a, b)
    }
}

#[test]
fn a_throwing_find_falls_back_to_head_errors_tail_without_losing_output() {
    let f = fix();
    let r = run(
        &f,
        &BrokenFind(&f.store),
        sh_intent(
            "seq 1 25000; echo 'order-cancel x'; seq 1 25000",
            "order-cancel",
        ),
    )
    .unwrap();
    assert_eq!(r["stored"], json!(true));
    assert!(r["excerpt"].as_str().unwrap().starts_with("1\n2\n"));
    assert!(r["excerpt"].as_str().unwrap().contains("25000"));
}

/// A store that records the label it was given and stores nothing.
struct Spy<'a>(&'a Mutex<String>);

impl ToolStore for Spy<'_> {
    fn put(&self, o: &Put) -> anyhow::Result<PutResult> {
        *self.0.lock().unwrap() = o.label.to_string();
        anyhow::bail!("spy stores nothing")
    }
    fn search(&self, _: &str, _: &FindOpts) -> anyhow::Result<FindResult> {
        Ok(FindResult {
            hits: vec![],
            next: None,
        })
    }
    fn record_usage(&self, _: &str, _: &str, _: i64, _: i64) -> anyhow::Result<()> {
        Ok(())
    }
}

#[test]
fn a_short_label_language_fingerprint_first_line_masked_and_cut_by_the_store_is_passed_to_the_store_never_the_whole_command(
) {
    let f = fix();
    let seen = Mutex::new(String::new());
    let cmd = format!("echo {}; seq 1 5000", "a".repeat(300));
    run(&f, &Spy(&seen), sh(&cmd)).unwrap();
    let seen = seen.lock().unwrap().clone();
    let re = regex::Regex::new(r"^hub_exec shell \[[0-9a-f]{8}\] echo a+").unwrap();
    assert!(re.is_match(&seen), "{seen}");
    assert_ne!(seen, cmd); // the store masks, then cuts it to 150 chars (see final_fixes.rs)
}
