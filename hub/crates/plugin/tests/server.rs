//! Port of tests/plugin-server.test.ts
//! The case about hooks.json / .mcp.json wiring reads the registration files of the plugin (the binary `bin/ctxhub`); `CTXHUB_PLUGIN_DIR` points it at another plugin folder.
mod common;

use common::{binary, context_of, git, prompt, run_ctxhub, session_start, FEATURE, ORIGIN};
use ctxhub_plugin::config::{read_config_in, HubConfig, Mode};
use ctxhub_plugin::server::{ensure_server, EnsureOutcome};
use ctxhub_server::local::{init, InitOptions};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// `CTXHUB_CONFIG_DIR` is process-wide; the tests that set it take turns.
static ENV: Mutex<()> = Mutex::new(());

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn healthy(port: u16) -> bool {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_millis(500)))
        .http_status_as_error(false)
        .proxy(None)
        .build()
        .into();
    agent
        .get(format!("http://127.0.0.1:{port}/health"))
        .call()
        .is_ok_and(|r| r.status().is_success())
}

/// Pids listening on `port`, and the lsof text.
fn listeners(port: u16) -> (Vec<u32>, String) {
    let spec = format!("-iTCP:{port}");
    let text = String::from_utf8_lossy(
        &Command::new("lsof")
            .args(["-nP", &spec, "-sTCP:LISTEN"])
            .output()
            .unwrap()
            .stdout,
    )
    .into_owned();
    let pids = String::from_utf8_lossy(
        &Command::new("lsof")
            .args(["-t", &spec, "-sTCP:LISTEN"])
            .output()
            .unwrap()
            .stdout,
    )
    .lines()
    .filter_map(|l| l.trim().parse().ok())
    .collect();
    (pids, text)
}

/// A hub that `init` has set up in temporary dirs, with its server not running; whatever listens on its port is killed when it drops.
struct LocalHub {
    _lock: MutexGuard<'static, ()>,
    saved: Option<std::ffi::OsString>,
    _dirs: Vec<tempfile::TempDir>,
    config_dir: PathBuf,
    data_dir: PathBuf,
    port: u16,
    token: String,
    cfg: HubConfig,
}

