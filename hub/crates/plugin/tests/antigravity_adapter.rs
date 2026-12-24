//! Port of tests/antigravity-adapter.test.ts
//!
//! The hook cases run the built `ctxhub hook --agent antigravity` / `ctxhub stop --agent antigravity` as real processes (launch: was `bun hook.ts`).
//! The package is built around the ctxhub binary: `<pkg>/ctxhub` (commands `./ctxhub hook ...`), templates at `<pkg>/plugin/templates` where the binary's own
//! lookup (`<binary dir>/plugin/templates`) finds them. A package has no `core/`, `hooks/` or `bin/` of TypeScript to list.
mod common;

use common::{
    binary, budget_ms, note_input, run_ctxhub, session_start as claude_session_start, TestHub,
    FEATURE, ORIGIN,
};
use ctxhub_plugin::adapters::{adapter, CanonicalEvent, ToolTouch, TouchKind};
use ctxhub_plugin::install::antigravity::{
    build_plugin, install_with, uninstall_with, AgyOut, PLUGIN_NAME,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const CONV: &str = "00000000-0000-0000-0000-00000000a001";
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
    h.run_hook_as(input, "antigravity")
}

fn stop(h: &TestHub, input: &Value) -> common::HookRun {
    h.run_stop_agent(input, Some("antigravity"))
}

// Field sets as docs/hook-contract.md records them for agy 1.5.10 (values made up).
fn common_fields(cwd: &Path, last_user_input: &str) -> Value {
    json!({
        "artifactDirectoryPath": "/tmp/fake/brain/x", "conversationId": CONV, "cwd": s(cwd), "lastUserInput": last_user_input, "modelName": "gemini-3.1-pro-low",
        "transcriptPath": "/tmp/fake/brain/x/transcript_full.jsonl", "workspacePaths": [s(cwd)],
    })
}

