//! Port of tests/plugin-sandbox-hook.test.ts
//! The hook runs as the real `ctxhub hook` process against a temporary hub (tests/common).
mod common;

use common::{session_start, Fake, TestHub, ORIGIN};
use ctxhub_plugin::sandbox_policy::EXEC_TOOL;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Fix {
    h: TestHub,
    repo: PathBuf,
    home: tempfile::TempDir,
}

fn fix() -> Fix {
    let mut h = TestHub::new();
    let repo = h.make_repo(Some(ORIGIN));
    let home = tempfile::Builder::new()
        .prefix("ctxhub-home-")
        .tempdir()
        .unwrap(); // a home without context-mode, whatever the machine's own has
    let f = Fix { h, repo, home };
    f.run(&session_start(&f.repo, "sess-a", "startup"), &[]);
    f
}

impl Fix {
    fn home(&self) -> String {
        self.home.path().to_string_lossy().into_owned()
    }

    fn pre(&self, command: &str) -> Value {
        json!({"session_id": "sess-a", "cwd": self.repo.to_string_lossy(), "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": command}})
    }

    fn post(&self, tool_name: &str, output: Value, tool_input: Value) -> Value {
        let response = match &output {
            Value::String(s) => json!({"content": [{"type": "text", "text": s}]}),
            other => other.clone(),
        };
        json!({"session_id": "sess-a", "cwd": self.repo.to_string_lossy(), "hook_event_name": "PostToolUse", "tool_name": tool_name, "tool_input": tool_input, "tool_response": response})
    }

    fn run(&self, input: &Value, env: &[(&str, &str)]) -> String {
        let home = self.home();
        let mut all = vec![("HOME", home.as_str())];
        all.extend_from_slice(env);
        self.h.run_hook_env(input, &all).stdout
    }

    fn records(&self) -> String {
        self.h.merged_journal("sess-a").to_string()
    }
}

fn rmtree(p: &Path) {
    let _ = std::fs::remove_dir_all(p);
}

fn parse(out: &str) -> Value {
    serde_json::from_str(out).unwrap_or_else(|e| panic!("{e}: {out:?}"))
}

#[test]
fn a_build_command_under_a_bash_ask_rule_gets_no_deny_from_the_hook() {
    let f = fix();
    let claude = f.home.path().join(".claude");
    std::fs::create_dir_all(&claude).unwrap();
    std::fs::write(
        claude.join("settings.json"),
        json!({"permissions": {"ask": ["Bash(bun test:*)"]}}).to_string(),
    )
    .unwrap();
    assert_eq!(f.run(&f.pre("bun test"), &[]).trim(), "");
    assert_eq!(
        parse(&f.run(&f.pre("bunx tsc --noEmit"), &[]))["hookSpecificOutput"]["permissionDecision"],
        "deny"
    );
    rmtree(&claude);
}

