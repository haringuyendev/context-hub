//! Port of tests/codex-adapter.test.ts
//!
//! The hook cases run the built `ctxhub hook --agent codex` / `ctxhub stop --agent codex` as real processes (launch: was `bun hook.ts`); the install cases drive
//! the installer through a stand-in for `codex app-server` (no Codex binary runs in tests), with the launched command now the ctxhub binary.
mod common;

use common::{binary, budget_ms, context_of, note_input, session_start, TestHub, FEATURE, ORIGIN};
use ctxhub_plugin::adapters::{adapter, CanonicalEvent, ToolTouch, TouchKind};
use ctxhub_plugin::install::codex::{
    install_with, uninstall_with, AppServer, ConfigEdit, HookInfo, Merge,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SID: &str = "c0dex-0001";
const TITLES: [&str; 6] = [
    "Đang làm dở",
    "Đã xong",
    "Quyết định và lý do",
    "Đã thử rồi bỏ",
    "Chỗ cần biết",
    "Bước tiếp theo",
];

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn hook(h: &TestHub, input: &Value) -> common::HookRun {
    h.run_hook_as(input, "codex")
}

fn stop(h: &TestHub, input: &Value) -> common::HookRun {
    h.run_stop_agent(input, Some("codex"))
}

// Field sets exactly as docs/hook-contract.md records them for Codex CLI 0.169.0 (values made up).
fn base(cwd: &Path, session_id: &str) -> Value {
    json!({"session_id": session_id, "transcript_path": null, "cwd": s(cwd), "model": "gpt-6.1-sol", "permission_mode": "bypassPermissions"})
}

fn with(mut v: Value, extra: Value) -> Value {
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

fn codex_session_start(cwd: &Path) -> Value {
    with(
        base(cwd, SID),
        json!({"hook_event_name": "SessionStart", "source": "startup"}),
    )
}

fn codex_prompt(cwd: &Path, text: &str) -> Value {
    with(
        base(cwd, SID),
        json!({"turn_id": "t1", "hook_event_name": "UserPromptSubmit", "prompt": text}),
    )
}

fn post_tool(cwd: &Path, tool_name: &str, tool_input: Value) -> Value {
    with(
        base(cwd, SID),
        json!({"turn_id": "t1", "hook_event_name": "PostToolUse", "tool_name": tool_name, "tool_input": tool_input, "tool_use_id": "call_1", "tool_response": "Exit code: 0"}),
    )
}

fn pre_tool(cwd: &Path, tool_name: &str, tool_input: Value) -> Value {
    with(
        base(cwd, SID),
        json!({"turn_id": "t1", "hook_event_name": "PreToolUse", "tool_name": tool_name, "tool_input": tool_input, "tool_use_id": "call_2"}),
    )
}

fn stop_event(cwd: &Path, active: bool) -> Value {
    with(
        base(cwd, SID),
        json!({"turn_id": "t1", "hook_event_name": "Stop", "stop_hook_active": active, "last_assistant_message": "FAKE"}),
    )
}

fn session_end(cwd: &Path) -> Value {
    let mut b = base(cwd, SID);
    b.as_object_mut().unwrap().remove("model");
    b.as_object_mut().unwrap().remove("permission_mode");
    with(
        b,
        json!({"hook_event_name": "SessionEnd", "reason": "other"}),
    )
}

fn patch(lines: &[&str]) -> Value {
    let mut all = vec!["*** Begin Patch"];
    all.extend_from_slice(lines);
    all.push("*** End Patch");
    all.push("");
    json!({"command": all.join("\n")})
}

fn journal_of(h: &TestHub) -> Value {
    h.merged_journal(SID)
}

fn edited(h: &TestHub) -> Value {
    journal_of(h)["edited"].clone()
}

fn hook_event_of(stdout: &str) -> String {
    serde_json::from_str::<Value>(stdout).unwrap()["hookSpecificOutput"]["hookEventName"]
        .as_str()
        .unwrap()
        .to_string()
}

fn noted_file(file: &str) -> Value {
    note_input(
        1,
        json!({
            "refs": {"files": [file], "symbols": [], "features": [], "tickets": []},
            "sections": {"doing": "đang làm", "done": "", "decisions": "Giữ chữ ký hàm cũ", "abandoned": "", "pointers": "", "next": ""},
        }),
    )
}

fn note_text(doing: &str) -> String {
    TITLES
        .iter()
        .map(|t| format!("## {t}\n{}\n", if *t == "Đang làm dở" { doing } else { "" }))
        .collect::<Vec<_>>()
        .join("\n")
}

fn write_pending(h: &TestHub, text: &str) {
    std::fs::create_dir_all(h.workdir.join("notes")).unwrap();
    std::fs::write(h.workdir.join("notes").join(format!("{SID}.md")), text).unwrap();
}

fn notes(h: &TestHub) -> Vec<Value> {
    h.state()["notes"].as_array().cloned().unwrap_or_default()
}

fn touch(kind: TouchKind, path: &str) -> ToolTouch {
    ToolTouch {
        kind,
        path: path.into(),
        line: None,
        end_line: None,
    }
}

fn heredoc(path: &str) -> Value {
    json!({"command": format!("apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: {path}\n+via shell\n*** End Patch\nEOF")})
}

// ---- codex adapter ----

#[test]
fn maps_the_codex_events_the_contract_confirmed_and_nothing_else() {
    let codex = adapter("codex").unwrap();
    assert_eq!(codex.id, "codex");
    let of = |input: Value| codex.event_of(&input);
    assert_eq!(
        of(json!({"hook_event_name": "SessionStart"})),
        Some(CanonicalEvent::SessionStart)
    );
    assert_eq!(
        of(json!({"hook_event_name": "UserPromptSubmit"})),
        Some(CanonicalEvent::Prompt)
    );
    assert_eq!(
        of(json!({"hook_event_name": "PostToolUse", "tool_name": "apply_patch"})),
        Some(CanonicalEvent::Tool)
    );
    assert_eq!(
        of(json!({"hook_event_name": "Stop"})),
        Some(CanonicalEvent::Stop)
    );
    assert_eq!(
        of(json!({"hook_event_name": "SessionEnd"})),
        Some(CanonicalEvent::SessionEnd)
    );
    assert_eq!(
        of(
            json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": "cat notes.txt"}})
        ),
        None
    );
    assert_eq!(
        of(
            json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": "apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: x\n+x\n*** End Patch\nEOF"}})
        ),
        Some(CanonicalEvent::Tool)
    );
    assert_eq!(of(json!({"hook_event_name": "PreModelRequest"})), None);
    assert_eq!(of(json!({})), None);
    assert_eq!(codex.event_of(&Value::Null), None);
}

#[test]
fn reads_every_path_of_a_patch_add_update_delete_and_both_sides_of_a_move() {
    let codex = adapter("codex").unwrap();
    let input = json!({"tool_name": "apply_patch", "tool_input": patch(&[
        "*** Update File: notes.txt", "@@", "-a", "+b",
        "*** Add File: sub/new.txt", "+hello",
        "*** Delete File: b.txt",
        "*** Update File: old.txt", "*** Move to: moved.txt", "@@", "-x", "+y",
        "*** Update File: /abs/repo/c.txt", "@@", "-c", "+d",
    ])});
    assert_eq!(
        codex.tools(&input),
        vec![
            touch(TouchKind::Edit, "notes.txt"),
            touch(TouchKind::Edit, "sub/new.txt"),
            touch(TouchKind::Edit, "b.txt"),
            touch(TouchKind::Edit, "old.txt"),
            touch(TouchKind::Edit, "moved.txt"),
            touch(TouchKind::Edit, "/abs/repo/c.txt"),
        ]
    );
    assert_eq!(
        codex.tool(&input),
        Some(touch(TouchKind::Edit, "notes.txt"))
    );
    // reads cannot be recognised, shell edits other than an apply_patch heredoc neither
    assert_eq!(
        codex.tools(&json!({"tool_name": "Bash", "tool_input": {"command": "cat notes.txt"}})),
        vec![]
    );
    assert_eq!(
        codex.tools(
            &json!({"tool_name": "Bash", "tool_input": {"command": "sed -i s/a/b/ notes.txt"}})
        ),
        vec![]
    );
    assert_eq!(
        codex.tools(&json!({"tool_name": "mcp__ctxhub__hub_state", "tool_input": {"text": "hi"}})),
        vec![]
    );
    assert_eq!(
        codex.tools(&json!({"tool_name": "apply_patch", "tool_input": {}})),
        vec![]
    );
    assert_eq!(
        codex.tools(&json!({"tool_name": "apply_patch", "tool_input": {"command": "not a patch"}})),
        vec![]
    );
    assert_eq!(codex.tool(&json!({"tool_name": "apply_patch"})), None);
}

#[test]
fn context_and_block_use_codex_s_shapes() {
    let codex = adapter("codex").unwrap();
    let ctx = |event, body, input: Option<Value>| {
        serde_json::from_str::<Value>(&codex.context(event, body, input.as_ref())).unwrap()
    };
    assert_eq!(
        ctx(CanonicalEvent::SessionStart, "x", None),
        json!({"hookSpecificOutput": {"hookEventName": "SessionStart", "additionalContext": "x"}})
    );
    assert_eq!(
        ctx(CanonicalEvent::Prompt, "y", None),
        json!({"hookSpecificOutput": {"hookEventName": "UserPromptSubmit", "additionalContext": "y"}})
    );
    assert_eq!(
        ctx(CanonicalEvent::Tool, "z", None),
        json!({"hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": "z"}})
    );
    assert_eq!(
        ctx(
            CanonicalEvent::Tool,
            "z",
            Some(json!({"hook_event_name": "PreToolUse"}))
        ),
        json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "additionalContext": "z"}})
    );
    assert_eq!(codex.context(CanonicalEvent::Stop, "w", None), "");
    assert_eq!(
        serde_json::from_str::<Value>(&codex.block("vì sao")).unwrap(),
        json!({"decision": "block", "reason": "vì sao"})
    );
}