impl LocalHub {
    fn new() -> LocalHub {
        let lock = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let saved = std::env::var_os("CTXHUB_CONFIG_DIR");
        let (cfg_dir, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (config_dir, data_dir) = (
            std::fs::canonicalize(cfg_dir.path()).unwrap(),
            std::fs::canonicalize(data.path()).unwrap(),
        );
        std::env::set_var("CTXHUB_CONFIG_DIR", &config_dir);
        let port = free_port();
        let report = init(&InitOptions {
            data_dir: &data_dir,
            config_dir: &config_dir,
            owner: "hai",
            port: Some(port),
            install_dir: binary().parent().unwrap(),
        })
        .unwrap();
        let cfg = read_config_in(&config_dir).unwrap();
        LocalHub {
            _lock: lock,
            saved,
            _dirs: vec![cfg_dir, data],
            config_dir,
            data_dir,
            port,
            token: report.token,
            cfg,
        }
    }
}

impl Drop for LocalHub {
    fn drop(&mut self) {
        for pid in listeners(self.port)
            .0
            .into_iter()
            .filter(|p| *p != std::process::id())
        {
            let _ = Command::new("kill").arg(pid.to_string()).status();
        }
        match &self.saved {
            Some(v) => std::env::set_var("CTXHUB_CONFIG_DIR", v),
            None => std::env::remove_var("CTXHUB_CONFIG_DIR"),
        }
    }
}

fn started_pid(o: EnsureOutcome) -> u32 {
    match o {
        EnsureOutcome::Started { pid } => pid,
        other => panic!("expected Started, got {other:?}"),
    }
}

#[test]
fn ensure_server_starts_a_local_server_bound_to_127_0_0_1() {
    let h = LocalHub::new();
    assert!(!healthy(h.port));
    started_pid(ensure_server(&h.cfg, binary()).unwrap());
    assert!(healthy(h.port));
    let (_, text) = listeners(h.port);
    assert!(text.contains(&format!("127.0.0.1:{}", h.port)), "{text}");
    assert!(!text.contains(&format!("*:{}", h.port)), "{text}");
    // already up: answers Running without starting a second one
    assert_eq!(
        ensure_server(&h.cfg, binary()).unwrap(),
        EnsureOutcome::Running
    );
    assert_eq!(listeners(h.port).0.len(), 1);
}

#[test]
fn ensure_server_never_starts_a_server_in_remote_mode() {
    let h = LocalHub::new();
    let cfg = HubConfig {
        mode: Mode::Remote,
        ..h.cfg.clone()
    };
    assert!(matches!(
        ensure_server(&cfg, binary()).unwrap(),
        EnsureOutcome::Failed(_)
    ));
    std::thread::sleep(Duration::from_millis(300));
    assert!(!healthy(h.port));
    assert_eq!(listeners(h.port).0.len(), 0);
}

#[test]
fn ensure_server_does_not_start_anything_when_the_address_is_not_this_machine_or_there_is_no_data_dir(
) {
    let h = LocalHub::new();
    let away = HubConfig {
        server_url: format!("http://192.0.2.1:{}", h.port),
        ..h.cfg.clone()
    };
    assert!(matches!(
        ensure_server(&away, binary()).unwrap(),
        EnsureOutcome::Failed(_)
    ));
    let no_data = HubConfig {
        data_dir: None,
        ..h.cfg.clone()
    };
    assert!(matches!(
        ensure_server(&no_data, binary()).unwrap(),
        EnsureOutcome::Failed(_)
    ));
    std::thread::sleep(Duration::from_millis(200));
    assert!(!healthy(h.port));
}

#[test]
fn ensure_server_gives_up_when_the_port_is_held_by_something_that_is_not_the_hub() {
    use std::io::{Read, Write};
    let h = LocalHub::new();
    let stranger = std::net::TcpListener::bind(("127.0.0.1", h.port)).unwrap();
    let t = std::thread::spawn(move || {
        for s in stranger.incoming() {
            let Ok(mut s) = s else { break };
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf);
            let _ = s.write_all(
                b"HTTP/1.1 404 Not Found\r\ncontent-length: 4\r\nconnection: close\r\n\r\nnope",
            );
        }
    });
    let out = ensure_server(&h.cfg, binary()).unwrap();
    assert!(matches!(out, EnsureOutcome::Failed(_)), "{out:?}");
    drop(t); // the thread ends with the test process
}

#[test]
fn two_ensure_server_calls_at_once_leave_one_server() {
    let h = LocalHub::new();
    let (a, b) = std::thread::scope(|s| {
        let x = s.spawn(|| ensure_server(&h.cfg, binary()).unwrap());
        let y = s.spawn(|| ensure_server(&h.cfg, binary()).unwrap());
        (x.join().unwrap(), y.join().unwrap())
    });
    assert!(
        matches!(a, EnsureOutcome::Started { .. } | EnsureOutcome::Running),
        "{a:?}"
    );
    assert!(
        matches!(b, EnsureOutcome::Started { .. } | EnsureOutcome::Running),
        "{b:?}"
    );
    assert_eq!(listeners(h.port).0.len(), 1);
}

