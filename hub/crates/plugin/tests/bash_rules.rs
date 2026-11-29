//! Port of tests/plugin-bash-rules.test.ts
use ctxhub_plugin::adapters::adapter;
use ctxhub_plugin::bash_rules::{bash_rule_for, BashRule};
use ctxhub_plugin::events::sandbox::on_tool_pre;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The one case that runs the pre-tool handler reads HOME, CTXHUB_SANDBOX and CTXHUB_CONFIG_DIR: it holds this lock while it sets them.
static ENV: Mutex<()> = Mutex::new(());

struct Env {
    base: tempfile::TempDir,
    home: PathBuf,
    repo: PathBuf,
}

fn setup() -> Env {
    // the user settings come from the test home only, not from the profile of whoever runs the tests; no case here sets these
    std::env::remove_var("CLAUDE_CONFIG_DIR");
    std::env::remove_var("CLAUDE_SETTINGS_PATH");
    let base = tempfile::Builder::new()
        .prefix("ctxhub-rules-")
        .tempdir()
        .unwrap();
    let home = base.path().join("home");
    let repo = base.path().join("repo");
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::create_dir_all(repo.join(".claude")).unwrap();
    std::fs::create_dir_all(repo.join("sub")).unwrap();
    Env { base, home, repo }
}

fn user_rules(e: &Env, p: Value) {
    std::fs::write(
        e.home.join(".claude").join("settings.json"),
        json!({"permissions": p}).to_string(),
    )
    .unwrap();
}

fn rule(command: &str, cwd: &Path, home: &Path) -> Option<BashRule> {
    bash_rule_for(command, cwd, home, None)
}

#[test]
fn no_settings_no_rule() {
    let e = setup();
    assert_eq!(rule("bun test", &e.repo, &e.home), None);
}

#[test]
fn bare_bash_matches_every_command() {
    let e = setup();
    user_rules(&e, json!({"ask": ["Bash"]}));
    assert_eq!(rule("bun test", &e.repo, &e.home), Some(BashRule::Ask));
}

#[test]
fn exact_form_matches_only_that_command() {
    let e = setup();
    user_rules(&e, json!({"deny": ["Bash(bun test)"]}));
    assert_eq!(rule("bun test", &e.repo, &e.home), Some(BashRule::Deny));
    assert_eq!(rule("bun test --watch", &e.repo, &e.home), None);
}

#[test]
fn prefix_form_star_matches_the_command_and_its_arguments() {
    let e = setup();
    user_rules(&e, json!({"ask": ["Bash(bun test:*)"]}));
    assert_eq!(rule("bun test", &e.repo, &e.home), Some(BashRule::Ask));
    assert_eq!(
        rule("bun test tests/a.test.ts", &e.repo, &e.home),
        Some(BashRule::Ask)
    );
    assert_eq!(rule("bun run serve", &e.repo, &e.home), None);
}

#[test]
fn star_wildcards_inside_the_parentheses() {
    let e = setup();
    user_rules(
        &e,
        json!({"ask": ["Bash(dotnet * --configuration Release)", "Bash(*publish*)"]}),
    );
    assert_eq!(
        rule("dotnet build --configuration Release", &e.repo, &e.home),
        Some(BashRule::Ask)
    );
    assert_eq!(rule("dotnet build", &e.repo, &e.home), None);
    assert_eq!(
        rule("npm publish --tag x", &e.repo, &e.home),
        Some(BashRule::Ask)
    );
}

#[test]
fn each_segment_is_matched_not_only_the_whole_command() {
    let e = setup();
    user_rules(&e, json!({"deny": ["Bash(git push:*)"]}));
    assert_eq!(
        rule("cd x && git push origin main", &e.repo, &e.home),
        Some(BashRule::Deny)
    );
    assert_eq!(
        rule("echo a; git push", &e.repo, &e.home),
        Some(BashRule::Deny)
    );
    assert_eq!(
        rule("true || git push -f", &e.repo, &e.home),
        Some(BashRule::Deny)
    );
    assert_eq!(rule("git log | head", &e.repo, &e.home), None);
}