#[test]
fn core_events_still_contain_no_agent_event_or_tool_names() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("events");
    let files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "rs"))
        .collect();
    assert!(files.len() >= 2);
    let banned = [
        r"\bSessionStart\b",
        r"\bUserPromptSubmit\b",
        r"\bPostToolUse\b",
        "\"Read\"",
        "\"Edit\"", // Claude Code
        r"\bPreToolUse\b",
        r"\bSessionEnd\b",
        r"\bapply_patch\b",
        "\"Bash\"",
        r"\*\*\* (Add|Update|Delete) File",
        r"\*\*\* Move to", // Codex
    ];
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap();
        for b in banned {
            assert!(
                !regex::Regex::new(b).unwrap().is_match(&src),
                "{} has {b}",
                f.display()
            );
        }
    }
}

// ---- codex hooks ----

#[test]
fn session_start_the_state_block_with_a_note_claude_code_wrote_in_codex_s_shape() {
    let mut h = TestHub::new();
    h.post_note(&note_input(1, json!({"agent": "claude-code"})));
    let root = h.make_repo(Some(ORIGIN));
    let r = hook(&h, &codex_session_start(&root));
    assert_eq!(r.code, 0);
    assert_eq!(hook_event_of(&r.stdout), "SessionStart");
    assert!(context_of(&r.stdout).unwrap().contains("Đang làm dở số 1"));
}

