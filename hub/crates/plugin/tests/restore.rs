//! Port of tests/local-backup.test.ts, the case "restore then session start works with an empty config dir", through the real Rust hook
//! (the other cases are in crates/server/tests/local_backup.rs, whose stand-in for this case reads the hub's own answer instead).
mod common;

use common::{git, run_ctxhub, Server, ORIGIN};
use ctxhub_server::local::{init, restore, InitOptions, RestoreOptions};
use ctxhub_store::backup::backup;
use ctxhub_store::Store;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

fn post(url: &str, token: &str, body: &Value) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let mut res = agent
        .post(url)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .send(body.to_string().into_bytes())
        .unwrap();
    assert_eq!(
        res.status().as_u16(),
        200,
        "{url}: {}",
        res.body_mut().read_to_string().unwrap_or_default()
    );
}

#[test]
fn restore_then_session_start_works_with_an_empty_config_dir() {
    let root = tempfile::tempdir().unwrap();
    let root_path = std::fs::canonicalize(root.path()).unwrap();
    // the old machine: a hub with the enrolled repo and one unfinished note
    let old_config = root_path.join("cfg");
    let data_dir = root_path.join("hub data");
    let report = init(&InitOptions {
        data_dir: &data_dir,
        config_dir: &old_config,
        owner: "hai",
        port: Some(7777),
        install_dir: Path::new("/nonexistent"),
    })
    .unwrap();
    {
        let store = Arc::new(Store::open(&data_dir.join("hub.sqlite")).unwrap());
        let server = Server::start(store, data_dir.clone());
        let url = format!("http://127.0.0.1:{}", server.port);
        post(
            &format!("{url}/api/repos"),
            &report.token,
            &json!({"project": "example", "repo": "his", "origin": ORIGIN, "conventions": "his-server", "default_branch": "main", "exclude": []}),
        );
        post(
            &format!("{url}/api/note"),
            &report.token,
            &json!({
                "project": "example", "repo": "his", "branch": "main", "commit": "c1", "session_id": "sess-7", "auto": false, "dirty": false,
                "refs": {"files": [], "symbols": [], "features": [], "tickets": []},
                "sections": {"doing": "Đang làm dở số 7", "done": "xong", "decisions": "", "abandoned": "", "pointers": "", "next": "Bước tiếp theo số 7"},
            }),
        );
    }
    let file = root_path.join("bak").join("hub.tar.gz");
    backup(&data_dir, &file).unwrap();

    // a new machine: nothing but the backup file; reserve a free port for the restored server
    let port = {
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        probe.local_addr().unwrap().port()
    };
    let new_config = root_path.join("cfg-new");
    std::fs::create_dir_all(&new_config).unwrap();
    assert_eq!(std::fs::read_dir(&new_config).unwrap().count(), 0);
    let target = root_path.join("new-hub").join("restored hub");
    restore(
        &file,
        &RestoreOptions {
            data_dir: &target,
            config_dir: &new_config,
            owner: None,
            port: Some(port),
            install_dir: Path::new("/nonexistent"),
        },
    )
    .unwrap();
    let _server = Server::start_at(
        Arc::new(Store::open(&target.join("hub.sqlite")).unwrap()),
        target.clone(),
        port,
    );

    // clone the repo that was enrolled on the old machine: its origin is all the new hub needs
    let source = root_path.join("source");
    std::fs::create_dir_all(&source).unwrap();
    git(&source, &["init", "-q", "-b", "main"]);
    git(&source, &["config", "user.email", "t@example.com"]);
    git(&source, &["config", "user.name", "T"]);
    std::fs::write(source.join("a.txt"), "a").unwrap();
    git(&source, &["add", "a.txt"]);
    git(&source, &["commit", "-q", "-m", "init"]);
    let clone = root_path.join("clone").join("his");
    std::fs::create_dir_all(clone.parent().unwrap()).unwrap();
    git(
        &source,
        &[
            "clone",
            "-q",
            &source.to_string_lossy(),
            &clone.to_string_lossy(),
        ],
    );
    git(&clone, &["remote", "set-url", "origin", ORIGIN]);

    let work = root_path.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let input = json!({"session_id": "s1", "cwd": clone.to_string_lossy(), "hook_event_name": "SessionStart", "source": "startup"});
    let plugin_root = common::repo_root().join("plugin");
    let run = run_ctxhub(
        &["hook", "--agent", "claude-code"],
        &input.to_string(),
        &[
            ("CTXHUB_CONFIG_DIR", &new_config.to_string_lossy()),
            ("CTXHUB_WORKDIR", &work.to_string_lossy()),
            ("CLAUDE_PLUGIN_ROOT", &plugin_root.to_string_lossy()),
        ],
    );
    assert_eq!(run.code, 0, "{}", run.stderr);
    let out: Value =
        serde_json::from_str(&run.stdout).unwrap_or_else(|_| panic!("no hook output: {:?}", run));
    let context = out["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(context.contains("Đang làm dở số 7"), "{context}");
}
