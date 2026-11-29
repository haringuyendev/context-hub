//! Port of tests/plugin-tool-index.test.ts
//! The TS cases go through the bridge process; here they call `local_tools::call` (hub_index to store, hub_find_output to read back). "listed" is the
//! catalogue (`TOOLS`), the bridge's tools/list is Task 26's.
#[path = "common/sdk.rs"]
mod sdk;

use ctxhub_plugin::local_tools::{call, is_local_tool, LocalCtx, TOOLS};
use serde_json::{json, Value};
use std::path::PathBuf;

struct Fix {
    _env: sdk::EnvGuard,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
    work: PathBuf,
    ctx: LocalCtx,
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
    std::fs::write(
        cfg.join("config.json"),
        json!({"server_url": "http://127.0.0.1:1", "mode": "remote", "install_dir": ""})
            .to_string(),
    )
    .unwrap();
    std::fs::create_dir_all(cfg.join("home").join(".claude")).unwrap();
    let env = sdk::EnvGuard::new(&cfg, &cfg.join("home"));
    let ctx = LocalCtx::new(&work, &work, "s").with_store_dir(cfg.join("sandbox"));
    Fix {
        _env: env,
        _dirs: (c, w),
        work,
        ctx,
    }
}

impl Fix {
    fn call(&self, name: &str, args: Value) -> Value {
        call(name, &args, &self.ctx).unwrap()
    }
}

fn text(r: &Value) -> String {
    r["content"][0]["text"].as_str().unwrap().to_string()
}

fn is_error(r: &Value) -> bool {
    r["isError"] == json!(true)
}

#[test]
fn index_a_project_file_and_find_it() {
    let f = fix();
    std::fs::create_dir(f.work.join("docs")).unwrap();
    std::fs::write(
        f.work.join("docs").join("a.md"),
        "# A\nthe unique-word-a lives here\n",
    )
    .unwrap();
    let r: Value = serde_json::from_str(&text(
        &f.call("hub_index", json!({"path": "docs/a.md", "label": "a"})),
    ))
    .unwrap();
    assert!(r["chunks"].as_u64().unwrap() > 0);
    assert!(r["bytes"].as_u64().unwrap() > 0);
    assert!(r["id"].is_string());
    assert_eq!(r["label"], json!("a"));
    assert!(
        text(&f.call("hub_find_output", json!({"q": "unique-word-a"}))).contains("unique-word-a")
    );
}

#[test]
fn text_is_indexed_and_re_indexing_the_same_label_replaces_it() {
    let f = fix();
    f.call(
        "hub_index",
        json!({"text": "first-version-zzz", "label": "note"}),
    );
    f.call(
        "hub_index",
        json!({"text": "second-version-qqq", "label": "note"}),
    );
    assert!(
        text(&f.call("hub_find_output", json!({"q": "second-version-qqq"})))
            .contains("second-version-qqq")
    );
    let first: Value = serde_json::from_str(&text(
        &f.call("hub_find_output", json!({"q": "first-version-zzz"})),
    ))
    .unwrap();
    assert_eq!(first["output"]["hits"], json!([]));
}

#[test]
fn refuses_outside_paths_secrets_binaries_directories_missing_files() {
    let f = fix();
    std::fs::write(f.work.join(".env"), "TOKEN=abc").unwrap();
    std::fs::write(f.work.join("bin.dat"), [1u8, 2, 0, 3, 4]).unwrap();
    std::fs::create_dir(f.work.join("d")).unwrap();
    for path in ["/etc/hosts", ".env", "bin.dat", "d", "nope.txt"] {
        assert!(
            is_error(&f.call("hub_index", json!({"path": path, "label": "x"}))),
            "{path}"
        );
    }
}

#[test]
fn refuses_a_symlink_that_leaves_the_project_and_a_secret_behind_a_symlink() {
    let f = fix();
    let outside = tempfile::Builder::new()
        .prefix("ctxhub-out-")
        .tempdir()
        .unwrap();
    std::fs::write(outside.path().join("x.txt"), "outside").unwrap();
    std::os::unix::fs::symlink(outside.path().join("x.txt"), f.work.join("link.txt")).unwrap();
    std::fs::write(f.work.join("id_rsa"), "key").unwrap();
    std::os::unix::fs::symlink(f.work.join("id_rsa"), f.work.join("innocent.txt")).unwrap();
    assert!(is_error(
        &f.call("hub_index", json!({"path": "link.txt", "label": "x"}))
    ));
    assert!(is_error(&f.call(
        "hub_index",
        json!({"path": "innocent.txt", "label": "x"})
    )));
}

#[test]
fn needs_exactly_one_of_path_text_and_a_label() {
    let f = fix();
    std::fs::write(f.work.join("a.txt"), "x").unwrap();
    assert!(is_error(&f.call("hub_index", json!({"label": "x"}))));
    assert!(is_error(&f.call(
        "hub_index",
        json!({"path": "a.txt", "text": "y", "label": "x"})
    )));
    assert!(is_error(&f.call("hub_index", json!({"text": "y"}))));
    assert!(is_error(
        &f.call("hub_index", json!({"text": "y", "label": "  "}))
    ));
}

#[test]
fn secrets_in_the_content_are_masked_in_the_store() {
    let f = fix();
    f.call(
        "hub_index",
        json!({"text": "password = hunter2hunter2hunter2\nmarker-line", "label": "s"}),
    );
    let found = text(&f.call("hub_find_output", json!({"q": "marker-line"})));
    assert!(!found.contains("hunter2hunter2"), "{found}");
    assert!(found.contains("REDACTED"), "{found}");
}

#[test]
fn a_file_over_50_mb_is_refused() {
    let f = fix();
    std::fs::write(f.work.join("big.txt"), vec![97u8; 50 * 1024 * 1024 + 1]).unwrap();
    assert!(is_error(
        &f.call("hub_index", json!({"path": "big.txt", "label": "big"}))
    ));
}

#[test]
fn hub_index_and_hub_fetch_are_listed_neither_has_read_only_hint() {
    for n in ["hub_index", "hub_fetch"] {
        assert!(is_local_tool(n), "{n}");
        assert!(
            TOOLS
                .iter()
                .find(|t| t.name == n)
                .unwrap()
                .annotations
                .is_none(),
            "{n}"
        );
    }
}