#[test]
fn user_prompt_submit_recall_in_codex_s_shape() {
    let mut h = TestHub::new();
    h.post_note(&note_input(
        1,
        json!({"refs": {"files": ["F1.cs"], "symbols": [], "features": [FEATURE], "tickets": []}}),
    ));
    let root = h.make_repo(Some(ORIGIN));
    let r = hook(
        &h,
        &codex_prompt(&root, &format!("Sửa tiếp {FEATURE} giúp tôi")),
    );
    assert_eq!(r.code, 0);
    assert_eq!(hook_event_of(&r.stdout), "UserPromptSubmit");
    assert!(context_of(&r.stdout).unwrap().contains("Đang làm dở số 1"));
}

#[test]
fn post_tool_use_apply_patch_every_touched_path_is_journaled_relative_and_absolute() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    hook(&h, &codex_session_start(&root));
    let abs = format!("*** Update File: {}/abs.txt", s(&root));
    let r = hook(
        &h,
        &post_tool(
            &root,
            "apply_patch",
            patch(&[
                "*** Update File: a.txt",
                "@@",
                "-init",
                "+edited",
                "*** Add File: sub/two.txt",
                "+second",
                "*** Delete File: gone.txt",
                "*** Update File: old.txt",
                "*** Move to: moved.txt",
                "@@",
                "-x",
                "+y",
                &abs,
                "@@",
                "-c",
                "+d",
            ]),
        ),
    );
    assert_eq!(r.code, 0);
    assert_eq!(r.stdout, "");
    assert_eq!(
        edited(&h),
        json!([
            "a.txt",
            "sub/two.txt",
            "gone.txt",
            "old.txt",
            "moved.txt",
            "abs.txt"
        ])
    );
}

#[test]
fn post_tool_use_apply_patch_a_file_with_notes_gets_its_hint_once_in_codex_s_shape() {
    let mut h = TestHub::new();
    h.post_note(&noted_file("a.cs"));
    let root = h.make_repo(Some(ORIGIN));
    let first = hook(
        &h,
        &post_tool(
            &root,
            "apply_patch",
            patch(&[
                "*** Update File: a.cs",
                "@@",
                "-x",
                "+y",
                "*** Add File: b.cs",
                "+b",
            ]),
        ),
    );
    assert_eq!(hook_event_of(&first.stdout), "PostToolUse");
    assert!(context_of(&first.stdout)
        .unwrap()
        .contains("Giữ chữ ký hàm cũ"));
    assert_eq!(
        hook(
            &h,
            &post_tool(
                &root,
                "apply_patch",
                patch(&["*** Update File: a.cs", "@@", "-y", "+z"])
            )
        )
        .stdout,
        ""
    );
    assert_eq!(edited(&h), json!(["a.cs", "b.cs"]));
}