fn with(mut v: Value, extra: Value) -> Value {
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

fn session_start(cwd: &Path, text: &str) -> Value {
    with(
        common_fields(cwd, text),
        json!({"hookEventName": "SessionStart"}),
    )
}

fn pre_invocation(cwd: &Path, text: &str, n: i64) -> Value {
    with(
        common_fields(cwd, text),
        json!({"hookEventName": "PreInvocation", "invocationNum": n, "initialNumSteps": 1}),
    )
}

fn post_tool(cwd: &Path, name: &str, args: Value, error: &str) -> Value {
    with(
        common_fields(cwd, "edit some files"),
        json!({"hookEventName": "PostToolUse", "stepIdx": 3, "toolCall": {"id": "t1", "name": name, "args": args}, "error": error}),
    )
}

fn stop_event(cwd: &Path, execution_num: i64) -> Value {
    with(
        common_fields(cwd, "edit some files"),
        json!({"hookEventName": "Stop", "executionNum": execution_num, "continuationActive": false, "terminationReason": "NO_TOOL_CALL", "fullyIdle": true, "error": ""}),
    )
}

fn injected(stdout: &str) -> String {
    serde_json::from_str::<Value>(stdout).unwrap()["injectSteps"][0]["systemMessage"]
        ["systemMessage"]
        .as_str()
        .unwrap()
        .to_string()
}

fn journal_of(h: &TestHub) -> Value {
    h.merged_journal(CONV)
}

fn note_text(doing: &str) -> String {
    TITLES
        .iter()
        .map(|t| format!("## {t}\n{}\n", if *t == "Đang làm dở" { doing } else { "" }))
        .collect::<Vec<_>>()
        .join("\n")
}

fn notes(h: &TestHub) -> Vec<Value> {
    h.state()["notes"].as_array().cloned().unwrap_or_default()
}

fn quiet(r: &common::HookRun) -> bool {
    r.code == 0 && r.stdout.is_empty() && r.stderr.is_empty()
}

fn touch(kind: TouchKind, path: &str) -> ToolTouch {
    ToolTouch {
        kind,
        path: path.into(),
        line: None,
        end_line: None,
    }
}

// ---- antigravity adapter ----

#[test]
fn maps_the_events_the_contract_observed_and_nothing_else() {
    let agy = adapter("antigravity").unwrap();
    assert_eq!(agy.id, "antigravity");
    let of = |input: Value| agy.event_of(&input);
    let file =
        json!({"toolCall": {"name": "edit_file", "args": {"Path": "/r/a.txt"}}, "error": ""});
    let with_file = |name: &str| with(file.clone(), json!({"hookEventName": name}));
    assert_eq!(
        of(json!({"hookEventName": "SessionStart"})),
        Some(CanonicalEvent::SessionStart)
    );
    assert_eq!(
        of(json!({"hookEventName": "PreInvocation", "invocationNum": 0})),
        Some(CanonicalEvent::Prompt)
    );
    assert_eq!(of(with_file("PostToolUse")), Some(CanonicalEvent::Tool));
    assert_eq!(
        of(json!({"hookEventName": "Stop", "executionNum": 0})),
        Some(CanonicalEvent::Stop)
    );
    // only the first invocation of a user message is a prompt (a later one, also after a forced continue, is not)
    assert_eq!(
        of(json!({"hookEventName": "PreInvocation", "invocationNum": 1})),
        None
    );
    assert_eq!(
        of(json!({"hookEventName": "PreInvocation", "invocationNum": 6})),
        None
    );
    assert_eq!(of(json!({"hookEventName": "PreInvocation"})), None);
    assert_eq!(of(with_file("PreToolUse")), Some(CanonicalEvent::ToolPre));
    // events the contract says do not exist or carry nothing the core needs
    for name in [
        "SessionEnd",
        "UserPromptSubmit",
        "PostInvocation",
        "PreModelRequest",
        "",
    ] {
        assert_eq!(of(with_file(name)), None, "{name}");
    }
    assert_eq!(of(json!({})), None);
    assert_eq!(agy.event_of(&Value::Null), None);
    // a failed tool, a relative or missing path, a shell command, an MCP call and a name never observed: not a tool event
    let post = |tool_call: Value, error: &str| {
        of(json!({"hookEventName": "PostToolUse", "toolCall": tool_call, "error": error}))
    };
    assert_eq!(
        post(
            file["toolCall"].clone(),
            "target content not found in the file"
        ),
        None
    );
    assert_eq!(
        post(json!({"name": "read_file", "args": {"Path": "a.txt"}}), ""),
        None
    );
    assert_eq!(post(json!({"name": "edit_file", "args": {}}), ""), None);
    assert_eq!(post(json!({"name": "edit_file"}), ""), None);
    assert_eq!(
        post(
            json!({"name": "run_command", "args": {"CommandLine": "cat /r/a.txt"}}),
            ""
        ),
        None
    );
    assert_eq!(
        post(
            json!({"name": "call_mcp_tool", "args": {"ToolName": "hub_state"}}),
            ""
        ),
        None
    );
    assert_eq!(
        post(
            json!({"name": "view_file", "args": {"Path": "/r/a.txt"}}),
            ""
        ),
        None
    );
    assert_eq!(
        post(
            json!({"name": "multi_replace_file_content", "args": {"Path": "/r/a.txt"}}),
            ""
        ),
        None
    );
}

#[test]
fn tool_reads_one_absolute_path_from_the_three_file_tools() {
    let agy = adapter("antigravity").unwrap();
    let t = |name: &str, args: Value, error: &str| {
        agy.tool(&json!({"toolCall": {"name": name, "args": args}, "error": error}))
    };
    assert_eq!(
        t("read_file", json!({"Path": "/r/a.txt"}), ""),
        Some(touch(TouchKind::Read, "/r/a.txt"))
    );
    assert_eq!(
        t(
            "edit_file",
            json!({"Path": "/r/a.txt", "Target": "x", "Replacement": "y"}),
            ""
        ),
        Some(touch(TouchKind::Edit, "/r/a.txt"))
    );
    assert_eq!(
        t(
            "write_file",
            json!({"Path": "/r/src/new.txt", "Content": "z"}),
            ""
        ),
        Some(touch(TouchKind::Edit, "/r/src/new.txt"))
    );
    assert_eq!(
        t(
            "edit_file",
            json!({"Path": "/r/a.txt"}),
            "file does not exist"
        ),
        None
    );
    assert_eq!(t("edit_file", json!({"Path": "src/a.txt"}), ""), None);
    assert_eq!(t("edit_file", json!({"Path": 5}), ""), None);
    assert_eq!(t("run_command", json!({"CommandLine": "echo x"}), ""), None);
    assert_eq!(t("toString", json!({"Path": "/r/a.txt"}), ""), None);
    assert_eq!(agy.tool(&json!({})), None);
}

#[test]
fn session_id_working_directory_and_prompt_come_from_the_antigravity_fields() {
    let agy = adapter("antigravity").unwrap();
    assert_eq!(
        agy.session_id(&json!({"conversationId": CONV, "session_id": "other"})),
        CONV
    );
    assert_eq!(agy.session_id(&json!({})), "");
    assert_eq!(
        agy.cwd(&json!({"cwd": "/r", "workspacePaths": ["/w"]})),
        "/r"
    );
    assert_eq!(agy.cwd(&json!({"workspacePaths": ["/w", "/v"]})), "/w");
    assert_eq!(agy.cwd(&json!({"cwd": "", "workspacePaths": ["/w"]})), "/w");
    assert_eq!(agy.cwd(&json!({})), "");
    assert_eq!(
        agy.prompt(&json!({"lastUserInput": "sửa tiếp", "prompt": "no"})),
        "sửa tiếp"
    );
    assert_eq!(agy.prompt(&json!({})), "");
}

#[test]
fn context_and_block_use_the_contract_s_shapes_a_tool_event_has_no_context_channel() {
    let agy = adapter("antigravity").unwrap();
    let ctx = |event, body| serde_json::from_str::<Value>(&agy.context(event, body, None)).unwrap();
    assert_eq!(
        ctx(CanonicalEvent::SessionStart, "x"),
        json!({"injectSteps": [{"systemMessage": {"systemMessage": "x"}}]})
    );
    assert_eq!(
        ctx(CanonicalEvent::Prompt, "y"),
        json!({"injectSteps": [{"systemMessage": {"systemMessage": "y"}}]})
    );
    assert_eq!(agy.context(CanonicalEvent::Tool, "z", None), "");
    assert_eq!(agy.context(CanonicalEvent::Stop, "w", None), "");
    assert_eq!(agy.context(CanonicalEvent::SessionEnd, "w", None), "");
    assert_eq!(
        serde_json::from_str::<Value>(&agy.block("vì sao")).unwrap(),
        json!({"decision": "continue", "reason": "vì sao"})
    );
}

#[test]
fn a_stop_after_a_forced_continuation_is_recognised_by_execution_num_above_0_in_the_adapter() {
    let agy = adapter("antigravity").unwrap();
    assert_eq!(
        agy.stop_continued(&json!({"executionNum": 0, "continuationActive": false})),
        Some(false)
    );
    assert_eq!(
        agy.stop_continued(&json!({"executionNum": 1, "continuationActive": false})),
        Some(true)
    );
    assert_eq!(agy.stop_continued(&json!({"executionNum": 3})), Some(true));
    assert_eq!(
        agy.stop_continued(&json!({"continuationActive": true})),
        Some(false)
    ); // observed to be false when the docs say true: not used
    assert_eq!(agy.stop_continued(&json!({})), Some(false));
    // the other two adapters keep reading stop_hook_active in the stop handler
    assert_eq!(
        adapter("claude-code").unwrap().stop_continued(&json!({})),
        None
    );
    assert_eq!(adapter("codex").unwrap().stop_continued(&json!({})), None);
}

#[test]
fn core_events_and_the_stop_handler_hold_no_antigravity_event_field_or_tool_name() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let dir = src.join("events");
    // launch: was core/events/*.ts + stop.ts + hook.ts; the Rust equivalents are src/events/*.rs and src/hook.rs
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "rs"))
        .collect();
    assert!(files.len() >= 2);
    files.push(src.join("hook.rs"));
    let banned = [
        r"\bPreInvocation\b",
        r"\bPostInvocation\b",
        r"\binvocationNum\b",
        r"\bexecutionNum\b",
        r"\bconversationId\b",
        r"\blastUserInput\b",
        r"\binjectSteps\b",
        r"\bworkspacePaths\b",
        "\"read_file\"",
        "\"edit_file\"",
        "\"write_file\"",
        "\"run_command\"",
        r"(?i)\bantigravity\b",
    ];
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        for b in banned {
            assert!(
                !regex::Regex::new(b).unwrap().is_match(&text),
                "{} has {b}",
                f.display()
            );
        }
    }
}

