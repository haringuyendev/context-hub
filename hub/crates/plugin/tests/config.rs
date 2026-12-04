//! Port of tests/plugin-config.test.ts
mod common;

use ctxhub_plugin::config::{read_config_in, read_token_in, Mode};
use ctxhub_server::local::{init, InitOptions};
use serde_json::{json, Value};
use std::path::Path;

fn write(dir: &Path, fetch_allow: Value) {
    std::fs::write(
        dir.join("config.json"),
        json!({"server_url": "http://127.0.0.1:7777", "fetch_allow": fetch_allow}).to_string(),
    )
    .unwrap();
}

fn allow(dir: &Path) -> Option<Vec<String>> {
    read_config_in(dir).unwrap().fetch_allow
}

fn strs(v: &[&str]) -> Option<Vec<String>> {
    Some(v.iter().map(|s| s.to_string()).collect())
}

#[test]
fn lower_cases_trims_and_strips_a_trailing_dot() {
    let d = tempfile::tempdir().unwrap();
    write(
        d.path(),
        json!(["GitLab.Example.Local", " wiki.local. ", "host.example.."]),
    );
    assert_eq!(
        allow(d.path()),
        strs(&["gitlab.example.local", "wiki.local", "host.example"])
    );
}

#[test]
fn drops_entries_with_a_port_or_a_scheme_and_non_strings_or_empties() {
    let d = tempfile::tempdir().unwrap();
    write(
        d.path(),
        json!([
            "gitlab.local:8080",
            "http://gitlab.local",
            "https://x.local/",
            "[::1]:80",
            "a/b",
            5,
            null,
            "",
            "  ",
            ".",
            "ok.local"
        ]),
    );
    assert_eq!(allow(d.path()), strs(&["ok.local"]));
}

#[test]
fn keeps_a_bare_ip_and_ignores_a_non_array_value() {
    let d = tempfile::tempdir().unwrap();
    write(d.path(), json!(["127.0.0.1"]));
    assert_eq!(allow(d.path()), strs(&["127.0.0.1"]));
    write(d.path(), json!("gitlab.local"));
    assert_eq!(allow(d.path()), None);
}

// ---- carried from the Task 18 review: the plugin reads what the server's init writes ----

#[test]
fn the_plugin_reads_the_config_that_the_servers_init_writes() {
    let tmp = tempfile::tempdir().unwrap();
    let (data, cfg, install) = (
        tmp.path().join("data"),
        tmp.path().join("cfg"),
        tmp.path().join("bin"),
    );
    let report = init(&InitOptions {
        data_dir: &data,
        config_dir: &cfg,
        owner: "hai",
        port: Some(7788),
        install_dir: &install,
    })
    .unwrap();
    let c = read_config_in(&cfg).expect("the plugin loads the config init wrote");
    assert_eq!(c.server_url, "http://127.0.0.1:7788");
    assert_eq!(c.mode, Mode::Local);
    assert_eq!(c.install_dir, install.to_string_lossy());
    assert_eq!(
        c.data_dir.as_deref(),
        Some(
            ctxhub_store::backup::resolve(&data)
                .to_string_lossy()
                .as_ref()
        )
    );
    assert_eq!(c.fetch_allow, None);
    assert_eq!(read_token_in(&cfg, None), Some(report.token.clone()));
    // CTXHUB_TOKEN wins over the file, as in plugin/core/config.ts
    assert_eq!(
        read_token_in(&cfg, Some("  from-env \n")),
        Some("from-env".to_string())
    );
    assert_eq!(read_token_in(&cfg, Some("   ")), Some(report.token));
}

#[test]
fn every_field_the_plugin_reads_is_one_the_servers_config_has() {
    // init keeps a fetch_allow array that is already there; the plugin must read it back after init rewrote the file
    let tmp = tempfile::tempdir().unwrap();
    let (data, cfg) = (tmp.path().join("data"), tmp.path().join("cfg"));
    std::fs::create_dir_all(&cfg).unwrap();
    write(&cfg, json!(["Wiki.Local."]));
    init(&InitOptions {
        data_dir: &data,
        config_dir: &cfg,
        owner: "hai",
        port: None,
        install_dir: Path::new("/opt/ctxhub"),
    })
    .unwrap();
    let raw: Value =
        serde_json::from_str(&std::fs::read_to_string(cfg.join("config.json")).unwrap()).unwrap();
    let keys: Vec<&str> = raw
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    for k in [
        "server_url",
        "mode",
        "data_dir",
        "install_dir",
        "fetch_allow",
    ] {
        assert!(keys.contains(&k), "init does not write {k}: {keys:?}");
    }
    let c = read_config_in(&cfg).unwrap();
    assert_eq!(c.server_url, "http://127.0.0.1:7777");
    assert_eq!(c.fetch_allow, strs(&["wiki.local"]));
    assert_eq!(c.install_dir, "/opt/ctxhub");
}

#[test]
fn a_config_without_a_server_url_or_not_an_object_is_none() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(read_config_in(d.path()), None);
    for body in ["null", "[]", "{}", r#"{"server_url": ""}"#, "not json"] {
        std::fs::write(d.path().join("config.json"), body).unwrap();
        assert_eq!(read_config_in(d.path()), None, "{body}");
    }
    std::fs::write(
        d.path().join("config.json"),
        r#"{"server_url": "http://h", "mode": "remote"}"#,
    )
    .unwrap();
    let c = read_config_in(d.path()).unwrap();
    assert_eq!(
        (c.mode, c.install_dir.as_str(), c.data_dir),
        (Mode::Remote, "", None)
    );
}