#[test]
fn a_patch_over_many_noted_files_keeps_its_context_short_the_files_left_out_get_their_hint_next_time(
) {
    let mut h = TestHub::new();
    let files = ["f1.cs", "f2.cs", "f3.cs", "f4.cs", "f5.cs"];
    for f in files {
        h.post_note(&note_input(
            1,
            json!({
                "refs": {"files": [f], "symbols": [], "features": [], "tickets": []},
                "sections": {"doing": "", "done": "", "decisions": format!("Quyết định về {f}: {}", "giữ nguyên định dạng cũ vì client còn đọc. ".repeat(20)), "abandoned": "", "pointers": "", "next": ""},
            }),
        ));
    }
    let root = h.make_repo(Some(ORIGIN));
    let lines: Vec<String> = files
        .iter()
        .flat_map(|f| [format!("*** Add File: {f}"), "+x".to_string()])
        .collect();
    let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    let all = patch(&refs);
    let first = hook(&h, &post_tool(&root, "apply_patch", all.clone()));
    assert!(context_of(&first.stdout).unwrap().len() <= 2048 + 1024 + 2);
    let hinted: Vec<String> = journal_of(&h)["file_hinted"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert!(hinted.len() < files.len());
    assert_eq!(edited(&h), json!(files));
    let second = hook(&h, &post_tool(&root, "apply_patch", all));
    let left_out = files
        .iter()
        .find(|f| !hinted.iter().any(|x| x == *f))
        .unwrap();
    assert!(context_of(&second.stdout).unwrap().contains(left_out));
}

#[test]
fn a_patch_reaching_a_second_repo_journals_each_path_in_its_own_repo_and_shows_that_repo_s_state() {
    let mut h = TestHub::new();
    h.post_note(&note_input(2, json!({})));
    let here = h.make_repo(Some(ORIGIN));
    let other = h.make_repo(Some(ORIGIN));
    hook(&h, &codex_session_start(&here));
    let add = format!("*** Add File: {}/x.txt", s(&other));
    let r = hook(
        &h,
        &post_tool(
            &here,
            "apply_patch",
            patch(&["*** Update File: a.txt", "@@", "-i", "+j", &add, "+x"]),
        ),
    );
    assert_eq!(r.code, 0);
    assert!(context_of(&r.stdout).unwrap().contains("Đang làm dở số 2"));
    assert_eq!(edited(&h), json!(["a.txt", "x.txt"]));
    // both repos share the hub's repo identity (same origin) and the same workdir in tests: one journal, both paths
}

#[test]
fn a_path_outside_every_known_repo_a_plain_shell_command_and_an_mcp_tool_leave_no_trace() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    let outside = h.tmp();
    let add = format!("*** Add File: {}/x.txt", s(&outside));
    assert_eq!(
        hook(&h, &post_tool(&root, "apply_patch", patch(&[&add, "+x"]))).stdout,
        ""
    );
    assert_eq!(
        hook(
            &h,
            &pre_tool(&root, "Bash", json!({"command": "cat a.txt"}))
        )
        .stdout,
        ""
    );
    assert_eq!(
        hook(
            &h,
            &post_tool(&root, "Bash", json!({"command": "cat a.txt"}))
        )
        .stdout,
        ""
    );
    assert_eq!(
        hook(
            &h,
            &post_tool(
                &root,
                "mcp__ctxhub__hub_state",
                json!({"project": "example"})
            )
        )
        .stdout,
        ""
    );
    assert_eq!(
        hook(&h, &post_tool(&root, "apply_patch", json!({}))).stdout,
        ""
    );
    assert_eq!(
        hook(
            &h,
            &post_tool(
                &root,
                "apply_patch",
                json!({"command": "*** Begin Patch\ngarbage"})
            )
        )
        .stdout,
        ""
    );
    assert!(!h
        .workdir
        .join("sessions")
        .join(format!("{SID}.json"))
        .exists());
}

#[test]
fn a_shell_patch_heredoc_that_is_refused_leaves_no_edit_in_the_journal_and_the_stop_hook_asks_nothing_for_it(
) {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    hook(&h, &codex_session_start(&root));
    let r = hook(&h, &pre_tool(&root, "Bash", heredoc("heredoc.txt"))); // the command never runs: no file
    assert_eq!((r.code, r.stdout.as_str()), (0, ""));
    assert_eq!(edited(&h), json!([]));
    assert_eq!(stop(&h, &stop_event(&root, false)).stdout, "");
}

#[test]
fn a_shell_patch_heredoc_that_ran_is_in_the_work_note_through_the_dirty_file_comparison() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    hook(&h, &codex_session_start(&root));
    hook(&h, &pre_tool(&root, "Bash", heredoc("heredoc.txt")));
    std::fs::write(root.join("heredoc.txt"), "via shell\n").unwrap(); // what the command does when it runs
    assert_eq!(edited(&h), json!([]));
    let ask: Value = serde_json::from_str(&stop(&h, &stop_event(&root, false)).stdout).unwrap();
    assert_eq!(ask["decision"], "block");
    write_pending(&h, &note_text("chạy patch qua shell"));
    stop(&h, &stop_event(&root, true));
    let all = notes(&h);
    assert_eq!(all.len(), 1);
    assert!(all[0]["refs"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f == "heredoc.txt"));
}

#[test]
fn a_shell_patch_heredoc_marks_the_repo_as_touched() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    let parent = root.parent().unwrap().to_path_buf();
    hook(
        &h,
        &pre_tool(
            &parent,
            "Bash",
            heredoc(&format!("{}/heredoc.txt", s(&root))),
        ),
    );
    let index =
        std::fs::read_to_string(h.config_dir.join("sessions").join(format!("{SID}.json"))).unwrap();
    assert!(index.contains(&s(&root)));
}

