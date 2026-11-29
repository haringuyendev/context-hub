//! Port of tests/plugin-sandbox-config.test.ts
use ctxhub_plugin::sandbox_config::{is_raw, sandbox_mode, Mode};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

struct Env {
    _base: tempfile::TempDir,
    repo: PathBuf,
    home: PathBuf,
}

fn setup() -> Env {
    let base = tempfile::Builder::new()
        .prefix("ctxhub-sbx-")
        .tempdir()
        .unwrap();
    let repo = base.path().join("repo");
    let home = base.path().join("home");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    Env {
        _base: base,
        repo,
        home,
    }
}

fn write_json(file: &Path, value: Value) {
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, value.to_string()).unwrap();
}

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn ctxhub_sandbox_0_turns_it_off() {
    let e = setup();
    assert_eq!(
        sandbox_mode(&e.repo, &env(&[("CTXHUB_SANDBOX", "0")]), &e.home),
        Mode::Off
    );
}

#[test]
fn ctxhub_json_sandbox_false_turns_it_off_for_that_repo() {
    let e = setup();
    write_json(&e.repo.join("ctxhub.json"), json!({"sandbox": false}));
    assert_eq!(sandbox_mode(&e.repo, &env(&[]), &e.home), Mode::Off);
}

#[test]
fn context_mode_enabled_in_user_settings_stands_the_sandbox_down() {
    let e = setup();
    write_json(
        &e.home.join(".claude/settings.json"),
        json!({"enabledPlugins": {"context-mode@context-mode": true}}),
    );
    assert_eq!(sandbox_mode(&e.repo, &env(&[]), &e.home), Mode::Off);
}

#[test]
fn context_mode_enabled_in_repo_settings_local_json_stands_the_sandbox_down() {
    let e = setup();
    write_json(
        &e.repo.join(".claude/settings.local.json"),
        json!({"enabledPlugins": {"context-mode@x": true}}),
    );
    assert_eq!(sandbox_mode(&e.repo, &env(&[]), &e.home), Mode::Off);
}

#[test]
fn ctxhub_sandbox_force_wins_over_context_mode() {
    let e = setup();
    write_json(
        &e.home.join(".claude/settings.json"),
        json!({"enabledPlugins": {"context-mode@context-mode": true}}),
    );
    assert_eq!(
        sandbox_mode(&e.repo, &env(&[("CTXHUB_SANDBOX", "force")]), &e.home),
        Mode::On
    );
}

#[test]
fn context_mode_present_but_false_does_not_count() {
    let e = setup();
    write_json(
        &e.home.join(".claude/settings.json"),
        json!({"enabledPlugins": {"context-mode@context-mode": false}}),
    );
    assert_eq!(sandbox_mode(&e.repo, &env(&[]), &e.home), Mode::On);
}

#[test]
fn broken_settings_json_is_ignored() {
    let e = setup();
    std::fs::write(e.home.join(".claude/settings.json"), "{").unwrap();
    assert_eq!(sandbox_mode(&e.repo, &env(&[]), &e.home), Mode::On);
}

#[test]
fn is_raw_sees_the_prefix_only_at_the_start() {
    assert!(is_raw("CTXHUB_RAW=1 bun test"));
    assert!(!is_raw("echo CTXHUB_RAW=1 bun test"));
}

// rust-debt-cleanup Task 3: the user settings files are those the Bash rules read, not only ~/.claude/settings.json.
#[test]
fn context_mode_in_claude_config_dir_settings_turns_the_sandbox_off() {
    let e = setup();
    let ccd = e.home.parent().unwrap().join("ccd");
    write_json(
        &ccd.join("settings.json"),
        json!({"enabledPlugins": {"context-mode@context-mode": true}}),
    );
    let dir = ccd.to_string_lossy().into_owned();
    assert_eq!(sandbox_mode(&e.repo, &env(&[]), &e.home), Mode::On);
    assert_eq!(
        sandbox_mode(&e.repo, &env(&[("CLAUDE_CONFIG_DIR", &dir)]), &e.home),
        Mode::Off
    );
}

#[test]
fn context_mode_in_claude_settings_path_turns_the_sandbox_off() {
    let e = setup();
    let file = e.home.parent().unwrap().join("elsewhere/settings.json");
    write_json(
        &file,
        json!({"enabledPlugins": {"context-mode@context-mode": true}}),
    );
    let path = file.to_string_lossy().into_owned();
    assert_eq!(
        sandbox_mode(&e.repo, &env(&[("CLAUDE_SETTINGS_PATH", &path)]), &e.home),
        Mode::Off
    );
}
