//! Port of tests/plugin-action-line.test.ts
mod common;

use common::{context_of, session_start, Fake, TestHub};
use ctxhub_core::error_line::error_line_of;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

static N: AtomicUsize = AtomicUsize::new(0);

/// One earlier session of this repo, stored on the hub as the plugin of another run would have sent it.
fn earlier(h: &TestHub, records: Vec<Value>) {
    let n = N.fetch_add(1, Ordering::SeqCst) + 1;
    let at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let records: Vec<Value> = records
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let mut rec = json!({"seq": i + 1, "label": "tool", "at": at});
            for (k, v) in r.as_object().unwrap() {
                rec[k] = v.clone();
            }
            rec
        })
        .collect();
    h.call_post("/api/session/records", &json!({"agent": "claude-code", "session": format!("old-{n}"), "project": "medviet", "repo": "his", "branch": "main", "head": "abc", "records": records}));
}

fn edit_rec(file: &str) -> Value {
    json!({"kind": "edit", "file": file})
}

fn cmd(text: &str, exit_code: i64) -> Value {
    json!({"kind": "command", "text": text, "exit_code": exit_code})
}

fn read(cwd: &Path, file: &str) -> Value {
    json!({"session_id": "sess-a", "cwd": s(cwd), "hook_event_name": "PostToolUse", "tool_name": "Read", "tool_input": {"file_path": s(&cwd.join(file))}})
}

fn failed(cwd: &Path, command: &str, error: &str, session_id: &str, extra: Value) -> Value {
    let mut v = json!({"session_id": session_id, "cwd": s(cwd), "hook_event_name": "PostToolUseFailure", "tool_name": "Bash", "tool_input": {"command": command}, "error": error});
    if let Value::Object(o) = extra {
        for (k, x) in o {
            v[k] = x;
        }
    }
    v
}

fn failed_a(cwd: &Path, command: &str, error: &str) -> Value {
    failed(cwd, command, error, "sess-a", json!({}))
}

fn has_key(v: &Value, key: &str, starts: bool) -> bool {
    v.as_array().unwrap().iter().any(|k| {
        k.as_str()
            .is_some_and(|k| if starts { k.starts_with(key) } else { k == key })
    })
}

// ---- file line ----

#[test]
fn a_decision_about_the_folder_gives_one_line_under_the_file_hints_cap_on_the_first_touch() {
    let mut h = TestHub::new();
    h.put_item(json!({"repo": "his", "kind": "decision", "title": "Không gọi thẳng DB từ controller", "body": "Đi qua handler.", "refs": {"files": ["src/Billing"]}}));
    let root = h.make_repo(Some(common::ORIGIN));
    let run = h.run_hook(&read(&root, "src/Billing/Invoice.cs"));
    let text = context_of(&run.stdout).unwrap();
    assert!(text.starts_with("<hub-data"));
    assert!(
        text.contains("quyết định: Không gọi thẳng DB từ controller"),
        "{text}"
    );
    assert!(text.len() <= 1024);
    assert_eq!(
        h.run_hook(&read(&root, "src/Billing/Invoice.cs")).stdout,
        ""
    ); // first touch only
    assert!(has_key(
        &h.merged_journal("sess-a")["injected"],
        "action:file:src/Billing/Invoice.cs",
        false
    ));
}

#[test]
fn a_rejected_item_about_the_folder_shows_as_an_avoid_line() {
    let mut h = TestHub::new();
    h.put_item(json!({"repo": "his", "kind": "fact", "status": "rejected", "title": "Thử cache theo session", "body": "Sai số liệu.", "refs": {"files": ["src/Billing"]}}));
    let root = h.make_repo(Some(common::ORIGIN));
    assert!(
        context_of(&h.run_hook(&read(&root, "src/Billing/Invoice.cs")).stdout)
            .unwrap()
            .contains("tránh: Thử cache theo session")
    );
}

#[test]
fn two_earlier_sessions_that_edited_the_file_and_ran_a_passing_test_give_that_test_command() {
    let mut h = TestHub::new();
    for _ in 0..2 {
        earlier(
            &h,
            vec![edit_rec("src/A.cs"), cmd("bun test tests/a.test.ts", 0)],
        );
    }
    let root = h.make_repo(Some(common::ORIGIN));
    let text = context_of(&h.run_hook(&read(&root, "src/A.cs")).stdout).unwrap();
    assert!(text.contains("bun test tests/a.test.ts"), "{text}");
    assert!(text.trim_end().ends_with("</hub-data>"));
}