#[test]
fn heredoc_parsing_stops_at_the_terminator_line() {
    let codex = adapter("codex").unwrap();
    let input = json!({"tool_name": "Bash", "tool_input": {"command": "apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: a.txt\n+a\n*** End Patch\nEOF\necho '*** Add File: x.txt'"}});
    assert_eq!(codex.tools(&input), vec![touch(TouchKind::Read, "a.txt")]);
    let unquoted = json!({"tool_name": "Bash", "tool_input": {"command": "apply_patch << END\n*** Begin Patch\n*** Delete File: b.txt\n*** End Patch\nEND\n*** Update File: y.txt"}});
    assert_eq!(
        codex.tools(&unquoted),
        vec![touch(TouchKind::Read, "b.txt")]
    );
}

#[test]
fn no_session_id_and_stdin_that_is_not_json_exit_0_nothing_printed() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    let mut no_session = post_tool(&root, "apply_patch", patch(&["*** Add File: n.txt", "+n"]));
    no_session.as_object_mut().unwrap().remove("session_id");
    assert_eq!(hook(&h, &no_session).code, 0);
    let bad = h.run_hook_raw("{not json", "codex", &[]);
    assert_eq!((bad.code, bad.stdout.as_str()), (0, ""));
}

#[test]
fn stop_asks_for_a_note_in_codex_s_block_shape_and_the_note_it_gets_carries_agent_codex() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    hook(&h, &codex_session_start(&root));
    hook(
        &h,
        &post_tool(
            &root,
            "apply_patch",
            patch(&["*** Update File: a.txt", "@@", "-init", "+x"]),
        ),
    );
    let ask = stop(&h, &stop_event(&root, false));
    assert_eq!(ask.code, 0);
    let out: Value = serde_json::from_str(&ask.stdout).unwrap();
    assert_eq!(out["decision"], "block");
    let pending = h.workdir.join("notes").join(format!("{SID}.md"));
    assert!(out["reason"].as_str().unwrap().contains(&s(&pending)));
    write_pending(&h, &note_text("Codex viết ghi chú này"));
    assert_eq!(stop(&h, &stop_event(&root, true)).stdout, "");
    let all = notes(&h);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0]["agent"], "codex");
}

#[test]
fn session_end_exits_at_once_and_the_automatic_note_reaches_the_hub() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    hook(&h, &codex_session_start(&root));
    hook(
        &h,
        &post_tool(
            &root,
            "apply_patch",
            patch(&["*** Update File: a.txt", "@@", "-init", "+x"]),
        ),
    );
    let r = hook(&h, &session_end(&root));
    assert_eq!((r.code, r.stdout.as_str()), (0, ""));
    let end = Instant::now() + Duration::from_millis(4000);
    let mut unwritten = h.state()["unwritten"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    while unwritten.is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
        unwritten = h.state()["unwritten"]
            .as_array()
            .cloned()
            .unwrap_or_default();
    }
    assert_eq!(unwritten.len(), 1);
    assert_eq!(unwritten[0]["files"], json!(["a.txt"]));
}

#[test]
fn a_note_written_through_the_codex_adapter_carries_agent_codex_and_is_shown_to_a_claude_code_session(
) {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    hook(&h, &codex_session_start(&root));
    hook(
        &h,
        &post_tool(
            &root,
            "apply_patch",
            patch(&["*** Update File: a.txt", "@@", "-init", "+x"]),
        ),
    );
    stop(&h, &stop_event(&root, false));
    write_pending(&h, &note_text("Codex đang làm dở phần kê đơn"));
    stop(&h, &stop_event(&root, true));
    let all = notes(&h);
    assert_eq!(
        all.iter().map(|n| n["agent"].clone()).collect::<Vec<_>>(),
        vec![json!("codex")]
    );

    let claude = h.run_hook(&session_start(&root, "claude-sess", "startup"));
    assert!(context_of(&claude.stdout)
        .unwrap()
        .contains("Codex đang làm dở phần kê đơn"));
}

#[test]
fn hub_down_every_codex_hook_exits_0_with_empty_stdout_in_under_2_s() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    h.write_config("http://127.0.0.1:1", true);
    let runs = [
        hook(&h, &codex_session_start(&root)),
        hook(
            &h,
            &codex_prompt(&root, &format!("Sửa tiếp {FEATURE} giúp tôi")),
        ),
        hook(
            &h,
            &post_tool(
                &root,
                "apply_patch",
                patch(&["*** Update File: a.txt", "@@", "-init", "+x"]),
            ),
        ),
        hook(
            &h,
            &pre_tool(
                &root,
                "Bash",
                json!({"command": "apply_patch <<'EOF'\n*** Begin Patch\n*** Add File: h.txt\n+h\n*** End Patch\nEOF"}),
            ),
        ),
        stop(&h, &stop_event(&root, true)),
        hook(&h, &session_end(&root)),
    ];
    for r in runs {
        assert_eq!(r.code, 0);
        assert_eq!(r.stdout, "");
        assert!(r.ms < budget_ms(2000) as u128, "{} ms", r.ms);
    }
}