#[test]
fn pre_tool_use_on_bun_test_returns_a_deny_naming_hub_exec() {
    let f = fix();
    let out = parse(&f.run(&f.pre("bun test"), &[]));
    assert_eq!(out["hookSpecificOutput"]["hookEventName"], "PreToolUse");
    assert_eq!(out["hookSpecificOutput"]["permissionDecision"], "deny");
    assert!(out["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap()
        .contains("hub_exec"));
}

#[test]
fn a_denied_command_is_not_logged_as_run() {
    let f = fix();
    f.run(&f.pre("bun test --denied-marker"), &[]);
    assert!(!f.records().contains("denied-marker"));
}

#[test]
fn ctxhub_sandbox_0_lets_it_through() {
    let f = fix();
    assert_eq!(f.run(&f.pre("bun test"), &[("CTXHUB_SANDBOX", "0")]), "");
}

#[test]
fn a_ctxhub_raw_1_command_lets_it_through() {
    let f = fix();
    assert_eq!(f.run(&f.pre("CTXHUB_RAW=1 bun test"), &[]), "");
}

#[test]
fn context_mode_enabled_lets_it_through() {
    let f = fix();
    let other = tempfile::Builder::new()
        .prefix("ctxhub-home-")
        .tempdir()
        .unwrap();
    std::fs::create_dir(other.path().join(".claude")).unwrap();
    std::fs::write(
        other.path().join(".claude").join("settings.json"),
        json!({"enabledPlugins": {"context-mode@context-mode": true}}).to_string(),
    )
    .unwrap();
    let home = other.path().to_string_lossy().into_owned();
    assert_eq!(f.run(&f.pre("bun test"), &[("HOME", &home)]), "");
    assert_eq!(
        f.run(
            &f.post("mcp__other__big", json!("y".repeat(20000)), json!({})),
            &[("HOME", &home)]
        ),
        ""
    );
}

// rust-debt-cleanup review #1: the real hook reads context-mode from $CLAUDE_CONFIG_DIR and CLAUDE_SETTINGS_PATH too, not only ~/.claude.
#[test]
fn context_mode_enabled_in_claude_config_dir_or_settings_path_lets_it_through() {
    let f = fix();
    let other = tempfile::Builder::new()
        .prefix("ctxhub-ccd-")
        .tempdir()
        .unwrap();
    let file = other.path().join("settings.json");
    std::fs::write(
        &file,
        json!({"enabledPlugins": {"context-mode@context-mode": true}}).to_string(),
    )
    .unwrap();
    let home = f.home();
    let dir = other.path().to_string_lossy().into_owned();
    let path = file.to_string_lossy().into_owned();
    assert_ne!(
        f.run(&f.pre("bun test"), &[("HOME", &home)]),
        "",
        "baseline: the sandbox denies"
    );
    assert_eq!(
        f.run(
            &f.pre("bun test"),
            &[("HOME", &home), ("CLAUDE_CONFIG_DIR", &dir)]
        ),
        ""
    );
    assert_eq!(
        f.run(
            &f.pre("bun test"),
            &[("HOME", &home), ("CLAUDE_SETTINGS_PATH", &path)]
        ),
        ""
    );
}

#[test]
fn a_crashing_policy_lets_the_call_through_with_exit_0() {
    let f = fix();
    let home = f.home();
    let r =
        f.h.run_hook_raw("{not json", "claude-code", &[("HOME", &home)]);
    assert_eq!(r.code, 0);
    assert_eq!(r.stdout, "");
}

#[test]
fn a_command_the_policy_does_not_know_lets_it_through() {
    let f = fix();
    assert_eq!(f.run(&f.pre("git status"), &[]), "");
}

#[test]
fn third_party_mcp_output_over_4096_bytes_is_replaced_by_a_pointer() {
    let f = fix();
    let big = format!("line one\n{}\nERROR: boom\n", "y".repeat(20000));
    let out = parse(&f.run(&f.post("mcp__other__big", json!(big), json!({})), &[]));
    let pointer = out["hookSpecificOutput"]["updatedMCPToolOutput"]
        .as_str()
        .unwrap();
    assert_eq!(out["hookSpecificOutput"]["hookEventName"], "PostToolUse");
    assert!(pointer.len() <= 4096);
    assert!(pointer.contains("hub_find_output"));
    assert!(pointer.contains(&big.len().to_string()));
    assert!(pointer.contains("line one"));
}

#[test]
fn third_party_mcp_output_of_4096_bytes_or_less_is_untouched() {
    let f = fix();
    assert_eq!(
        f.run(
            &f.post("mcp__other__small", json!("y".repeat(4096)), json!({})),
            &[]
        ),
        ""
    );
}

#[test]
fn a_string_tool_response_is_measured_and_replaced_too() {
    let f = fix();
    let mut input = f.post("mcp__other__big", json!(""), json!({}));
    input["tool_response"] = json!("z".repeat(9000));
    let out = parse(&f.run(&input, &[]));
    assert!(out["hookSpecificOutput"]["updatedMCPToolOutput"]
        .as_str()
        .unwrap()
        .contains("hub_find_output"));
}

#[test]
fn hubs_own_tools_are_never_replaced() {
    let f = fix();
    let out = f.run(
        &f.post(
            "mcp__plugin_context-hub_context-hub__hub_search",
            json!("y".repeat(20000)),
            json!({}),
        ),
        &[],
    );
    assert!(!out.contains("updatedMCPToolOutput"));
}

#[test]
fn bash_output_is_never_replaced() {
    let f = fix();
    let out = f.run(
        &f.post(
            "Bash",
            json!({"stdout": "y".repeat(20000)}),
            json!({"command": "ls"}),
        ),
        &[],
    );
    assert!(!out.contains("updatedMCPToolOutput"));
}

#[test]
fn hub_exec_with_javascript_records_no_command_and_never_the_output() {
    let f = fix();
    let stdout = f.run(
        &f.post(
            EXEC_TOOL,
            json!(
                json!({"exit_code": 0, "bytes": 9, "stored": true, "excerpt": "SECRETOUT"})
                    .to_string()
            ),
            json!({"language": "javascript", "code": "console.log('js-marker')"}),
        ),
        &[],
    );
    assert!(!f.records().contains("js-marker"));
    assert!(!f.records().contains("SECRETOUT"));
    assert!(!stdout.contains("SECRETOUT"));
}

#[test]
fn hub_exec_with_a_shell_snippet_records_a_label_and_the_store_id_never_the_code_or_the_output() {
    let f = fix();
    f.run(
        &f.post(EXEC_TOOL, json!(json!({"id": "rec01", "exit_code": 0, "bytes": 9, "stored": true, "excerpt": "SECRETOUT2"}).to_string()), json!({"language": "shell", "code": "bun run recorded-marker"})),
        &[],
    );
    let log = f.records();
    let re = regex::Regex::new(r"hub_exec shell \[[0-9a-f]{8}\] #rec01").unwrap();
    assert!(re.is_match(&log), "{log}");
    assert!(!log.contains("recorded-marker"));
    assert!(!log.contains("SECRETOUT2"));
}

#[test]
fn a_deny_and_a_replace_report_their_sizes_never_text() {
    let f = fix();
    let sink = Fake::start(|_, _, _| (200, "{}".into(), Duration::ZERO));
    f.h.write_config(&sink.url(), true);
    let deny = parse(&f.run(&f.pre("bun test"), &[]));
    let big = "q".repeat(9000);
    let rep = parse(&f.run(&f.post("mcp__other__big", json!(big), json!({})), &[]));
    let seen = || -> Vec<Value> {
        sink.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, p, _)| p == "/api/usage")
            .filter_map(|(_, _, b)| serde_json::from_str(b).ok())
            .collect()
    };
    let end = Instant::now() + Duration::from_secs(3);
    while seen().len() < 2 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(25));
    }
    f.h.write_config(&f.h.url(), true);
    let served_deny = deny["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap()
        .len();
    let served_rep = rep["hookSpecificOutput"]["updatedMCPToolOutput"]
        .as_str()
        .unwrap()
        .len();
    let seen = seen();
    assert!(
        seen.contains(&json!({"tool": "hook_deny", "served": served_deny, "source": 0})),
        "{seen:?}"
    );
    assert!(
        seen.contains(&json!({"tool": "hook_replace", "served": served_rep, "source": 9000})),
        "{seen:?}"
    );
}

#[test]
fn codex_pre_tool_use_is_unchanged() {
    let f = fix();
    let home = f.home();
    let heredoc = json!({"command": "apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: heredoc.txt\n+via shell\n*** End Patch\nEOF"});
    let codex_pre = json!({"session_id": "c0dex-0001", "cwd": f.repo.to_string_lossy(), "turn_id": "t1", "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": heredoc, "tool_use_id": "call_2"});
    let r =
        f.h.run_hook_raw(&codex_pre.to_string(), "codex", &[("HOME", &home)]);
    assert_eq!((r.code, r.stdout.as_str()), (0, "")); // the same answer tests/codex-adapter.test.ts expects
    let mut plain = codex_pre.clone();
    plain["tool_input"] = json!({"command": "bun test"});
    let r =
        f.h.run_hook_raw(&plain.to_string(), "codex", &[("HOME", &home)]);
    assert_eq!((r.code, r.stdout.as_str()), (0, "")); // no sandbox deny for Codex
}