// ---- antigravity hooks ----

#[test]
fn session_start_the_state_block_with_a_note_claude_code_wrote_in_the_injection_shape() {
    let mut h = TestHub::new();
    h.post_note(&note_input(1, json!({"agent": "claude-code"})));
    let root = h.make_repo(Some(ORIGIN));
    let r = hook(&h, &session_start(&root, ""));
    assert_eq!(r.code, 0);
    assert_eq!(r.stderr, "");
    assert!(injected(&r.stdout).contains("Đang làm dở số 1"));
}

#[test]
fn the_state_block_and_the_recall_keep_the_existing_byte_caps() {
    let mut h = TestHub::new();
    for n in 1..=9 {
        h.post_note(&note_input(
            n,
            json!({
                "refs": {"files": [format!("F{n}.cs")], "symbols": [], "features": [FEATURE], "tickets": []},
                "sections": {"doing": format!("Đang làm dở số {n} {}", "mô tả dài ".repeat(60)), "done": "", "decisions": "", "abandoned": "", "pointers": "", "next": ""},
            }),
        ));
    }
    let root = h.make_repo(Some(ORIGIN));
    let state = hook(&h, &session_start(&root, ""));
    assert!(injected(&state.stdout).len() <= 4096);
    let recall = hook(
        &h,
        &pre_invocation(&root, &format!("Sửa tiếp {FEATURE} giúp tôi"), 0),
    );
    assert!(injected(&recall.stdout).len() <= 2048);
}

#[test]
fn pre_invocation_recall_on_the_first_invocation_nothing_on_the_others() {
    let mut h = TestHub::new();
    h.post_note(&note_input(
        1,
        json!({"refs": {"files": ["F1.cs"], "symbols": [], "features": [FEATURE], "tickets": []}}),
    ));
    let root = h.make_repo(Some(ORIGIN));
    let text = format!("Sửa tiếp {FEATURE} giúp tôi");
    let later = hook(&h, &pre_invocation(&root, &text, 3));
    assert_eq!((later.code, later.stdout.as_str()), (0, ""));
    let first = hook(&h, &pre_invocation(&root, &text, 0));
    assert_eq!(first.code, 0);
    assert!(injected(&first.stdout).contains("Đang làm dở số 1"));
    // a hit shown once is not shown again in the session
    assert_eq!(hook(&h, &pre_invocation(&root, &text, 0)).stdout, "");
}

#[test]
fn pre_invocation_a_prompt_that_matches_nothing_prints_nothing() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    let r = hook(&h, &pre_invocation(&root, "xin chào", 0));
    assert_eq!((r.code, r.stdout.as_str()), (0, ""));
}