// ---- codex install package ----

/// Stand-in for `codex app-server`: hooks/list read from `<home>/hooks.json` with the key shape Codex uses (`<path>:<event>:<group>:<hook>`), and config
/// edits applied to an in-memory table. No Codex binary runs in tests.
struct FakeApp {
    home: PathBuf,
    config: Value,
}

fn snake(e: &str) -> String {
    let mut out = String::new();
    let mut prev_lower = false;
    for c in e.chars() {
        if c.is_ascii_uppercase() && prev_lower {
            out.push('_');
        }
        prev_lower = c.is_ascii_lowercase();
        out.push(c.to_ascii_lowercase());
    }
    out
}

impl AppServer for FakeApp {
    fn hooks_list(&mut self) -> anyhow::Result<Vec<HookInfo>> {
        let file = self.home.join("hooks.json");
        if !file.exists() {
            return Ok(vec![]);
        }
        let parsed: Value = serde_json::from_str(&std::fs::read_to_string(&file)?)?;
        let mut out = vec![];
        for (event, groups) in parsed
            .get("hooks")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default()
        {
            for (gi, g) in groups.as_array().unwrap().iter().enumerate() {
                for (hi, x) in g["hooks"].as_array().unwrap().iter().enumerate() {
                    let key = format!("{}:{}:{gi}:{hi}", file.display(), snake(&event));
                    let command = x["command"].as_str().unwrap().to_string();
                    let matcher = g.get("matcher").and_then(Value::as_str).unwrap_or("");
                    let hash = format!(
                        "sha256:{:x}",
                        Sha256::digest(format!("{matcher}|{command}").as_bytes())
                    );
                    let trusted = self
                        .config
                        .get("hooks")
                        .and_then(|h| h.get("state"))
                        .and_then(|st| st.get(&key))
                        .is_some_and(|v| !v.is_null());
                    out.push(HookInfo {
                        key,
                        command,
                        current_hash: hash,
                        source_path: file.to_string_lossy().into_owned(),
                        trust_status: if trusted { "trusted" } else { "untrusted" }.into(),
                    });
                }
            }
        }
        Ok(out)
    }

    fn read_config(&mut self) -> anyhow::Result<Value> {
        Ok(self.config.clone())
    }

    fn batch_write(&mut self, edits: &[ConfigEdit]) -> anyhow::Result<()> {
        for e in edits {
            let mut path: Vec<&str> = e.key_path.split('.').collect();
            let last = path.pop().unwrap();
            let mut o = &mut self.config;
            for k in path {
                if o.get(k).is_none() {
                    o[k] = json!({});
                }
                o = o.get_mut(k).unwrap();
            }
            if e.value.is_null() {
                o.as_object_mut().unwrap().remove(last);
            } else if e.merge_strategy == Merge::Upsert && o.get(last).is_some_and(Value::is_object)
            {
                let target = o[last].as_object_mut().unwrap();
                for (k, v) in e.value.as_object().unwrap() {
                    target.insert(k.clone(), v.clone());
                }
            } else {
                o[last] = e.value.clone();
            }
        }
        Ok(())
    }
}

fn fake(home: &Path, config: Value) -> FakeApp {
    FakeApp {
        home: home.to_path_buf(),
        config,
    }
}

