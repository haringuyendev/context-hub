//! Port of tests/plugin-bridge.test.ts
//! The TS cases run the bridge as a process; so do these (the built `ctxhub bridge`). Task 26's own cases follow: the merged list of 15 + 9 tools,
//! a forwarded call, a local tool that never reaches the hub, the server started when it is down. (The reply paths of `call_hub_tool` are in
//! tests/hub_call.rs: they set the process environment, which these tests must not share.)
#[path = "common/bridge.rs"]
mod bridge;
mod common;
#[path = "common/sdk.rs"]
mod sdk;

use bridge::{initialize, BridgeProc};
use common::{binary, TestHub};
use ctxhub_plugin::local_tools::TOOLS;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn dir(prefix: &str) -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::Builder::new().prefix(prefix).tempdir().unwrap();
    let p = std::fs::canonicalize(d.path()).unwrap();
    (d, p)
}

fn list_msg(id: u64) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/list"})
}

fn names(list: &Value) -> Vec<String> {
    list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

fn local_names() -> Vec<String> {
    TOOLS.iter().map(|t| t.name.to_string()).collect()
}

#[test]
fn bridge_lists_23_tools_over_stdio() {
    let hub = TestHub::new();
    let (_w, work) = dir("ctxhub-bridge-work-");
    let mut b = BridgeProc::start(binary(), &hub.config_dir, &work);
    let init = b.ask(&initialize());
    assert_eq!(init["id"], json!(1));
    assert!(!init["result"]["serverInfo"].is_null());
    b.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string()); // a notification: no answer line
    let list = b.ask(&list_msg(2));
    assert_eq!(list["id"], json!(2));
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 24);
}

#[test]
fn bridge_answers_a_malformed_line_with_a_parse_error_and_keeps_going() {
    let hub = TestHub::new();
    let (_w, work) = dir("ctxhub-bridge-work-");
    let mut b = BridgeProc::start(binary(), &hub.config_dir, &work);
    b.send("{not json");
    let bad: Value = serde_json::from_str(&b.next_line(15).unwrap()).unwrap();
    assert_eq!(bad["error"]["code"], json!(-32700));
    assert!(bad["id"].is_null());
    assert_eq!(
        b.ask(&list_msg(7))["result"]["tools"]
            .as_array()
            .unwrap()
            .len(),
        24
    );
}

#[test]
fn bridge_returns_a_json_rpc_error_when_the_hub_is_unreachable_and_does_not_exit() {
    let token = "tok-secret-1";
    let dead = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let (_c, cfg) = dir("ctxhub-bridge-cfg-");
    let (_w, work) = dir("ctxhub-bridge-work-");
    // remote mode: the bridge must not try to start anything, only report
    std::fs::write(cfg.join("config.json"), json!({"server_url": format!("http://127.0.0.1:{dead}"), "mode": "remote", "install_dir": "/nonexistent"}).to_string()).unwrap();
    std::fs::write(cfg.join("token"), token).unwrap();
    let mut b = BridgeProc::start(binary(), &cfg, &work);
    let first = b.ask(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "hub", "arguments": {}}}));
    assert_eq!(first["id"], json!(1));
    assert!(first["error"]["code"].as_i64().unwrap() < 0);
    assert!(first["error"]["message"].as_str().unwrap().contains("hub"));
    assert!(!first.to_string().contains(token));
    let second = b.ask(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "hub", "arguments": {}}}));
    assert_eq!(second["id"], json!(2));
    assert!(!second["error"].is_null());
    assert!(b.child.try_wait().unwrap().is_none()); // still running
}

// ---- Task 26

#[test]
fn lists_server_and_local_tools() {
    let hub = TestHub::new();
    let (_w, work) = dir("ctxhub-bridge-work-");
    let mut b = BridgeProc::start(binary(), &hub.config_dir, &work);
    let all = names(&b.ask(&list_msg(1)));
    assert_eq!(all.len(), 24);
    let (server, local) = all.split_at(15);
    assert_eq!(local, local_names().as_slice());
    assert!(
        server.contains(&"hub".to_string()) && server.contains(&"fast_search".to_string()),
        "{server:?}"
    );
    assert!(server.iter().all(|n| !local.contains(n)));
}

type Seen = Arc<Mutex<Vec<(Option<String>, Value)>>>;

/// A stand-in hub that records what it saw on /mcp and answers every call with `from hub`.
fn fake_hub() -> (sdk::FakeHttp, Seen) {
    let seen: Seen = Arc::new(Mutex::new(vec![]));
    let log = seen.clone();
    let hub = sdk::FakeHttp::start(move |req| {
        if req.path != "/mcp" {
            return Some(sdk::json_response(&json!({"ok": true})));
        }
        let body: Value = serde_json::from_str(&req.body).unwrap_or(Value::Null);
        log.lock().unwrap().push((req.auth.clone(), body.clone()));
        Some(sdk::json_response(
            &json!({"jsonrpc": "2.0", "id": body["id"], "result": {"content": [{"type": "text", "text": "from hub"}]}}),
        ))
    });
    (hub, seen)
}

fn remote_config(cfg: &Path, url: &str) {
    std::fs::write(
        cfg.join("config.json"),
        json!({"server_url": url, "mode": "remote", "install_dir": ""}).to_string(),
    )
    .unwrap();
    std::fs::write(cfg.join("token"), "tok-test").unwrap();
}