#[test]
fn concurrent_hooks_start_one_server() {
    let h = LocalHub::new();
    // a copy of the binary inside the temp dir, so that the process list can be scoped to this test by its command line
    let bin = h.config_dir.join("ctxhub");
    std::fs::copy(binary(), &bin).unwrap();
    let outcomes: Vec<EnsureOutcome> = std::thread::scope(|s| {
        let all: Vec<_> = (0..8)
            .map(|_| s.spawn(|| ensure_server(&h.cfg, &bin).unwrap()))
            .collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let started = outcomes
        .iter()
        .filter(|o| matches!(o, EnsureOutcome::Started { .. }))
        .count();
    let running = outcomes
        .iter()
        .filter(|o| **o == EnsureOutcome::Running)
        .count();
    assert_eq!((started, running), (1, 7), "{outcomes:?}");
    let pattern = format!("{} serve", bin.display());
    let found = Command::new("pgrep")
        .args(["-f", &pattern])
        .output()
        .unwrap();
    let pids: Vec<u32> = String::from_utf8_lossy(&found.stdout)
        .lines()
        .filter_map(|l| l.trim().parse().ok())
        .collect();
    assert_eq!(pids.len(), 1, "{pids:?}");
    for outcome in &outcomes {
        if let EnsureOutcome::Started { pid } = outcome {
            assert_eq!(pids, vec![*pid]);
        }
    }
    assert_eq!(listeners(h.port).0, pids);
}

#[test]
fn hooks_json_wires_eight_events_to_the_right_scripts() {
    let plugin = std::env::var_os("CTXHUB_PLUGIN_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugin"));
    let read = |p: &Path| -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(plugin.join(p)).unwrap()).unwrap()
    };
    let hooks = read(Path::new("hooks/hooks.json"))["hooks"].clone();
    let mut events: Vec<&String> = hooks.as_object().unwrap().keys().collect();
    events.sort();
    assert_eq!(
        events,
        [
            "PostToolUse",
            "PostToolUseFailure",
            "PreCompact",
            "PreToolUse",
            "SessionEnd",
            "SessionStart",
            "Stop",
            "UserPromptSubmit"
        ]
    );
    let entry = |event: &str| {
        let list = hooks[event].as_array().unwrap();
        assert_eq!(list.len(), 1, "{event}");
        assert_eq!(list[0]["hooks"].as_array().unwrap().len(), 1, "{event}");
        (list[0].get("matcher").cloned(), list[0]["hooks"][0].clone())
    };
    let via_hook = r#""${CLAUDE_PLUGIN_ROOT}/bin/ctxhub" hook --agent claude-code"#;
    for event in ["SessionStart", "UserPromptSubmit", "SessionEnd"] {
        let (matcher, hook) = entry(event);
        assert_eq!(
            (matcher, &hook["type"], &hook["command"]),
            (None, &json!("command"), &json!(via_hook)),
            "{event}"
        );
    }
    let (matcher, hook) = entry("PostToolUse");
    assert_eq!(
        (matcher, &hook["type"], &hook["command"]),
        (
            Some(json!("Read|Edit|Write|NotebookEdit|Bash|Grep|Glob|mcp__.*")),
            &json!("command"),
            &json!(via_hook)
        )
    );
    let (matcher, hook) = entry("PreToolUse");
    assert_eq!(
        (matcher, &hook["type"], &hook["command"]),
        (
            Some(json!("Bash|Read")),
            &json!("command"),
            &json!(via_hook)
        )
    );
    assert_eq!(entry("SessionEnd").1["timeout"], 5);
    let (_, stop) = entry("Stop");
    assert_eq!(
        (&stop["type"], &stop["command"], &stop["timeout"]),
        (
            &json!("command"),
            &json!(r#""${CLAUDE_PLUGIN_ROOT}/bin/ctxhub" stop"#),
            &json!(30)
        )
    );
    for event in ["SessionStart", "UserPromptSubmit", "PostToolUse"] {
        assert!(entry(event).1["timeout"].as_u64().unwrap() <= 5, "{event}");
    }
    assert_eq!(
        read(Path::new(".mcp.json")),
        json!({"mcpServers": {"context-hub": {"command": "${CLAUDE_PLUGIN_ROOT}/bin/ctxhub", "args": ["bridge"]}}})
    );
    assert_eq!(
        read(Path::new(".claude-plugin/plugin.json"))["version"],
        "1.0.0"
    );
}