#[test]
fn a_file_with_nothing_specific_gives_no_line() {
    let mut h = TestHub::new();
    earlier(&h, vec![edit_rec("src/A.cs"), cmd("bun test", 0)]); // one session only
    let root = h.make_repo(Some(common::ORIGIN));
    assert_eq!(h.run_hook(&read(&root, "src/A.cs")).stdout, "");
    assert_eq!(h.run_hook(&read(&root, "src/B.cs")).stdout, "");
}

#[test]
fn the_same_line_is_not_shown_twice_in_a_session() {
    let mut h = TestHub::new();
    h.put_item(json!({"repo": "his", "kind": "decision", "title": "Giữ nguyên Save", "body": "x", "refs": {"files": ["src/Billing"]}}));
    let root = h.make_repo(Some(common::ORIGIN));
    assert!(
        context_of(&h.run_hook(&read(&root, "src/Billing/Invoice.cs")).stdout)
            .unwrap()
            .contains("Giữ nguyên Save")
    );
    // the file hint is asked for again (as if its mark were lost): the injected key still holds the line back
    let path = h.workdir.join("sessions").join("sess-a.json");
    let mut j = h.merged_journal("sess-a");
    j["file_hinted"] = json!([]);
    std::fs::write(&path, j.to_string()).unwrap();
    assert_eq!(
        h.run_hook(&read(&root, "src/Billing/Invoice.cs")).stdout,
        ""
    );
}

// ---- failing command ----

fn start(h: &mut TestHub) -> PathBuf {
    let root = h.make_repo(Some(common::ORIGIN));
    h.run_hook(&session_start(&root, "sess-a", "startup"));
    root
}

#[test]
fn error_line_of_drops_the_exit_code_generic_lines_and_stack_frames() {
    assert_eq!(
        error_line_of("Exit code 2\nerror CS0246: type not found\nBuild FAILED.").as_deref(),
        Some("error CS0246: type not found")
    );
    assert_eq!(error_line_of("Exit code 1"), None);
    assert_eq!(error_line_of("Command failed"), None);
    assert_eq!(
        error_line_of("Exit code 1\nsome output\nmore output").as_deref(),
        Some("more output")
    );
    assert_eq!(error_line_of("TypeError: x is not a function\n    at Foo.Bar (/src/a.js:3:9)\n    at run (/src/b.js:1:1)").as_deref(), Some("TypeError: x is not a function"));
    assert_eq!(
        error_line_of("npm ERR! code ELIFECYCLE\nnpm ERR! errno 1"),
        None
    );
    assert_eq!(error_line_of("   at Foo.Bar() in /src/a.cs:line 12"), None);
}

/// Task 20 review item (c): the plugin and the hub now call one function (ctxhub_core::error_line), so "one rule" is by construction;
/// the hub side (store handoff/hint) re-exports it privately, so only the one function is exercised; this keeps the TS case's seven inputs and, while the TS copies exist, their byte identity.
#[test]
fn the_plugin_and_the_hub_pick_the_error_line_with_one_rule() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    if let (Ok(plugin), Ok(server)) = (
        std::fs::read_to_string(root.join("plugin/core/error-line.ts")),
        std::fs::read_to_string(root.join("src/error-line.ts")),
    ) {
        assert_eq!(server, plugin); // a byte-identical copy
    }
    let long = "x".repeat(900);
    let cases: [(&str, Option<&str>); 7] = [
        (
            "Exit code 2\nerror CS0246: x\nBuild FAILED.",
            Some("error CS0246: x"),
        ),
        ("Exit code 1", None),
        ("a\nb", Some("b")),
        ("TypeError: q\n  at f (/a.js:1:1)", Some("TypeError: q")),
        ("npm ERR! code X", None),
        (&long, Some(&long[..300])),
        (
            "lỗi: không tìm thấy\nExit code 4",
            Some("lỗi: không tìm thấy"),
        ),
    ];
    for (out, want) in cases {
        assert_eq!(error_line_of(out).as_deref(), want);
    }
}

#[test]
fn an_error_stored_from_one_session_is_offered_in_another_through_the_real_hook_path() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(common::ORIGIN));
    h.run_hook(&session_start(&root, "sess-a", "startup"));
    h.run_hook(&failed(
        &root,
        "bun run build",
        "Exit code 1\nerror TS2307: Cannot find module 'lodash' or its types\n    at x (/a.ts:1:1)",
        "sess-a",
        json!({}),
    ));
    let ok = |command: &str| json!({"session_id": "sess-a", "cwd": s(&root), "hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_input": {"command": command}, "tool_response": {"exit_code": 0}});
    h.run_hook(&ok("bun add lodash"));
    h.run_hook(&ok("bun run build"));
    h.run_hook(&session_start(&root, "sess-b", "startup")); // the first session's records reach the hub
    let other = h.run_hook(&failed(
        &root,
        "bun run build",
        "Exit code 1\nerror TS2307: Cannot find module 'react' or its types",
        "sess-b",
        json!({}),
    ));
    assert_eq!(other.stdout, ""); // another module: no match
    let same = context_of(
        &h.run_hook(&failed(
            &root,
            "bun run build",
            "Exit code 2\nerror TS2307: Cannot find module 'LODASH' or its types",
            "sess-b",
            json!({}),
        ))
        .stdout,
    )
    .unwrap();
    assert!(same.contains("bun add lodash"), "{same}");
}

