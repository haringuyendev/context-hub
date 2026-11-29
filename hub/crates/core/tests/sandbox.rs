//! Port of tests/plugin-sandbox-config.test.ts (sandboxMode)
use ctxhub_core::config::sandbox_on;
use std::{collections::HashMap, fs, path::Path};

fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let m: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    move |k| m.get(k).cloned()
}

fn write_json(p: &Path, body: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, body).unwrap();
}

fn setup() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let repo = t.path().join("repo");
    let home = t.path().join("home");
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::create_dir_all(&home).unwrap();
    (t, repo, home)
}

#[test]
fn defaults_to_on() {
    let (_t, repo, home) = setup();
    assert!(sandbox_on(&repo, &env(&[]), &home));
}

#[test]
fn env_zero_turns_it_off_and_force_wins_over_files() {
    let (_t, repo, home) = setup();
    assert!(!sandbox_on(&repo, &env(&[("CTXHUB_SANDBOX", "0")]), &home));
    write_json(&repo.join("ctxhub.json"), r#"{"sandbox":false}"#);
    assert!(sandbox_on(
        &repo,
        &env(&[("CTXHUB_SANDBOX", "force")]),
        &home
    ));
}

#[test]
fn ctxhub_json_sandbox_false_turns_it_off_for_that_repo() {
    let (_t, repo, home) = setup();
    write_json(&repo.join("ctxhub.json"), r#"{"sandbox":false}"#);
    assert!(!sandbox_on(&repo.join("sub"), &env(&[]), &home));
    assert!(!sandbox_on(&repo, &env(&[]), &home));
}

#[test]
fn context_mode_enabled_in_any_settings_file_turns_it_off() {
    let on = r#"{"enabledPlugins":{"context-mode@x":true}}"#;
    let off = r#"{"enabledPlugins":{"context-mode@x":false}}"#;
    for rel in [
        "home/.claude/settings.json",
        "repo/.claude/settings.json",
        "repo/.claude/settings.local.json",
    ] {
        let (t, repo, home) = setup();
        write_json(&t.path().join(rel), on);
        assert!(!sandbox_on(&repo, &env(&[]), &home), "{rel}");
    }
    let (t, repo, home) = setup();
    write_json(&t.path().join("home/.claude/settings.json"), off);
    assert!(sandbox_on(&repo, &env(&[]), &home));
}