#[test]
fn session_start_with_the_server_down_starts_it_and_the_next_prompt_gets_context() {
    let h = LocalHub::new();
    // the data the hub holds, written while the server is not running: a hub on another port over the same data dir
    {
        let store =
            std::sync::Arc::new(ctxhub_store::Store::open(&h.data_dir.join("hub.sqlite")).unwrap());
        store.write(|c| { c.execute("INSERT INTO projects(slug, name, default_branch) VALUES ('medviet', 'M', 'main')", [])?; Ok(()) }).unwrap();
        let mut srv = common::Server::start(store, h.data_dir.clone());
        let url = format!("http://127.0.0.1:{}", srv.port);
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .proxy(None)
            .build()
            .into();
        let post = |path: &str, body: serde_json::Value| {
            agent
                .post(format!("{url}{path}"))
                .header("authorization", format!("Bearer {}", h.token))
                .header("content-type", "application/json")
                .send(body.to_string())
                .unwrap()
                .status()
                .as_u16()
        };
        assert_eq!(
            post(
                "/api/repos",
                json!({"project": "medviet", "repo": "his", "origin": ORIGIN, "conventions": "his-server", "default_branch": "main", "exclude": [], "feature_regex": ""})
            ),
            200
        );
        assert_eq!(
            post(
                "/api/note",
                json!({
                    "project": "medviet", "repo": "his", "branch": "main", "commit": "c1", "session_id": "old-1", "auto": false, "dirty": false,
                    "refs": {"files": ["F1.cs"], "symbols": [], "features": [FEATURE], "tickets": []},
                    "sections": {"doing": format!("Làm xong {FEATURE} từ trước"), "done": "", "decisions": "", "abandoned": "", "pointers": "", "next": ""},
                })
            ),
            200
        );
        srv.stop();
    }
    let root = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(root.path()).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["config", "user.name", "T"]);
    std::fs::write(root.join("a.txt"), "init").unwrap();
    git(&root, &["add", "--", "a.txt"]);
    git(&root, &["commit", "-q", "-m", "init"]);
    git(&root, &["remote", "add", "origin", ORIGIN]);

    let workdir = tempfile::tempdir().unwrap();
    let config_dir = h.config_dir.to_string_lossy().into_owned();
    let work = workdir.path().to_string_lossy().into_owned();
    let run = |input: &serde_json::Value| {
        run_ctxhub(
            &["hook", "--agent", "claude-code"],
            &input.to_string(),
            &[
                ("CTXHUB_CONFIG_DIR", &config_dir),
                ("CTXHUB_WORKDIR", &work),
            ],
        )
    };

    assert!(!healthy(h.port));
    let first = run(&session_start(&root, "s1", "startup"));
    assert_eq!(first.code, 0);
    assert!(healthy(h.port)); // the hook started it
    assert_eq!(h.cfg.mode, Mode::Local);

    let next = run(&prompt(
        &root,
        &format!("Sửa tiếp {FEATURE} giúp tôi"),
        "s1",
    ));
    assert_eq!(next.code, 0);
    assert!(context_of(&next.stdout)
        .unwrap()
        .contains(&format!("Làm xong {FEATURE} từ trước")));

    // let the index job that session start began finish before the dirs go
    let deadline = Instant::now() + Duration::from_secs(20);
    while !Path::new(&work).join("last-index.json").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn ensure_server_reports_an_unmigrated_bun_hub_and_starts_nothing() {
    let h = LocalHub::new();
    let db = h.data_dir.join("hub.sqlite");
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(h.data_dir.join(format!("hub.sqlite{ext}")));
    }
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch(include_str!("../../store/tests/fixtures/bun-schema.sql"))
        .unwrap();
    drop(c);
    let outcome = ensure_server(&h.cfg, binary()).unwrap();
    assert!(!healthy(h.port), "no server answers on an unmigrated hub");
    match outcome {
        EnsureOutcome::Failed(why) => assert!(why.contains("ctxhub admin migrate"), "{why}"),
        other => panic!("expected Failed naming admin migrate, got {other:?}"),
    }
}