#[test]
fn forwards_call_to_server() {
    let (hub, seen) = fake_hub();
    let (_c, cfg) = dir("ctxhub-bridge-cfg-");
    let (_w, work) = dir("ctxhub-bridge-work-");
    remote_config(&cfg, &hub.url());
    let mut b = BridgeProc::start(binary(), &cfg, &work);
    let call = json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "hub", "arguments": {"mode": "find", "q": "x"}}});
    let r = b.ask(&call);
    assert_eq!(r["id"], json!(5));
    assert_eq!(r["result"]["content"][0]["text"], json!("from hub"));
    assert!(!r.to_string().contains("tok-test"));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0.as_deref(), Some("Bearer tok-test"));
    assert_eq!(seen[0].1, call); // the line goes through as it came
}

#[test]
fn local_tool_never_hits_server() {
    let (hub, seen) = fake_hub();
    let (_c, cfg) = dir("ctxhub-bridge-cfg-");
    let (_w, work) = dir("ctxhub-bridge-work-");
    remote_config(&cfg, &hub.url());
    let mut b = BridgeProc::start(binary(), &cfg, &work);
    std::fs::write(work.join("hi.txt"), "hello-local\n").unwrap();
    let r = b.ask(&json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "hub_exec", "arguments": {"language": "shell", "code": "cat hi.txt"}}}));
    assert_eq!(r["id"], json!(3));
    assert!(
        r["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("hello-local"),
        "{r}"
    );
    let s = b.ask(&json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "hub_stats", "arguments": {}}}));
    assert!(s["result"]["content"][0]["text"].is_string(), "{s}");
    assert_eq!(seen.lock().unwrap().len(), 0);
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn listeners(port: u16) -> Vec<u32> {
    let spec = format!("-iTCP:{port}");
    String::from_utf8_lossy(
        &Command::new("lsof")
            .args(["-t", &spec, "-sTCP:LISTEN"])
            .output()
            .unwrap()
            .stdout,
    )
    .lines()
    .filter_map(|l| l.trim().parse().ok())
    .collect()
}

/// Kills the `<binary> serve` process that listens on `port` when the test ends, also when an assertion fails: the server the bridge started
/// must not outlive the test. A listener with any other command line is not ours and is left alone.
struct KillOurServer(u16);

impl Drop for KillOurServer {
    fn drop(&mut self) {
        let ours = format!("{} serve", binary().display());
        for pid in listeners(self.0) {
            let command = String::from_utf8_lossy(
                &Command::new("ps")
                    .args(["-o", "command=", "-p", &pid.to_string()])
                    .output()
                    .unwrap()
                    .stdout,
            )
            .trim()
            .to_string();
            if command == ours {
                let _ = Command::new("kill").args(["-9", &pid.to_string()]).status();
            }
        }
    }
}

#[test]
fn starts_server_when_down() {
    let (_c, cfg) = dir("ctxhub-bridge-cfg-");
    let (_d, data) = dir("ctxhub-bridge-data-");
    let (_w, work) = dir("ctxhub-bridge-work-");
    let port = free_port();
    ctxhub_server::local::init(&ctxhub_server::local::InitOptions {
        data_dir: &data,
        config_dir: &cfg,
        owner: "hai",
        port: Some(port),
        install_dir: binary().parent().unwrap(),
    })
    .unwrap();
    assert!(listeners(port).is_empty());
    let _kill_server = KillOurServer(port); // after the assert: from here on a listener on the port is the one the bridge started
    let mut b = BridgeProc::start(binary(), &cfg, &work);
    let all = names(&b.ask(&list_msg(1)));
    assert_eq!(all.len(), 24, "{all:?}");
    let pids = listeners(port);
    assert_eq!(pids.len(), 1, "{pids:?}");
    // the bridge is long-lived: the server it spawned must be reaped when it exits, not left a zombie
    let pid = pids[0].to_string();
    let _ = Command::new("kill").args(["-9", &pid]).status();
    let started = Instant::now();
    loop {
        let stat = String::from_utf8_lossy(
            &Command::new("ps")
                .args(["-o", "stat=", "-p", &pid])
                .output()
                .unwrap()
                .stdout,
        )
        .trim()
        .to_string();
        if stat.is_empty() {
            break;
        }
        assert!(
            !stat.starts_with('Z') || started.elapsed() < Duration::from_secs(3),
            "the server is a zombie: {stat}"
        );
        if !stat.starts_with('Z') && started.elapsed() > Duration::from_secs(3) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
#[ignore = "records the idle RSS of the bridge (no threshold); run with --ignored --nocapture to read the number"]
fn records_idle_rss() {
    let (hub, _seen) = fake_hub();
    let (_c, cfg) = dir("ctxhub-bridge-cfg-");
    let (_w, work) = dir("ctxhub-bridge-work-");
    remote_config(&cfg, &hub.url());
    let mut b = BridgeProc::start(binary(), &cfg, &work);
    b.ask(&initialize());
    std::thread::sleep(Duration::from_secs(2));
    let pid = b.child.id().to_string();
    let rss = String::from_utf8_lossy(
        &Command::new("ps")
            .args(["-o", "rss=", "-p", &pid])
            .output()
            .unwrap()
            .stdout,
    )
    .trim()
    .parse::<u64>()
    .unwrap();
    println!("bridge idle RSS: {rss} KB");
}