#[test]
fn post_tool_use_an_edit_lands_in_the_journal_a_read_marks_the_repo_touched_neither_prints_anything(
) {
    let mut h = TestHub::new();
    h.post_note(&note_input(
        1,
        json!({"refs": {"files": ["a.txt"], "symbols": [], "features": [], "tickets": []}}),
    )); // a file hint exists, but cannot be delivered
    let root = h.make_repo(Some(ORIGIN));
    let real = s(&root);
    hook(&h, &session_start(&root, ""));
    let read = hook(
        &h,
        &post_tool(
            &root,
            "read_file",
            json!({"Path": format!("{real}/a.txt")}),
            "",
        ),
    );
    assert!(quiet(&read), "{read:?}");
    assert!(
        std::fs::read_to_string(h.config_dir.join("sessions").join(format!("{CONV}.json")))
            .unwrap()
            .contains(&real)
    );
    assert_eq!(journal_of(&h)["edited"], json!([]));
    let edit = hook(
        &h,
        &post_tool(
            &root,
            "edit_file",
            json!({"Path": format!("{real}/a.txt"), "Target": "init", "Replacement": "x"}),
            "",
        ),
    );
    assert!(quiet(&edit), "{edit:?}");
    let write = hook(
        &h,
        &post_tool(
            &root,
            "write_file",
            json!({"Path": format!("{real}/src/new.txt"), "Content": "z\n"}),
            "",
        ),
    );
    assert_eq!((write.code, write.stdout.as_str()), (0, ""));
    assert_eq!(journal_of(&h)["edited"], json!(["a.txt", "src/new.txt"]));
}

#[test]
fn post_tool_use_a_failed_tool_a_shell_command_an_mcp_call_and_a_path_outside_every_repo_leave_no_trace(
) {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    let real = s(&root);
    hook(&h, &session_start(&root, ""));
    let outside = h.tmp();
    let inputs = [
        post_tool(
            &root,
            "edit_file",
            json!({"Path": format!("{real}/a.txt"), "Target": "nope", "Replacement": "x"}),
            "target content not found in the file",
        ),
        post_tool(
            &root,
            "read_file",
            json!({"Path": format!("{real}/missing.txt")}),
            "file does not exist",
        ),
        post_tool(
            &root,
            "edit_file",
            json!({"Path": "a.txt", "Target": "i", "Replacement": "x"}),
            "",
        ),
        post_tool(&root, "edit_file", json!({}), ""),
        post_tool(
            &root,
            "run_command",
            json!({"CommandLine": "echo x > a.txt", "WaitMsBeforeAsync": 500}),
            "",
        ),
        post_tool(
            &root,
            "call_mcp_tool",
            json!({"ServerName": "ctxhub_hub", "ToolName": "hub_state", "Arguments": {}}),
            "",
        ),
        post_tool(
            &root,
            "edit_file",
            json!({"Path": format!("{}/x.txt", s(&outside)), "Target": "i", "Replacement": "x"}),
            "",
        ),
    ];
    for input in inputs {
        let r = hook(&h, &input);
        assert!(quiet(&r), "{r:?}");
    }
    assert_eq!(journal_of(&h)["edited"], json!([]));
}

#[test]
fn an_unknown_event_no_conversation_id_and_stdin_that_is_not_json_exit_0_nothing_printed() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    for input in [
        with(
            common_fields(&root, ""),
            json!({"hookEventName": "SessionEnd"}),
        ),
        with(
            common_fields(&root, ""),
            json!({"hookEventName": "PostInvocation", "invocationNum": 0}),
        ),
        with(
            common_fields(&root, ""),
            json!({"hookEventName": "SomethingNew"}),
        ),
    ] {
        let r = hook(&h, &input);
        assert_eq!((r.code, r.stdout.as_str()), (0, ""));
    }
    let mut no_conv = post_tool(
        &root,
        "edit_file",
        json!({"Path": format!("{}/a.txt", s(&root)), "Target": "i", "Replacement": "x"}),
        "",
    );
    no_conv.as_object_mut().unwrap().remove("conversationId");
    assert_eq!(hook(&h, &no_conv).code, 0);
    for raw in ["{not json", ""] {
        let r = h.run_hook_raw(raw, "antigravity", &[]);
        assert_eq!((r.code, r.stdout.as_str()), (0, ""));
    }
}

#[test]
fn a_repo_the_hub_does_not_know_stays_silent() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some("git@example.com:org/unknown.git"));
    let inputs = [
        session_start(&root, ""),
        pre_invocation(&root, &format!("Sửa tiếp {FEATURE}"), 0),
        post_tool(
            &root,
            "edit_file",
            json!({"Path": format!("{}/a.txt", s(&root)), "Target": "i", "Replacement": "x"}),
            "",
        ),
        stop_event(&root, 0),
    ];
    for input in inputs {
        let r = if input["hookEventName"] == "Stop" {
            stop(&h, &input)
        } else {
            hook(&h, &input)
        };
        assert!(quiet(&r), "{r:?}");
    }
    assert!(!h
        .workdir
        .join("sessions")
        .join(format!("{CONV}.json"))
        .exists());
}

