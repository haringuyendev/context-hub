//! Port of tests/plugin-search-hint.test.ts
mod common;

use common::{context_of, git, session_start, Fake, TestHub};
use ctxhub_plugin::journal::update_journal;
use ctxhub_plugin::repo::RepoContext;
use ctxhub_plugin::types::RepoConfig;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        if e.file_name() == ".ctxhub" {
            continue;
        }
        let target = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), target).unwrap();
        }
    }
}

/// The mini-his fixture indexed and submitted to the hub as repo "his", as the TS test posts a built index (here the real indexer does it).
fn submit_index(h: &mut TestHub) {
    let dir = h.tmp();
    copy_dir(&common::fixtures().join("mini-his"), &dir);
    std::fs::write(
        dir.join("ctxhub.json"),
        json!({"project": "example", "repo": "his"}).to_string(),
    )
    .unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["config", "user.email", "t@example.com"]);
    git(&dir, &["config", "user.name", "T"]);
    git(&dir, &["remote", "add", "origin", common::ORIGIN]);
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "init"]);
    let work = h.tmp();
    let (repo, cfg, work) = (s(&dir), s(&h.config_dir), s(&work));
    let run = common::run_ctxhub(
        &["index", "submit", "--repo", &repo],
        "",
        &[
            ("CTXHUB_CONFIG_DIR", &cfg),
            ("CTXHUB_WORKDIR", &work),
            ("HOME", &work),
        ],
    );
    assert_eq!(run.code, 0, "{}", run.stdout);
}

fn bash(cwd: &Path, command: &str) -> Value {
    json!({"session_id": "sess-s", "cwd": s(cwd), "hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_input": {"command": command}, "tool_response": {"exit_code": 0}})
}

fn grep_tool(cwd: &Path, pattern: &str) -> Value {
    json!({"session_id": "sess-s", "cwd": s(cwd), "hook_event_name": "PostToolUse", "tool_name": "Grep", "tool_input": {"pattern": pattern}})
}

/// The journal with the appended records merged in, as the next locked update would.
fn journal_of(h: &TestHub) -> Value {
    let ctx = RepoContext {
        root: h.workdir.clone(),
        workdir: h.workdir.clone(),
        git: false,
        branch: String::new(),
        head: String::new(),
        cfg: RepoConfig::default(),
    };
    update_journal(&ctx, "sess-s", |_| {});
    serde_json::from_str(
        &std::fs::read_to_string(h.workdir.join("sessions").join("sess-s.json")).unwrap(),
    )
    .unwrap()
}

fn has_command(h: &TestHub) -> bool {
    journal_of(h)["records"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["kind"] == "command")
}

fn started(h: &mut TestHub) -> PathBuf {
    submit_index(h);
    let root = h.make_repo(Some(common::ORIGIN));
    h.run_hook(&session_start(&root, "sess-s", "startup"));
    root
}

#[test]
fn a_grep_for_cuprescription_adds_a_framed_block_under_1024_bytes() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    let run = h.run_hook(&grep_tool(&root, "CUPrescription"));
    assert_eq!(run.code, 0);
    let text = context_of(&run.stdout).unwrap();
    assert!(text.starts_with("<hub-data"));
    assert!(text.trim_end().ends_with("</hub-data>"));
    assert!(text.len() <= 1024);
    assert!(text.contains("CUPrescriptionHandler.Handle"), "{text}");
    assert!(text.contains("M02F00720Controller.cs:"), "{text}");
    // the same name is not hinted twice; a shell grep for it too
    assert_eq!(h.run_hook(&grep_tool(&root, "CUPrescription")).stdout, "");
    assert_eq!(h.run_hook(&bash(&root, "rg CUPrescription")).stdout, "");
}

#[test]
fn a_shell_grep_adds_the_block_and_the_command_is_still_recorded() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    let run = h.run_hook(&bash(&root, "grep -rn 'Save' src"));
    assert!(context_of(&run.stdout)
        .unwrap()
        .contains("CUPrescriptionHandler.Handle"));
    assert!(has_command(&h));
    assert_eq!(
        serde_json::from_str::<Value>(&run.stdout).unwrap()["hookSpecificOutput"]["hookEventName"],
        "PostToolUse"
    );
}

#[test]
fn a_search_for_a_name_not_in_the_index_adds_nothing() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    let run = h.run_hook(&bash(&root, "grep -rn NoSuchSymbolAnywhere ."));
    assert_eq!(run.code, 0);
    assert_eq!(run.stdout, "");
    assert!(has_command(&h));
}

#[test]
fn a_hub_slower_than_150_ms_adds_nothing_and_the_hook_still_returns_in_time() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    let slow = Fake::start(|_, _, _| {
        (
            200,
            json!({"name": "x", "callers": ["a (f:1)"], "callees": [], "flows": []}).to_string(),
            Duration::from_millis(1500),
        )
    });
    h.write_config(&slow.url(), true);
    let run = h.run_hook(&bash(&root, "grep -rn CUPrescription ."));
    assert_eq!(run.stdout, "");
    assert!(run.ms < 1200, "{}", run.ms);
    assert!(has_command(&h));
}

#[test]
fn the_hook_never_changes_or_blocks_the_agents_command() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    for command in [
        "grep -rn CUPrescription .",
        "find . -name '*Prescription*.cs'",
        "cat x | grep Handler",
    ] {
        let run = h.run_hook(&bash(&root, command));
        assert_eq!(run.code, 0);
        if !run.stdout.is_empty() {
            let out: Value = serde_json::from_str(&run.stdout).unwrap();
            assert_eq!(
                out.as_object().unwrap().keys().collect::<Vec<_>>(),
                vec!["hookSpecificOutput"]
            );
            let mut keys: Vec<&String> = out["hookSpecificOutput"]
                .as_object()
                .unwrap()
                .keys()
                .collect();
            keys.sort();
            assert_eq!(keys, vec!["additionalContext", "hookEventName"]);
        }
    }
    // no cached repo (folder outside any enrolled repo): silent
    let outside = h.tmp();
    assert_eq!(
        h.run_hook(&bash(&outside, "grep -rn CUPrescription ."))
            .stdout,
        ""
    );
}

#[test]
fn codex_shell_search_gets_the_block_antigravity_gets_nothing() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    let codex = h.run_hook_as(
        &json!({"session_id": "sess-s", "cwd": s(&root), "hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_input": {"command": "rg CUPrescription"}, "tool_response": "Exit code: 0"}),
        "codex",
    );
    assert_eq!(codex.code, 0);
    assert!(context_of(&codex.stdout)
        .unwrap()
        .contains("CUPrescriptionHandler.Handle"));
    let agy = h.run_hook_as(
        &json!({"conversationId": "sess-s", "cwd": s(&root), "hookEventName": "PostToolUse", "toolCall": {"name": "run_command", "args": {"CommandLine": "rg CUPrescription"}}, "error": ""}),
        "antigravity",
    );
    assert_eq!(agy.code, 0);
    assert_eq!(agy.stdout, "");
}