#[test]
fn after_a_failing_command_the_fix_command_from_an_earlier_session_is_offered() {
    let mut h = TestHub::new();
    earlier(
        &h,
        vec![
            cmd(
                "dotnet build\nerror CS0246: The type or namespace name 'Foo' could not be found",
                1,
            ),
            cmd("dotnet restore", 0),
            cmd("dotnet build", 0),
        ],
    );
    let root = start(&mut h);
    let run = h.run_hook(&failed_a(
        &root,
        "dotnet build",
        "Exit code 1\nerror CS0999: The type or namespace name 'Foo' could not be found",
    ));
    let text = context_of(&run.stdout).unwrap();
    assert!(text.contains("dotnet restore"), "{text}");
    assert!(text.trim_end().ends_with("</hub-data>"));
    assert!(text.len() <= 1024);
    assert_eq!(
        serde_json::from_str::<Value>(&run.stdout).unwrap()["hookSpecificOutput"]["hookEventName"],
        "PostToolUseFailure"
    );
    // the failing command is still recorded
    let want = "dotnet build\nerror CS0999: The type or namespace name 'Foo' could not be found";
    assert!(h.merged_journal("sess-a")["records"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["kind"] == "command" && r["text"] == want && r["exit_code"] == 1));
    // shown once: the same signature again (a new error number and file, the same quoted name) adds nothing
    let again = h.run_hook(&failed_a(&root, "dotnet build", "Exit code 1\nerror CS0111: The type or namespace name 'Foo' could not be found in /src/Other.cs(9,2)"));
    assert_eq!(again.stdout, "");
    assert!(has_key(
        &h.merged_journal("sess-a")["injected"],
        "action:error:",
        true
    ));
}

#[test]
fn a_force_push_hard_reset_or_recursive_delete_is_never_offered() {
    let mut h = TestHub::new();
    earlier(
        &h,
        vec![
            cmd("bun run build\nerror: stale output", 1),
            cmd("git push --force-with-lease", 0),
        ],
    );
    earlier(
        &h,
        vec![
            cmd("bun run build\nerror: stale output", 1),
            cmd("rm -Rf dist", 0),
        ],
    );
    earlier(
        &h,
        vec![
            cmd("bun run build\nerror: stale output", 1),
            cmd("git reset --hard", 0),
        ],
    );
    let root = start(&mut h);
    assert_eq!(
        h.run_hook(&failed_a(&root, "bun run build", "error: stale output"))
            .stdout,
        ""
    );
}

#[test]
fn a_hub_that_does_not_know_the_error_an_interrupt_and_an_exit_code_alone_add_nothing() {
    let mut h = TestHub::new();
    let root = start(&mut h);
    assert_eq!(
        h.run_hook(&failed_a(&root, "make", "error: never seen before"))
            .stdout,
        ""
    );
    assert_eq!(
        h.run_hook(&failed(
            &root,
            "sleep 99",
            "Command interrupted",
            "sess-a",
            json!({"is_interrupt": true})
        ))
        .stdout,
        ""
    );
    assert_eq!(
        h.run_hook(&failed_a(&root, "make", "Exit code 2")).stdout,
        ""
    );
    assert_eq!(
        h.merged_journal("sess-a")["records"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["kind"] == "command")
            .count(),
        3
    );
}

#[test]
fn a_hub_slower_than_150_ms_adds_nothing_and_the_hook_still_returns_in_time() {
    let mut h = TestHub::new();
    earlier(
        &h,
        vec![cmd("make\nerror: tool missing", 1), cmd("make setup", 0)],
    );
    let root = start(&mut h);
    let slow = Fake::start(|_, _, _| {
        (
            200,
            json!({"lines": ["make setup"], "signature": "error tool missing"}).to_string(),
            Duration::from_millis(1500),
        )
    });
    h.write_config(&slow.url(), true);
    let run = h.run_hook(&failed_a(&root, "make", "error: tool missing"));
    assert_eq!(run.stdout, "");
    assert!(run.ms < 1200, "{}", run.ms);
}