#[test]
fn the_working_directory_falls_back_to_the_first_workspace_path() {
    let mut h = TestHub::new();
    h.post_note(&note_input(1, json!({})));
    let root = h.make_repo(Some(ORIGIN));
    let mut no_cwd = session_start(&root, "");
    no_cwd.as_object_mut().unwrap().remove("cwd");
    assert!(injected(&hook(&h, &no_cwd).stdout).contains("Đang làm dở số 1"));
}

#[test]
fn stop_blocks_once_with_the_continue_shape_when_there_are_unnoted_edits_and_not_again_after_the_continuation(
) {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    let real = s(&root);
    hook(&h, &session_start(&root, ""));
    hook(
        &h,
        &post_tool(
            &root,
            "edit_file",
            json!({"Path": format!("{real}/a.txt"), "Target": "init", "Replacement": "x"}),
            "",
        ),
    );
    let ask = stop(&h, &stop_event(&root, 0));
    assert_eq!(ask.code, 0);
    assert_eq!(ask.stderr, "");
    let out: Value = serde_json::from_str(&ask.stdout).unwrap();
    assert_eq!(out["decision"], "continue");
    let pending = h.workdir.join("notes").join(format!("{CONV}.md"));
    assert!(out["reason"].as_str().unwrap().contains(&s(&pending)));
    let mut keys: Vec<&String> = out.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["decision", "reason"]);

    // the agent writes the note, the forced continuation ends in a second stop: it submits and does not block again
    std::fs::create_dir_all(h.workdir.join("notes")).unwrap();
    std::fs::write(&pending, note_text("Antigravity viết ghi chú này")).unwrap();
    let second = stop(&h, &stop_event(&root, 1));
    assert!(quiet(&second), "{second:?}");
    let all = notes(&h);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0]["agent"], "antigravity");
    assert!(all[0]["sections"]["doing"]
        .as_str()
        .unwrap()
        .contains("Antigravity viết ghi chú này"));
}

#[test]
fn stop_a_stop_with_execution_num_1_does_not_block_even_with_unnoted_edits() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    hook(&h, &session_start(&root, ""));
    hook(
        &h,
        &post_tool(
            &root,
            "write_file",
            json!({"Path": format!("{}/new.txt", s(&root)), "Content": "n"}),
            "",
        ),
    );
    let r = stop(&h, &stop_event(&root, 1));
    assert_eq!((r.code, r.stdout.as_str()), (0, ""));
}

#[test]
fn stop_nothing_edited_nothing_to_ask() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    hook(&h, &session_start(&root, ""));
    let r = stop(&h, &stop_event(&root, 0));
    assert_eq!((r.code, r.stdout.as_str()), (0, ""));
}

#[test]
fn a_note_written_in_an_antigravity_session_carries_agent_antigravity_and_is_shown_to_a_claude_code_session(
) {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    hook(&h, &session_start(&root, ""));
    hook(
        &h,
        &post_tool(
            &root,
            "edit_file",
            json!({"Path": format!("{}/a.txt", s(&root)), "Target": "init", "Replacement": "x"}),
            "",
        ),
    );
    stop(&h, &stop_event(&root, 0));
    std::fs::create_dir_all(h.workdir.join("notes")).unwrap();
    std::fs::write(
        h.workdir.join("notes").join(format!("{CONV}.md")),
        note_text("Antigravity đang làm dở phần kê đơn"),
    )
    .unwrap();
    stop(&h, &stop_event(&root, 1));
    let all = notes(&h);
    assert_eq!(
        all.iter().map(|n| n["agent"].clone()).collect::<Vec<_>>(),
        vec![json!("antigravity")]
    );
    let claude = h.run_hook(&claude_session_start(&root, "claude-sess", "startup"));
    assert!(common::context_of(&claude.stdout)
        .unwrap()
        .contains("Antigravity đang làm dở phần kê đơn"));
}

#[test]
fn hub_down_every_antigravity_hook_exits_0_with_empty_stdout_in_under_2_s() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    h.write_config("http://127.0.0.1:1", true);
    let runs = [
        hook(&h, &session_start(&root, "")),
        hook(
            &h,
            &pre_invocation(&root, &format!("Sửa tiếp {FEATURE} giúp tôi"), 0),
        ),
        hook(
            &h,
            &post_tool(
                &root,
                "edit_file",
                json!({"Path": format!("{}/a.txt", s(&root)), "Target": "i", "Replacement": "x"}),
                "",
            ),
        ),
        stop(&h, &stop_event(&root, 1)),
    ];
    for r in runs {
        assert_eq!(r.code, 0);
        assert_eq!(r.stdout, "");
        assert!(r.ms < budget_ms(2000) as u128, "{} ms", r.ms);
    }
}

#[test]
fn the_claude_code_stop_hook_still_reads_stop_hook_active() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN));
    h.run_hook(&json!({"session_id": "cc-1", "cwd": s(&root), "hook_event_name": "SessionStart", "source": "startup"}));
    h.run_hook(&json!({"session_id": "cc-1", "cwd": s(&root), "hook_event_name": "PostToolUse", "tool_name": "Edit", "tool_input": {"file_path": format!("{}/a.txt", s(&root))}}));
    let run_stop = |active: bool| {
        // executionNum is not Claude Code's field
        h.run_stop(&json!({"session_id": "cc-1", "cwd": s(&root), "hook_event_name": "Stop", "stop_hook_active": active, "executionNum": 5})).stdout.trim().to_string()
    };
    assert_eq!(
        serde_json::from_str::<Value>(&run_stop(false)).unwrap()["decision"],
        "block"
    );
    assert_eq!(run_stop(true), "");
}