#[test]
fn deny_beats_ask_whichever_file_holds_it() {
    let e = setup();
    user_rules(&e, json!({"ask": ["Bash(bun test:*)"]}));
    std::fs::write(
        e.repo.join(".claude").join("settings.local.json"),
        json!({"permissions": {"deny": ["Bash(bun test:*)"]}}).to_string(),
    )
    .unwrap();
    assert_eq!(rule("bun test", &e.repo, &e.home), Some(BashRule::Deny));
}

#[test]
fn project_settings_are_found_from_a_subdirectory_other_tools_rules_and_bad_files_are_skipped() {
    let e = setup();
    std::fs::write(
        e.repo.join(".claude").join("settings.json"),
        json!({"permissions": {"ask": ["Read(*)", "Bash(make:*)"]}}).to_string(),
    )
    .unwrap();
    std::fs::write(
        e.repo.join(".claude").join("settings.local.json"),
        "{ not json",
    )
    .unwrap();
    user_rules(&e, json!({}));
    assert_eq!(
        rule("make all", &e.repo.join("sub"), &e.home),
        Some(BashRule::Ask)
    );
    assert_eq!(rule("ls", &e.repo.join("sub"), &e.home), None);
}

#[test]
fn pre_tool_use_leaves_a_command_under_a_bash_rule_to_claude_code() {
    let e = setup();
    std::fs::write(
        e.repo.join(".claude").join("settings.json"),
        json!({"permissions": {"ask": ["Bash(bun test:*)"]}}).to_string(),
    )
    .unwrap();
    let a = adapter("claude-code").unwrap();
    let _lock = ENV.lock().unwrap_or_else(|x| x.into_inner());
    let saved: Vec<_> = ["HOME", "CTXHUB_SANDBOX", "CTXHUB_CONFIG_DIR"]
        .iter()
        .map(|k| (*k, std::env::var_os(k)))
        .collect();
    std::env::set_var("HOME", &e.home);
    std::env::set_var("CTXHUB_SANDBOX", "force");
    std::env::set_var("CTXHUB_CONFIG_DIR", e.base.path().join("cfg")); // the usage report must not reach a real hub
    let input = |command: &str| json!({"session_id": "s", "cwd": e.repo.to_string_lossy(), "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": command}});
    let under_rule = on_tool_pre(a, &input("bun test"));
    let denied = on_tool_pre(a, &input("bunx tsc --noEmit"));
    for (k, v) in saved {
        match v {
            Some(v) => std::env::set_var(k, v),
            None => std::env::remove_var(k),
        }
    }
    assert_eq!(under_rule, None);
    let out: Value = serde_json::from_str(&denied.unwrap()).unwrap();
    assert_eq!(out["hookSpecificOutput"]["permissionDecision"], "deny");
}

#[test]
fn normalisation_extra_spaces_a_quoted_first_word_and_a_single_ampersand_do_not_hide_a_rule() {
    let e = setup();
    user_rules(&e, json!({"deny": ["Bash(git push:*)"]}));
    for c in [
        "git   push",
        "\"git\" push",
        "echo a & git push",
        "echo a &git push",
    ] {
        assert_eq!(rule(c, &e.repo, &e.home), Some(BashRule::Deny), "{c}");
    }
}

#[test]
fn project_dir_decides_which_project_settings_apply_not_cwd() {
    let e = setup();
    std::fs::write(
        e.repo.join(".claude").join("settings.json"),
        json!({"permissions": {"deny": ["Bash(make:*)"]}}).to_string(),
    )
    .unwrap();
    user_rules(&e, json!({}));
    let outside = e.base.path().join("elsewhere");
    std::fs::create_dir_all(outside.join(".git")).unwrap();
    assert_eq!(bash_rule_for("make all", &outside, &e.home, None), None);
    assert_eq!(
        bash_rule_for("make all", &outside, &e.home, Some(&e.repo)),
        Some(BashRule::Deny)
    );
}