#[test]
fn installing_the_codex_package_into_a_temp_config_dir_keeps_an_existing_config_entry() {
    let mut h = TestHub::new();
    let bin = binary().to_path_buf();
    let home = h.tmp();
    let user_hook = json!({"hooks": [{"type": "command", "command": "echo mine"}]});
    std::fs::write(
        home.join("hooks.json"),
        serde_json::to_string_pretty(&json!({"hooks": {"Stop": [user_hook]}})).unwrap(),
    )
    .unwrap();
    std::fs::create_dir_all(home.join("skills").join("theirs")).unwrap();
    std::fs::write(
        home.join("skills").join("theirs").join("SKILL.md"),
        "---\nname: theirs\n---\n",
    )
    .unwrap();
    std::fs::write(home.join("AGENTS.md"), "# của người dùng\n").unwrap();
    let user_key = format!("{}:stop:0:0", home.join("hooks.json").display());
    let mut app = fake(
        &home,
        json!({"model": "o-user", "mcp_servers": {"mine": {"command": "echo"}}, "hooks": {"state": {user_key.clone(): {"trusted_hash": "sha256:user"}}}}),
    );

    install_with(&home, &bin, &mut app).unwrap();
    let after_once = (
        std::fs::read_to_string(home.join("hooks.json")).unwrap(),
        serde_json::to_string(&app.config).unwrap(),
    );
    install_with(&home, &bin, &mut app).unwrap(); // installing twice changes nothing
    assert_eq!(
        std::fs::read_to_string(home.join("hooks.json")).unwrap(),
        after_once.0
    );
    assert_eq!(serde_json::to_string(&app.config).unwrap(), after_once.1);

    let hooks = serde_json::from_str::<Value>(&after_once.0).unwrap()["hooks"].clone();
    assert_eq!(hooks["Stop"][0], user_hook); // the user's entry is kept, first
    let mut keys: Vec<&String> = hooks.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "PostToolUse",
            "PreToolUse",
            "SessionEnd",
            "SessionStart",
            "Stop",
            "UserPromptSubmit"
        ]
    );
    let ours: Vec<HookInfo> = app
        .hooks_list()
        .unwrap()
        .into_iter()
        .filter(|x| x.command.contains("--agent codex"))
        .collect();
    assert_eq!(ours.len(), 6);
    for x in &ours {
        assert_eq!(
            app.config["hooks"]["state"][&x.key],
            json!({"trusted_hash": x.current_hash})
        );
    }
    // launch: was `bun '<root>/plugin/hooks/stop.ts' --agent codex`; now the ctxhub binary
    assert_eq!(
        hooks["Stop"][1]["hooks"][0]["command"],
        json!(format!("'{}' stop --agent codex", bin.display()))
    );
    assert_eq!(
        hooks["SessionStart"][0]["hooks"][0]["command"],
        json!(format!("'{}' hook --agent codex", bin.display()))
    );
    assert_eq!(hooks["SessionEnd"][0]["hooks"][0]["timeout"], 3);
    assert_eq!(hooks["PostToolUse"][0]["matcher"], "apply_patch|^Bash$");
    assert_eq!(hooks["PreToolUse"][0]["matcher"], "^Bash$");

    assert_eq!(app.config["model"], "o-user");
    assert_eq!(
        app.config["mcp_servers"]["mine"],
        json!({"command": "echo"})
    );
    assert_eq!(
        app.config["mcp_servers"]["ctxhub"],
        json!({"command": bin.to_string_lossy(), "args": ["bridge"], "env_vars": ["CTXHUB_CONFIG_DIR"]})
    );
    assert_eq!(
        app.config["hooks"]["state"][&user_key],
        json!({"trusted_hash": "sha256:user"})
    );
    // no token and no absolute path other than the binary's folder or this home in what Codex reads
    let skill =
        std::fs::read_to_string(home.join("skills").join("ctxhub").join("SKILL.md")).unwrap();
    let written = format!("{}{}{skill}", after_once.0, after_once.1);
    assert!(!written.contains(&h.token));
    let bin_dir = s(bin.parent().unwrap());
    for m in regex::Regex::new(r#"/[^\s'"]+"#)
        .unwrap()
        .find_iter(&written)
    {
        let p = m.as_str();
        if p.starts_with("/Users")
            || p.starts_with("/home")
            || p.starts_with("/private")
            || p.starts_with("/var")
        {
            assert!(
                p.starts_with(&bin_dir)
                    || p.starts_with(&s(&home))
                    || p.starts_with(&s(&std::fs::canonicalize(&home).unwrap())),
                "{p}"
            );
        }
    }
    assert!(!regex::Regex::new(r"/(Users|home|private)/")
        .unwrap()
        .is_match(&skill));
    assert_eq!(
        std::fs::read_to_string(home.join("AGENTS.md")).unwrap(),
        "# của người dùng\n"
    );

    uninstall_with(&home, &mut app).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&std::fs::read_to_string(home.join("hooks.json")).unwrap())
            .unwrap(),
        json!({"hooks": {"Stop": [user_hook]}})
    );
    assert_eq!(
        app.config,
        json!({"model": "o-user", "mcp_servers": {"mine": {"command": "echo"}}, "hooks": {"state": {user_key: {"trusted_hash": "sha256:user"}}}})
    );
    assert!(!home.join("skills").join("ctxhub").exists());
    assert!(home.join("skills").join("theirs").join("SKILL.md").exists());
}

#[test]
fn a_hook_the_user_adds_after_ours_keeps_its_trust_through_a_reinstall_and_an_uninstall() {
    let mut h = TestHub::new();
    let bin = binary().to_path_buf();
    let home = h.tmp();
    let mut app = fake(&home, json!({}));
    install_with(&home, &bin, &mut app).unwrap();
    let file = home.join("hooks.json");
    let theirs = json!({"hooks": [{"type": "command", "command": "echo later"}]});
    let mut with_theirs: Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    with_theirs["hooks"]["Stop"]
        .as_array_mut()
        .unwrap()
        .push(theirs.clone());
    std::fs::write(
        &file,
        serde_json::to_string_pretty(&with_theirs).unwrap() + "\n",
    )
    .unwrap();
    let their_key = format!("{}:stop:1:0", file.display());
    let their_hash = app
        .hooks_list()
        .unwrap()
        .into_iter()
        .find(|x| x.key == their_key)
        .unwrap()
        .current_hash;
    app.config["hooks"]["state"][&their_key] = json!({"trusted_hash": their_hash});
    let before = std::fs::read_to_string(&file).unwrap();

    install_with(&home, &bin, &mut app).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);
    assert_eq!(
        app.config["hooks"]["state"][&their_key],
        json!({"trusted_hash": their_hash})
    );

    uninstall_with(&home, &mut app).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&std::fs::read_to_string(&file).unwrap()).unwrap(),
        json!({"hooks": {"Stop": [theirs]}})
    );
    assert_eq!(
        app.config["hooks"]["state"],
        json!({format!("{}:stop:0:0", file.display()): {"trusted_hash": their_hash}})
    );
}