// ---- antigravity install package ----

fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).unwrap() {
        let e = e.unwrap();
        if e.file_type().unwrap().is_dir() {
            out.extend(files_under(&e.path()));
        } else {
            out.push(e.path());
        }
    }
    out.sort();
    out
}

fn read(dir: &Path, rel: &str) -> String {
    std::fs::read_to_string(dir.join(rel)).unwrap()
}

fn built(h: &mut TestHub) -> PathBuf {
    let dest = h.tmp().join("agy-plugin").join("ctxhub");
    build_plugin(&dest, binary()).unwrap();
    dest
}

#[test]
fn build_mode_writes_the_plugin_directory_the_contract_requires() {
    use std::os::unix::fs::PermissionsExt;
    let mut h = TestHub::new();
    let dest = built(&mut h);
    for f in [
        "plugin.json",
        "hooks.json",
        "mcp_config.json",
        "rules/AGENTS.md",
        "skills/ctxhub/SKILL.md",
        "ctxhub",
        "plugin/templates/work-note.md",
        "plugin/templates/summary.md",
    ] {
        assert!(dest.join(f).exists(), "{f}");
    }
    assert!(
        std::fs::metadata(dest.join("ctxhub"))
            .unwrap()
            .permissions()
            .mode()
            & 0o111
            != 0
    );
    assert!(!dest.join("hooks").join("hooks.json").exists()); // agy reads hooks.json at the plugin root only

    let manifest: Value = serde_json::from_str(&read(&dest, "plugin.json")).unwrap();
    assert_eq!(manifest["name"], PLUGIN_NAME);
    assert!(manifest["version"].is_string());
    assert!(manifest["description"].is_string());

    let hooks: Value = serde_json::from_str(&read(&dest, "hooks.json")).unwrap();
    assert_eq!(hooks.as_object().unwrap().len(), 1); // one named hook group, never a top-level "hooks" key
    let group = hooks.as_object().unwrap().values().next().unwrap().clone();
    let mut keys: Vec<&String> = group.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "PostToolUse",
            "PreInvocation",
            "PreToolUse",
            "SessionStart",
            "Stop"
        ]
    );
    // launch: was `bun ./hooks/hook.ts --agent antigravity`
    let hook_cmd =
        json!({"type": "command", "command": "./ctxhub hook --agent antigravity", "timeout": 5});
    assert_eq!(group["SessionStart"], json!([hook_cmd]));
    assert_eq!(group["PreInvocation"], json!([hook_cmd]));
    assert_eq!(
        group["PreToolUse"],
        json!([{"matcher": "read_file|run_command", "hooks": [hook_cmd]}])
    );
    assert_eq!(
        group["PostToolUse"],
        json!([{"matcher": "read_file|edit_file|write_file|run_command", "hooks": [hook_cmd]}])
    );
    assert_eq!(
        group["Stop"],
        json!([{"type": "command", "command": "./ctxhub stop --agent antigravity", "timeout": 30}])
    );

    let mcp: Value = serde_json::from_str(&read(&dest, "mcp_config.json")).unwrap();
    let servers: Vec<&Value> = mcp["mcpServers"].as_object().unwrap().values().collect();
    assert_eq!(servers.len(), 1);
    assert_eq!(servers[0]["command"], "./ctxhub");
    assert_eq!(servers[0]["args"], json!(["bridge"]));
    assert_eq!(
        servers[0].get("env").cloned().unwrap_or(json!({})),
        json!({})
    ); // no environment variable for the user to set
}

#[test]
fn the_built_package_has_no_absolute_path_under_the_home_directory_and_no_token() {
    let mut h = TestHub::new();
    let dest = built(&mut h);
    let home = std::env::var("HOME").unwrap_or_default();
    // the binary itself is not text (and carries its build paths); every other file is
    let files: Vec<PathBuf> = files_under(&dest)
        .into_iter()
        .filter(|f| f != &dest.join("ctxhub"))
        .collect();
    assert!(files.len() >= 7, "{files:?}");
    let users = regex::Regex::new(r"/(Users|home)/[A-Za-z0-9._-]+/").unwrap();
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        assert!(
            home.is_empty() || !text.contains(&home),
            "{} has the home directory",
            f.display()
        );
        assert!(!text.contains(&h.token), "{} has the token", f.display());
        assert!(!users.is_match(&text), "{} has a user path", f.display());
    }
    let private = regex::Regex::new(r"/(Users|home|private)/").unwrap();
    for f in ["rules/AGENTS.md", "skills/ctxhub/SKILL.md"] {
        assert!(!private.is_match(&read(&dest, f)));
    }
}

#[test]
fn the_package_carries_instructions_that_make_up_for_the_hooks_antigravity_lacks() {
    let mut h = TestHub::new();
    let dest = built(&mut h);
    let rules = read(&dest, "rules/AGENTS.md");
    let skill = read(&dest, "skills/ctxhub/SKILL.md");
    assert!(
        regex::Regex::new(r"^---\nname: ctxhub\ndescription: .+\n---\n")
            .unwrap()
            .is_match(&skill)
    );
    for text in [&rules, &skill] {
        assert!(text.contains("`hub`")); // ask the hub about a file before editing it
        assert!(text.contains("hub_note")); // write a work note before finishing
        assert!(text.contains("call_mcp_tool"));
        assert!(text.contains("\"antigravity\""));
    }
}

/// `<dest>/ctxhub <args>` from the plugin directory, the way agy runs a hook: no `CLAUDE_PLUGIN_ROOT` and the package's own binary.
fn run_in_package(h: &TestHub, dest: &Path, args: &[&str], input: &Value) -> common::HookRun {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(dest.join("ctxhub"));
    cmd.args(args)
        .current_dir(dest)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, _) in std::env::vars_os().filter_map(|(k, v)| k.to_str().map(|k| (k.to_string(), v))) {
        if (k.starts_with("CTXHUB_") && k != "CTXHUB_HOME") || k == "CLAUDE_PLUGIN_ROOT" {
            cmd.env_remove(k);
        }
    }
    cmd.env("CTXHUB_CONFIG_DIR", &h.config_dir)
        .env("CTXHUB_WORKDIR", &h.workdir);
    let started = std::time::Instant::now();
    let mut child = cmd.spawn().unwrap();
    let mut pipe = child.stdin.take().unwrap();
    let data = input.to_string();
    let writer = std::thread::spawn(move || {
        let _ = pipe.write_all(data.as_bytes());
    });
    let out = child.wait_with_output().unwrap();
    let _ = writer.join();
    common::HookRun {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        code: out.status.code().unwrap_or(-1),
        ms: started.elapsed().as_millis(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

#[test]
fn the_built_copy_runs_on_its_own_the_hooks_work_from_the_plugin_directory() {
    let mut h = TestHub::new();
    let dest = built(&mut h);
    h.post_note(&note_input(1, json!({"agent": "claude-code"})));
    let root = h.make_repo(Some(ORIGIN));
    let start = run_in_package(
        &h,
        &dest,
        &["hook", "--agent", "antigravity"],
        &session_start(&root, ""),
    );
    assert!(injected(&start.stdout).contains("Đang làm dở số 1"));
    run_in_package(
        &h,
        &dest,
        &["hook", "--agent", "antigravity"],
        &post_tool(
            &root,
            "edit_file",
            json!({"Path": format!("{}/a.txt", s(&root)), "Target": "init", "Replacement": "x"}),
            "",
        ),
    );
    let ask = run_in_package(
        &h,
        &dest,
        &["stop", "--agent", "antigravity"],
        &stop_event(&root, 0),
    );
    let out: Value = serde_json::from_str(&ask.stdout).unwrap();
    assert_eq!(out["decision"], "continue");
    // the template it names is inside the package (launch: <pkg>/templates/ became <pkg>/plugin/templates/, where the binary looks)
    let template = dest.join("plugin").join("templates").join("work-note.md");
    assert!(
        out["reason"].as_str().unwrap().contains(&s(&template)),
        "{}",
        out["reason"]
    );
    assert!(template.exists());
}

#[test]
fn the_built_bridge_started_from_the_plugin_directory_with_a_relative_path_answers_mcp_initialize()
{
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};
    let mut h = TestHub::new();
    let dest = built(&mut h);
    let mut child = Command::new("./ctxhub")
        .arg("bridge")
        .current_dir(&dest)
        .env("CTXHUB_CONFIG_DIR", &h.config_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}});
    writeln!(stdin, "{request}").unwrap();
    stdin.flush().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(stdout).read_line(&mut line);
        let _ = tx.send(line);
    });
    let first = rx.recv_timeout(std::time::Duration::from_secs(8));
    let _ = child.kill();
    let _ = child.wait();
    let line = first.expect("the bridge answered within 8 s");
    assert!(!serde_json::from_str::<Value>(line.trim()).unwrap()["result"]["serverInfo"].is_null());
}

#[test]
fn building_twice_gives_the_same_files_a_directory_that_is_not_ours_is_not_overwritten() {
    let mut h = TestHub::new();
    let parent = h.tmp();
    let dest = parent.join("ctxhub");
    build_plugin(&dest, binary()).unwrap();
    let snapshot = |d: &Path| {
        files_under(d)
            .into_iter()
            .map(|f| (f.clone(), std::fs::read(&f).unwrap()))
            .collect::<Vec<_>>()
    };
    let before = snapshot(&dest);
    build_plugin(&dest, binary()).unwrap();
    assert!(snapshot(&dest) == before);

    let mine = parent.join("mine");
    std::fs::create_dir(&mine).unwrap();
    std::fs::write(mine.join("notes.txt"), "của tôi\n").unwrap();
    assert!(build_plugin(&mine, binary()).is_err());
    let names: Vec<_> = std::fs::read_dir(&mine)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["notes.txt"]);
    assert!(build_plugin(Path::new("relative-dir"), binary()).is_err()); // must be absolute
}