#[test]
fn an_mcp_entry_of_the_user_s_under_the_same_name_is_not_overwritten() {
    let mut h = TestHub::new();
    let home = h.tmp();
    let mut app = fake(
        &home,
        json!({"mcp_servers": {"ctxhub": {"command": "node", "args": ["their.js"]}}}),
    );
    let err = install_with(&home, binary(), &mut app).unwrap_err();
    assert!(err.to_string().contains("ctxhub"), "{err}");
    assert_eq!(
        app.config["mcp_servers"]["ctxhub"],
        json!({"command": "node", "args": ["their.js"]})
    );
    assert!(!home.join("hooks.json").exists());
}

#[test]
fn uninstall_with_nothing_installed_leaves_a_fresh_home_as_it_was() {
    let mut h = TestHub::new();
    let home = h.tmp();
    let mut app = fake(&home, json!({}));
    uninstall_with(&home, &mut app).unwrap();
    assert_eq!(std::fs::read_dir(&home).unwrap().count(), 0);
    assert_eq!(app.config, json!({}));
}

// ---- beyond the TS cases: what the Bun -> binary switch adds ----

#[test]
fn a_hook_installed_by_the_bun_version_is_replaced_in_place_by_a_reinstall() {
    let mut h = TestHub::new();
    let bin = binary().to_path_buf();
    let home = h.tmp();
    let mut app = fake(&home, json!({}));
    install_with(&home, &bin, &mut app).unwrap();
    // what codex/install.ts wrote: the same groups with bun commands
    let file = home.join("hooks.json");
    let text = std::fs::read_to_string(&file)
        .unwrap()
        .replace(
            &format!("'{}' hook", bin.display()),
            "bun '/old/plugin/hooks/hook.ts'",
        )
        .replace(
            &format!("'{}' stop", bin.display()),
            "bun '/old/plugin/hooks/stop.ts'",
        );
    assert!(text.contains("bun '/old/plugin/hooks/hook.ts' --agent codex"));
    std::fs::write(&file, &text).unwrap();
    install_with(&home, &bin, &mut app).unwrap();
    let now = std::fs::read_to_string(&file).unwrap();
    assert!(!now.contains("bun "));
    assert_eq!(
        serde_json::from_str::<Value>(&now).unwrap()["hooks"]["Stop"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

// ---- fix round 1 ----

#[test]
fn codex_stop_without_claude_plugin_root_names_a_template_that_exists() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    hook(&h, &codex_session_start(&root));
    hook(
        &h,
        &post_tool(
            &root,
            "apply_patch",
            patch(&["*** Update File: a.txt", "@@", "-init", "+x"]),
        ),
    );
    // the way Codex runs it: no CLAUDE_PLUGIN_ROOT, a binary that has no plugin/ folder beside it
    let env = [
        ("CTXHUB_CONFIG_DIR", s(&h.config_dir)),
        ("CTXHUB_WORKDIR", s(&h.workdir)),
    ];
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let ask = common::run_ctxhub(
        &["stop", "--agent", "codex"],
        &stop_event(&root, false).to_string(),
        &env,
    );
    assert_eq!(ask.code, 0);
    let out: Value = serde_json::from_str(&ask.stdout).unwrap();
    let template = h.config_dir.join("templates").join("work-note.md");
    assert!(
        out["reason"].as_str().unwrap().contains(&s(&template)),
        "{}",
        out["reason"]
    );
    let expected = std::fs::read_to_string(
        common::repo_root()
            .join("plugin")
            .join("templates")
            .join("work-note.md"),
    )
    .unwrap();
    assert_eq!(std::fs::read_to_string(&template).unwrap(), expected);
}

#[test]
fn install_keeps_the_mode_of_an_existing_hooks_file_and_leaves_no_temp_file() {
    use std::os::unix::fs::PermissionsExt;
    let mut h = TestHub::new();
    let home = h.tmp();
    let file = home.join("hooks.json");
    std::fs::write(&file, "{\"hooks\": {}}").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let mut app = fake(&home, json!({}));
    install_with(&home, binary(), &mut app).unwrap();
    assert_eq!(
        std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let names: Vec<String> = std::fs::read_dir(&home)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(names.iter().all(|n| !n.contains(".tmp-")), "{names:?}");
}