#[test]
fn a_rebuild_drops_files_the_new_build_no_longer_has() {
    let mut h = TestHub::new();
    let dest = built(&mut h);
    std::fs::write(dest.join("stale.txt"), "x").unwrap();
    std::fs::create_dir_all(dest.join("core").join("old")).unwrap();
    std::fs::write(dest.join("core").join("old").join("gone.ts"), "x").unwrap();
    build_plugin(&dest, binary()).unwrap();
    assert!(!dest.join("stale.txt").exists());
    assert!(!dest.join("core").join("old").exists());
}

#[test]
fn the_command_line_build_dir_writes_the_directory_and_runs_no_agy() {
    let mut h = TestHub::new();
    let dest = h.tmp().join("agy-plugin").join("ctxhub");
    let r = run_ctxhub(
        &["install", "antigravity", "build", &s(&dest)],
        "",
        &[("PATH", "/nonexistent")],
    );
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert!(r.stdout.contains(&s(&dest)));
    assert!(dest.join("hooks.json").is_file());
    let usage = run_ctxhub(&["install", "antigravity"], "", &[]);
    assert_eq!(usage.code, 2);
}

#[test]
fn install_and_uninstall_drive_agy_plugin_through_the_runner_they_are_given_a_stand_in_here_agy_is_never_started(
) {
    let mut h = TestHub::new();
    let parent = h.tmp();
    let mut calls: Vec<Vec<String>> = vec![];
    let mut built_at: Option<PathBuf> = None;
    {
        let mut runner = |args: &[String]| -> anyhow::Result<AgyOut> {
            calls.push(args.to_vec());
            if args[1] == "install" {
                built_at = Some(PathBuf::from(&args[2]));
                assert!(Path::new(&args[2]).join("plugin.json").exists()); // the directory exists while agy reads it
            }
            Ok(AgyOut {
                code: 0,
                out: String::new(),
            })
        };
        install_with(&parent, binary(), &mut runner).unwrap();
    }
    assert_eq!(
        calls.iter().map(|c| c[..2].join(" ")).collect::<Vec<_>>(),
        ["plugin validate", "plugin install"]
    );
    assert!(calls[0].contains(&"--strict".to_string()));
    assert_eq!(calls[0][2], calls[1][2]);
    let built_at = built_at.unwrap();
    assert!(!built_at.exists()); // the temporary build is removed afterwards

    calls.clear();
    {
        let mut runner = |args: &[String]| -> anyhow::Result<AgyOut> {
            calls.push(args.to_vec());
            Ok(AgyOut {
                code: 0,
                out: String::new(),
            })
        };
        uninstall_with(&mut runner).unwrap();
    }
    assert_eq!(calls, [["plugin", "uninstall", PLUGIN_NAME]]);

    calls.clear();
    {
        let mut failing = |args: &[String]| -> anyhow::Result<AgyOut> {
            calls.push(args.to_vec());
            Ok(AgyOut {
                code: if args[1] == "validate" { 1 } else { 0 },
                out: "bad".into(),
            })
        };
        assert!(install_with(&parent, binary(), &mut failing).is_err());
    }
    assert_eq!(
        calls.iter().map(|c| c[1].clone()).collect::<Vec<_>>(),
        ["validate"]
    ); // a failed validation stops before install
}

#[test]
fn pre_tool_use_denies_heavy_run_command_and_big_data_read_file_with_hub_exec_guidance() {
    let mut h = TestHub::new();
    let repo = h.make_repo(Some(ORIGIN));
    let pre = |name: &str, args: Value| {
        with(
            common_fields(&repo, "run tests"),
            json!({"hookEventName": "PreToolUse", "stepIdx": 1, "toolCall": {"id": "t1", "name": name, "args": args}}),
        )
    };

    let deny_run = hook(&h, &pre("run_command", json!({"CommandLine": "bun test"})));
    assert_eq!(deny_run.code, 0);
    let run_out: Value = serde_json::from_str(&deny_run.stdout).unwrap();
    assert_eq!(run_out["decision"], "deny");
    assert!(run_out["reason"]
        .as_str()
        .unwrap()
        .contains("call_mcp_tool("));
    assert!(run_out["reason"]
        .as_str()
        .unwrap()
        .contains("\"ToolName\":\"hub_exec\""));

    let raw_run = hook(
        &h,
        &pre(
            "run_command",
            json!({"CommandLine": "CTXHUB_RAW=1 bun test"}),
        ),
    );
    assert_eq!(raw_run.stdout.trim(), "");

    let big_json = repo.join("big.json");
    std::fs::write(&big_json, "x".repeat(20_000)).unwrap();
    let deny_read = hook(&h, &pre("read_file", json!({"Path": s(&big_json)})));
    assert_eq!(
        serde_json::from_str::<Value>(&deny_read.stdout).unwrap()["decision"],
        "deny"
    );

    let partial_read = hook(
        &h,
        &pre(
            "read_file",
            json!({"Path": s(&big_json), "StartLine": 1, "EndLine": 50}),
        ),
    );
    assert_eq!(partial_read.stdout.trim(), "");
}
