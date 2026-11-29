//! Port of tests/plugin-session-log.test.ts
mod common;

use common::{budget_ms, prompt, session_start, Fake, TestHub};
use ctxhub_plugin::journal::{update_journal, Journal};
use ctxhub_plugin::repo::RepoContext;
use ctxhub_plugin::session_log::{
    append_records, flush_records, push_records, to_record, RawRecord, RecordKind, BATCH_RECORDS,
    CUT_MARKER, MAX_PENDING_FILES, MAX_QUEUE_BYTES, MAX_RECORDS_PER_JOURNAL, MAX_RECORD_BYTES,
    MAX_RECORD_CHARS,
};
use ctxhub_plugin::types::RepoConfig;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn user(text: &str) -> RawRecord {
    RawRecord::text(text)
}

/// `{ workdir } as any` of the TS tests: only the workdir matters to the journal and the record files.
fn wd(h: &TestHub) -> RepoContext {
    RepoContext {
        root: h.workdir.clone(),
        workdir: h.workdir.clone(),
        git: false,
        branch: String::new(),
        head: String::new(),
        cfg: RepoConfig::default(),
    }
}

fn sending_ctx(h: &TestHub) -> RepoContext {
    RepoContext {
        branch: "main".into(),
        head: "h".into(),
        cfg: RepoConfig {
            project: "example".into(),
            repo: "his".into(),
            ..Default::default()
        },
        ..wd(h)
    }
}

fn journal_path(h: &TestHub, id: &str) -> PathBuf {
    h.workdir.join("sessions").join(format!("{id}.json"))
}

fn journal_json(h: &TestHub, id: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(journal_path(h, id)).unwrap()).unwrap()
}

/// The journal's records after the appended ones are merged in, as the next locked update (or a flush) would; each has a string `at`, removed here.
fn records_of_id(h: &TestHub, id: &str) -> Vec<Value> {
    update_journal(&wd(h), id, |_| {});
    let mut recs = journal_json(h, id)["records"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    for r in &mut recs {
        assert!(r["at"].is_string(), "{r}");
    }
    for r in &mut recs {
        r.as_object_mut().unwrap().remove("at");
    }
    recs
}

fn records_of(h: &TestHub) -> Vec<Value> {
    records_of_id(h, "sess-a")
}

fn texts(recs: &[Value]) -> Vec<String> {
    recs.iter()
        .map(|r| r["text"].as_str().unwrap().to_string())
        .collect()
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

// Claude Code shapes (docs/hook-contract.md)
fn tool(
    cwd: &Path,
    tool_name: &str,
    tool_input: Value,
    tool_response: Option<Value>,
    hook_event_name: &str,
    extra: Value,
) -> Value {
    let mut v = json!({"session_id": "sess-a", "cwd": s(cwd), "hook_event_name": hook_event_name, "tool_name": tool_name, "tool_input": tool_input});
    if let Some(r) = tool_response {
        v["tool_response"] = r;
    }
    for (k, x) in extra.as_object().into_iter().flatten() {
        v[k] = x.clone();
    }
    v
}

fn post(cwd: &Path, name: &str, input: Value) -> Value {
    tool(cwd, name, input, Some(json!({})), "PostToolUse", json!({}))
}

fn patch_of(new_start: i64, lines: &[&str]) -> Value {
    json!([{"oldStart": new_start, "oldLines": 3, "newStart": new_start, "newLines": lines.len(), "lines": lines}])
}

fn started(h: &mut TestHub) -> PathBuf {
    let root = h.make_repo(Some(common::ORIGIN));
    h.run_hook(&session_start(&root, "sess-a", "startup"));
    root
}

#[test]
fn a_user_prompt_becomes_a_human_record() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    h.run_hook(&prompt(&root, "Sửa lỗi in đơn thuốc", "sess-a"));
    assert_eq!(
        records_of(&h),
        vec![json!({"kind": "user", "label": "human", "text": "Sửa lỗi in đơn thuốc"})]
    );
}

#[test]
fn a_bash_call_becomes_a_command_record_with_its_exit_code() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    h.run_hook(&tool(
        &root,
        "Bash",
        json!({"command": "bun test"}),
        Some(json!({"stdout": "ok", "stderr": "", "interrupted": false})),
        "PostToolUse",
        json!({}),
    ));
    h.run_hook(&tool(
        &root,
        "Bash",
        json!({"command": "bun run build"}),
        None,
        "PostToolUseFailure",
        json!({"error": "Exit code 2\nboom"}),
    ));
    assert_eq!(
        records_of(&h),
        vec![
            json!({"kind": "command", "label": "tool", "text": "bun test", "exit_code": 0}),
            json!({"kind": "command", "label": "tool", "text": "bun run build\nboom", "exit_code": 2}),
        ]
    );
}

#[test]
fn an_edit_becomes_an_edit_record_with_file_and_line_range_and_no_content() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    let file = s(&root.join("src").join("b.cs"));
    let response = json!({"filePath": file, "structuredPatch": patch_of(10, &[" keep", "+SECRET-NEW-1", "+SECRET-NEW-2", " keep"])});
    h.run_hook(&tool(
        &root,
        "Edit",
        json!({"file_path": file, "old_string": "SECRET-OLD", "new_string": "SECRET-NEW-1"}),
        Some(response),
        "PostToolUse",
        json!({}),
    ));
    assert_eq!(
        records_of(&h),
        vec![
            json!({"kind": "edit", "label": "tool", "file": "src/b.cs", "line": 11, "end_line": 12})
        ]
    );
    let raw = std::fs::read_to_string(journal_path(&h, "sess-a")).unwrap();
    assert!(!raw.contains("SECRET-NEW"));
    assert!(!raw.contains("SECRET-OLD"));
}

#[test]
fn the_last_paragraph_of_the_final_answer_becomes_a_conclusion_record_at_stop() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    let transcript = h.tmp().join("t.jsonl");
    let line = |o: Value| o.to_string();
    std::fs::write(
        &transcript,
        [
            line(json!({"type": "user", "message": {"role": "user", "content": "làm đi"}})),
            line(json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "text", "text": "Đoạn đầu.\n\nĐã sửa xong, test xanh."}]}})),
        ]
        .join("\n")
            + "\n",
    )
    .unwrap();
    let r = h.run_stop(&json!({"session_id": "sess-a", "cwd": s(&root), "hook_event_name": "Stop", "stop_hook_active": true, "transcript_path": s(&transcript)}));
    assert_eq!(r.code, 0);
    assert_eq!(
        records_of(&h),
        vec![json!({"kind": "conclusion", "label": "agent", "text": "Đã sửa xong, test xanh."})]
    );
}

#[test]
fn a_compaction_summary_becomes_a_compaction_record() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    h.run_hook(&json!({"session_id": "sess-a", "cwd": s(&root), "hook_event_name": "PreCompact", "trigger": "auto", "compact_summary": "Đang sửa in đơn thuốc, còn test"}));
    assert_eq!(
        records_of(&h),
        vec![
            json!({"kind": "compaction", "label": "agent", "text": "Đang sửa in đơn thuốc, còn test"})
        ]
    );
}

#[test]
fn text_over_2000_characters_is_cut_and_marked() {
    let rec = to_record(RecordKind::User, user(&"x".repeat(MAX_RECORD_CHARS + 500))).unwrap();
    assert_eq!(
        rec.text.as_deref(),
        Some(format!("{}{CUT_MARKER}", "x".repeat(MAX_RECORD_CHARS)).as_str())
    );
    assert_eq!(CUT_MARKER, "…[cắt]");
    assert_eq!(
        to_record(RecordKind::User, user(&"x".repeat(MAX_RECORD_CHARS)))
            .unwrap()
            .text
            .unwrap(),
        "x".repeat(MAX_RECORD_CHARS)
    );
    let mut h = TestHub::new();
    let root = started(&mut h);
    h.run_hook(&prompt(&root, &"y".repeat(5000), "sess-a"));
    assert_eq!(
        records_of(&h)[0]["text"],
        format!("{}{CUT_MARKER}", "y".repeat(MAX_RECORD_CHARS))
    );
}

#[test]
fn reading_env_or_a_key_file_records_nothing() {
    for file in [
        ".env",
        ".env.local",
        "tls/server.pem",
        "k/app.key",
        "c.pfx",
        "~/.ssh/id_rsa",
        "id_rsa.pub",
    ] {
        assert!(
            to_record(
                RecordKind::Edit,
                RawRecord {
                    file: Some(file.into()),
                    ..Default::default()
                }
            )
            .is_none(),
            "{file}"
        );
        assert!(
            to_record(
                RecordKind::Command,
                RawRecord {
                    text: Some(format!("cat {file}")),
                    exit_code: Some(0),
                    ..Default::default()
                }
            )
            .is_none(),
            "{file}"
        );
    }
    for text in [
        "echo `cat key.pem`",
        "cat config/{.env,a}",
        "cat .env\\ ",
        "cat ~/.ssh/id_ed25519",
        "cat ~/.ssh/id_ecdsa.pub",
    ] {
        assert!(
            to_record(
                RecordKind::Command,
                RawRecord {
                    text: Some(text.into()),
                    exit_code: Some(0),
                    ..Default::default()
                }
            )
            .is_none(),
            "{text}"
        );
    }
    assert!(to_record(
        RecordKind::Command,
        RawRecord {
            text: Some("bun test".into()),
            exit_code: Some(0),
            ..Default::default()
        }
    )
    .is_some());
    let mut h = TestHub::new();
    let root = started(&mut h);
    h.run_hook(&post(
        &root,
        "Read",
        json!({"file_path": s(&root.join(".env"))}),
    ));
    h.run_hook(&tool(
        &root,
        "Bash",
        json!({"command": "cat .env && echo done"}),
        Some(json!({"stdout": ""})),
        "PostToolUse",
        json!({}),
    ));
    h.run_hook(&tool(
        &root,
        "Bash",
        json!({"command": "openssl x509 -in './certs/site.pem'"}),
        Some(json!({"stdout": ""})),
        "PostToolUse",
        json!({}),
    ));
    h.run_hook(&tool(
        &root,
        "Edit",
        json!({"file_path": s(&root.join("deploy.key"))}),
        Some(json!({"structuredPatch": patch_of(1, &["+a"])})),
        "PostToolUse",
        json!({}),
    ));
    assert_eq!(records_of(&h), Vec::<Value>::new());
}

#[test]
fn an_unenrolled_folder_records_nothing() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some("git@example.com:org/not-enrolled.git"));
    h.run_hook(&session_start(&root, "sess-a", "startup"));
    h.run_hook(&prompt(&root, "xin chào", "sess-a"));
    h.run_hook(&tool(
        &root,
        "Bash",
        json!({"command": "ls"}),
        Some(json!({"stdout": ""})),
        "PostToolUse",
        json!({}),
    ));
    h.run_hook(&tool(
        &root,
        "Edit",
        json!({"file_path": s(&root.join("a.txt"))}),
        Some(json!({"structuredPatch": patch_of(1, &["+a"])})),
        "PostToolUse",
        json!({}),
    ));
    h.run_hook(&json!({"session_id": "sess-a", "cwd": s(&root), "hook_event_name": "PreCompact", "trigger": "auto", "compact_summary": "tóm tắt"}));
    h.run_stop(&json!({"session_id": "sess-a", "cwd": s(&root), "hook_event_name": "Stop", "stop_hook_active": true, "last_assistant_message": "xong"}));
    assert!(!h.workdir.join("sessions").exists());
}

#[test]
fn codex_and_antigravity_payloads_produce_the_same_records_where_they_carry_the_fields() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(common::ORIGIN));
    let file = s(&root.join("src").join("b.cs"));
    let prompt_text = "Sửa lỗi in đơn thuốc";
    let claude_base = |o: Value| {
        let mut b = json!({"session_id": "s-claude", "cwd": s(&root)});
        for (k, v) in o.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    let codex_base = |o: Value| {
        let mut b = json!({"session_id": "s-codex", "transcript_path": null, "cwd": s(&root), "model": "gpt-6.1-sol", "permission_mode": "bypassPermissions", "turn_id": "t1"});
        for (k, v) in o.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    let agy_base = |o: Value| {
        let mut b = json!({"conversationId": "s-agy", "cwd": s(&root), "workspacePaths": [s(&root)], "lastUserInput": prompt_text, "transcriptPath": "/nonexistent/t.jsonl", "modelName": "m"});
        for (k, v) in o.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    let agy_tool = |name: &str, args: Value| {
        agy_base(
            json!({"hookEventName": "PostToolUse", "stepIdx": 1, "toolCall": {"id": "t", "name": name, "args": args}, "error": ""}),
        )
    };
    let patch = format!("*** Begin Patch\n*** Update File: {file}\n@@\n-a\n+b\n*** End Patch\n");

    h.run_hook_as(
        &claude_base(json!({"hook_event_name": "SessionStart", "source": "startup"})),
        "claude-code",
    );
    h.run_hook_as(
        &claude_base(json!({"hook_event_name": "UserPromptSubmit", "prompt": prompt_text})),
        "claude-code",
    );
    h.run_hook_as(&claude_base(json!({"hook_event_name": "PostToolUse", "tool_name": "Edit", "tool_input": {"file_path": file}, "tool_response": {}})), "claude-code");
    h.run_hook_as(&claude_base(json!({"hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_input": {"command": "bun test"}, "tool_response": {"stdout": ""}})), "claude-code");
    h.run_stop_agent(&claude_base(json!({"hook_event_name": "Stop", "stop_hook_active": true, "last_assistant_message": "Một.\n\nXong rồi."})), Some("claude-code"));

    h.run_hook_as(
        &codex_base(json!({"hook_event_name": "SessionStart", "source": "startup"})),
        "codex",
    );
    h.run_hook_as(
        &codex_base(json!({"hook_event_name": "UserPromptSubmit", "prompt": prompt_text})),
        "codex",
    );
    h.run_hook_as(&codex_base(json!({"hook_event_name": "PostToolUse", "tool_name": "apply_patch", "tool_input": {"command": patch}, "tool_use_id": "c", "tool_response": "Exit code: 0"})), "codex");
    h.run_hook_as(&codex_base(json!({"hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_input": {"command": "bun test"}, "tool_use_id": "c", "tool_response": "Exit code: 0\nWall time: 1s\nOutput:\nok"})), "codex");
    h.run_stop_agent(&codex_base(json!({"hook_event_name": "Stop", "stop_hook_active": true, "last_assistant_message": "Một.\n\nXong rồi."})), Some("codex"));

    h.run_hook_as(
        &agy_base(json!({"hookEventName": "SessionStart"})),
        "antigravity",
    );
    h.run_hook_as(
        &agy_base(
            json!({"hookEventName": "PreInvocation", "invocationNum": 0, "initialNumSteps": 1}),
        ),
        "antigravity",
    );
    h.run_hook_as(
        &agy_tool(
            "edit_file",
            json!({"Path": file, "Target": "a", "Replacement": "b"}),
        ),
        "antigravity",
    );
    h.run_hook_as(
        &agy_tool("run_command", json!({"CommandLine": "bun test"})),
        "antigravity",
    );
    h.run_stop_agent(&agy_base(json!({"hookEventName": "Stop", "executionNum": 0, "continuationActive": false, "terminationReason": "NO_TOOL_CALL", "fullyIdle": true, "error": ""})), Some("antigravity"));

    let shape = |id: &str| -> Vec<Value> {
        records_of_id(&h, id)
            .into_iter()
            .map(|mut r| {
                r.as_object_mut().unwrap().remove("exit_code");
                r
            })
            .collect()
    };
    let claude = shape("s-claude");
    assert_eq!(
        claude,
        vec![
            json!({"kind": "user", "label": "human", "text": prompt_text}),
            json!({"kind": "edit", "label": "tool", "file": "src/b.cs"}),
            json!({"kind": "command", "label": "tool", "text": "bun test"}),
            json!({"kind": "conclusion", "label": "agent", "text": "Xong rồi."}),
        ]
    );
    assert_eq!(shape("s-codex"), claude);
    // no answer in Antigravity's Stop, so no conclusion; everything else it carries is the same
    assert_eq!(shape("s-agy"), claude[..3].to_vec());
    let exit = |id: &str| {
        records_of_id(&h, id)
            .into_iter()
            .find(|r| r["kind"] == "command")
            .unwrap()["exit_code"]
            .clone()
    };
    assert_eq!(exit("s-codex"), json!(0));
    assert_eq!(exit("s-agy"), Value::Null);
}

/// The other process of the multi-process cases: the TS tests start `bun -e` writers; here the test binary runs this function. Not a TS case.
#[test]
#[ignore = "helper process of the multi-process cases (re-run by them with --ignored), not a TS case"]
fn child_append_records() {
    let Ok(w) = std::env::var("CTXHUB_CHILD_W") else {
        return;
    };
    let (id, who, n) = (
        std::env::var("CTXHUB_CHILD_ID").unwrap(),
        std::env::var("CTXHUB_CHILD_WHO").unwrap(),
        std::env::var("CTXHUB_CHILD_N")
            .unwrap()
            .parse::<usize>()
            .unwrap(),
    );
    let ctx = RepoContext {
        root: PathBuf::from(&w),
        workdir: PathBuf::from(&w),
        git: false,
        branch: String::new(),
        head: String::new(),
        cfg: RepoConfig::default(),
    };
    for k in 0..n {
        append_records(
            &ctx,
            &id,
            vec![to_record(RecordKind::User, user(&format!("{who}-{k}"))).unwrap()],
        );
    }
}

fn spawn_child(h: &TestHub, id: &str, who: &str, n: usize) -> std::process::Child {
    std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "child_append_records",
            "--ignored",
            "--nocapture",
        ])
        .env("CTXHUB_CHILD_W", s(&h.workdir))
        .env("CTXHUB_CHILD_ID", id)
        .env("CTXHUB_CHILD_WHO", who)
        .env("CTXHUB_CHILD_N", n.to_string())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
fn concurrent_hooks_each_keep_their_record() {
    let mut h = TestHub::new();
    started(&mut h);
    let n = 12;
    let mut procs: Vec<_> = (0..n)
        .map(|i| spawn_child(&h, "sess-a", &format!("r{i}"), 3))
        .collect();
    for p in &mut procs {
        assert!(p.wait().unwrap().success());
    }
    let recs = records_of(&h);
    let set: std::collections::HashSet<String> = texts(&recs).into_iter().collect();
    assert_eq!(set.len(), n * 3);
    assert_eq!(records_of(&h).len(), n * 3); // merged once, not again
    let pending: Vec<String> = std::fs::read_dir(h.workdir.join("sessions"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.contains(".rec."))
        .collect();
    assert!(pending.is_empty(), "{pending:?}");
    assert_eq!(journal_json(&h, "sess-a")["next_seq"], json!(n * 3));
}

#[test]
fn the_record_caps_hold_newest_300_about_256_kb_of_text_oldest_dropped_first() {
    let mut j = Journal {
        records: Some(vec![]),
        ..Default::default()
    };
    push_records(
        &mut j,
        (0..MAX_RECORDS_PER_JOURNAL + 100)
            .map(|i| to_record(RecordKind::User, user(&format!("n{i}"))).unwrap())
            .collect(),
        None,
    );
    let recs = j.records.as_ref().unwrap();
    assert_eq!(recs.len(), MAX_RECORDS_PER_JOURNAL);
    assert_eq!(recs[0]["text"], "n100");
    assert_eq!(
        recs.last().unwrap()["text"],
        format!("n{}", MAX_RECORDS_PER_JOURNAL + 99)
    );

    let mut big = Journal {
        records: Some(vec![]),
        ..Default::default()
    };
    push_records(
        &mut big,
        (0..250)
            .map(|i| {
                to_record(
                    RecordKind::User,
                    user(&format!("{i:x<width$}", i = i, width = MAX_RECORD_CHARS)),
                )
                .unwrap()
            })
            .collect(),
        None,
    );
    let recs = big.records.as_ref().unwrap();
    let bytes: usize = recs.iter().map(|r| r["text"].as_str().unwrap().len()).sum();
    assert!(bytes <= MAX_RECORD_BYTES);
    assert!(recs.len() < 250);
    assert!(recs.last().unwrap()["text"]
        .as_str()
        .unwrap()
        .starts_with("249"));
}

#[test]
fn a_folder_that_cannot_be_written_returns_at_once_without_spinning() {
    use std::os::unix::fs::PermissionsExt;
    let mut h = TestHub::new();
    started(&mut h);
    let dir = h.workdir.join("sessions");
    let before = std::fs::read_to_string(journal_path(&h, "sess-a")).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let t = Instant::now();
    let out = update_journal(&wd(&h), "sess-a", |j| {
        push_records(
            j,
            vec![to_record(RecordKind::User, user("never")).unwrap()],
            None,
        )
    });
    let ms = t.elapsed().as_millis();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(ms < u128::from(budget_ms(300)), "{ms}");
    assert!(out.is_none());
    assert_eq!(
        std::fs::read_to_string(journal_path(&h, "sess-a")).unwrap(),
        before
    );
}

#[test]
fn a_stale_lock_is_taken_over_and_only_the_owners_token_releases() {
    let mut h = TestHub::new();
    started(&mut h);
    let lock = PathBuf::from(format!("{}.lock", journal_path(&h, "sess-a").display()));
    std::fs::write(&lock, "dead-owner").unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(10);
    std::fs::File::options()
        .write(true)
        .open(&lock)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let out = update_journal(&wd(&h), "sess-a", |j| {
        push_records(
            j,
            vec![to_record(RecordKind::User, user("after stale")).unwrap()],
            None,
        )
    });
    assert!(out.is_some());
    assert_eq!(texts(&records_of(&h)), vec!["after stale"]);
    assert!(!lock.exists());
    // a fresh lock of someone else makes the write give up within the wait, and is left alone
    std::fs::write(&lock, "someone-else").unwrap();
    let t = Instant::now();
    assert!(update_journal(&wd(&h), "sess-a", |_| {}).is_none());
    assert!(t.elapsed().as_millis() < u128::from(budget_ms(600)));
    assert_eq!(std::fs::read_to_string(&lock).unwrap(), "someone-else");
}

// ---- sending the session log ----

fn queue_path(h: &TestHub) -> PathBuf {
    h.workdir.join("session-outbox.jsonl")
}

fn queued(h: &TestHub) -> Vec<Value> {
    std::fs::read_to_string(queue_path(h))
        .unwrap_or_default()
        .split('\n')
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn flush(h: &TestHub) -> usize {
    flush_records(&wd(h), Instant::now() + Duration::from_millis(2000))
}

#[test]
fn the_plugin_queues_records_while_the_hub_is_down_and_sends_them_once_when_it_is_back() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    h.write_config("http://127.0.0.1:1", true); // nothing listens here
    h.run_hook(&prompt(&root, "Sửa lỗi in đơn thuốc", "sess-a"));
    h.run_hook(&prompt(&root, "Thêm cột ngày kê", "sess-a"));
    let pairs = |q: Vec<Value>| {
        q.iter()
            .map(|q| (q["seq"].clone(), q["rec"]["text"].clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        pairs(queued(&h)),
        vec![
            (json!(1), json!("Sửa lỗi in đơn thuốc")),
            (json!(2), json!("Thêm cột ngày kê"))
        ]
    );
    h.run_hook(&session_start(&root, "sess-a", "startup")); // flush attempt, hub still down
    assert_eq!(queued(&h).len(), 2);

    h.write_config(&h.url(), true); // the hub is back
    h.run_hook(&session_start(&root, "sess-a", "startup"));
    assert_eq!(queued(&h).len(), 0);
    let view = h.call_get("/api/session/1");
    assert_eq!(view["agent"], "claude-code");
    assert_eq!(view["agent_session"], "sess-a");
    let got: Vec<(Value, Value)> = view["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["seq"].clone(), r["text"].clone()))
        .collect();
    assert_eq!(
        got,
        vec![
            (json!(1), json!("Sửa lỗi in đơn thuốc")),
            (json!(2), json!("Thêm cột ngày kê"))
        ]
    );
    h.run_hook(&session_start(&root, "sess-a", "startup")); // nothing left to send, nothing stored twice
    assert_eq!(
        h.call_get("/api/session/1")["records"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn seq_keeps_increasing_across_hook_processes() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    h.write_config("http://127.0.0.1:1", true);
    for text in ["one", "two", "three"] {
        h.run_hook(&prompt(&root, text, "sess-a"));
    }
    assert_eq!(
        queued(&h)
            .iter()
            .map(|q| q["seq"].clone())
            .collect::<Vec<_>>(),
        vec![json!(1), json!(2), json!(3)]
    );
}

#[test]
fn a_hub_that_refuses_the_batch_for_good_does_not_keep_it_forever_one_that_is_only_busy_does() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    h.write_config("http://127.0.0.1:1", true);
    h.run_hook(&prompt(&root, "hello", "sess-a"));
    for (status, kept) in [(500u16, 1usize), (403, 1), (422, 0)] {
        let fake = Fake::start(move |_, _, _| (status, "{}".into(), Duration::ZERO));
        h.write_config(&fake.url(), true);
        flush(&h);
        assert_eq!(queued(&h).len(), kept, "status {status}");
    }
}

#[test]
fn a_journal_that_is_lost_and_started_again_still_gets_its_new_records_stored() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    h.run_hook(&prompt(&root, "before the reset", "sess-a"));
    h.run_hook(&session_start(&root, "sess-a", "startup")); // flush
    let texts_of = |v: &Value| {
        v["records"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["text"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        texts_of(&h.call_get("/api/session/1")),
        vec![json!("before the reset")]
    );
    std::fs::remove_file(journal_path(&h, "sess-a")).unwrap(); // the journal is gone: seq starts at 1 again
    h.run_hook(&session_start(&root, "sess-a", "startup"));
    h.run_hook(&prompt(&root, "after the reset", "sess-a"));
    assert_eq!(
        queued(&h)
            .iter()
            .map(|q| q["seq"].clone())
            .collect::<Vec<_>>(),
        vec![json!(1)]
    );
    h.run_hook(&session_start(&root, "sess-a", "startup")); // flush
    let view = h.call_get("/api/session/1");
    let got: Vec<(Value, Value)> = view["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["seq"].clone(), r["text"].clone()))
        .collect();
    assert_eq!(
        got,
        vec![
            (json!(1), json!("before the reset")),
            (json!(1), json!("after the reset"))
        ]
    );
    let epochs: std::collections::HashSet<String> = view["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["epoch"].to_string())
        .collect();
    assert_eq!(epochs.len(), 2);
    assert_eq!(queued(&h).len(), 0);
}

#[test]
fn a_batch_the_hub_cannot_accept_is_dropped_with_one_counts_only_line_in_the_log() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    h.write_config("http://127.0.0.1:1", true);
    h.run_hook(&prompt(
        &root,
        "SECRET-LOOKING words that must stay out of the log",
        "sess-a",
    ));
    let fake = Fake::start(|_, _, _| (413, "{}".into(), Duration::ZERO));
    h.write_config(&fake.url(), true);
    flush(&h);
    assert_eq!(queued(&h).len(), 0);
    let log = std::fs::read_to_string(h.workdir.join("ctxhub.log")).unwrap();
    assert!(
        regex::Regex::new(r"session log: batch of 1 records dropped, hub answered 413")
            .unwrap()
            .is_match(&log),
        "{log}"
    );
    assert!(!log.contains("SECRET-LOOKING"));
}

#[test]
fn a_flush_sends_at_most_200_records_per_request() {
    let h = TestHub::new();
    let fake = Fake::start(|_, _, body| {
        let n = serde_json::from_str::<Value>(body).unwrap()["records"]
            .as_array()
            .unwrap()
            .len();
        (
            200,
            json!({"stored": n, "duplicates": 0}).to_string(),
            Duration::ZERO,
        )
    });
    h.write_config(&fake.url(), true);
    std::fs::create_dir_all(&h.workdir).unwrap();
    let rec =
        json!({"kind": "user", "label": "human", "text": "x", "at": "2026-01-01T00:00:00.000Z"});
    let lines: Vec<String> = (0..450).map(|i| json!({"session": "s", "seq": i + 1, "agent": "claude-code", "project": "example", "repo": "his", "branch": "main", "head": "h", "rec": rec}).to_string()).collect();
    std::fs::write(queue_path(&h), lines.join("\n") + "\n").unwrap();
    assert_eq!(flush(&h), 450);
    let sizes: Vec<usize> = fake
        .seen
        .lock()
        .unwrap()
        .iter()
        .map(|(_, _, b)| {
            serde_json::from_str::<Value>(b).unwrap()["records"]
                .as_array()
                .unwrap()
                .len()
        })
        .collect();
    assert_eq!(sizes, vec![BATCH_RECORDS, BATCH_RECORDS, 50]);
    assert_eq!(queued(&h).len(), 0);
}

#[test]
fn the_queue_never_grows_past_1_mib() {
    let h = TestHub::new();
    let ctx = sending_ctx(&h);
    let mut j = Journal {
        session_id: "big".into(),
        ..Default::default()
    };
    let text = "y".repeat(1900);
    for i in 0..1500 {
        push_records(
            &mut j,
            vec![to_record(RecordKind::User, user(&format!("{i} {text}"))).unwrap()],
            Some(&ctx),
        );
    }
    assert!(std::fs::metadata(queue_path(&h)).unwrap().len() <= MAX_QUEUE_BYTES as u64);
    let rows = queued(&h);
    assert_eq!(rows.last().unwrap()["seq"], json!(1500)); // the newest is kept
    let first = rows[0]["seq"].as_u64().unwrap();
    assert!(first > 1); // the oldest went first
    assert_eq!(
        rows.iter()
            .map(|r| r["seq"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        (0..rows.len() as u64)
            .map(|i| first + i)
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_trim_of_the_queue_leaves_counts_only_lines_in_the_log() {
    let h = TestHub::new();
    let ctx = sending_ctx(&h);
    let mut j = Journal {
        session_id: "big".into(),
        ..Default::default()
    };
    let text = "TRIM-SECRET ".repeat(150);
    for i in 0..1500 {
        push_records(
            &mut j,
            vec![to_record(RecordKind::User, user(&format!("{i} {text}"))).unwrap()],
            Some(&ctx),
        );
    }
    let log = std::fs::read_to_string(h.workdir.join("ctxhub.log")).unwrap();
    assert!(
        regex::Regex::new(
            r"session log: outbox over its size limit, \d+ oldest records dropped, \d+ kept"
        )
        .unwrap()
        .is_match(&log),
        "{log}"
    );
    assert!(!log.contains("TRIM-SECRET"));
}

// ---- shell, search and compaction events ----

#[test]
fn a_posttoolusefailure_bash_payload_yields_a_command_record_with_its_non_zero_exit_code() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    h.run_hook(&tool(
        &root,
        "Bash",
        json!({"command": "bun test"}),
        None,
        "PostToolUseFailure",
        json!({"error": "Exit code 127\ncommand not found"}),
    ));
    h.run_hook(&tool(
        &root,
        "Bash",
        json!({"command": "make"}),
        None,
        "PostToolUseFailure",
        json!({"error": "Command failed", "is_interrupt": false}),
    ));
    assert_eq!(
        records_of(&h),
        vec![
            json!({"kind": "command", "label": "tool", "text": "bun test\ncommand not found", "exit_code": 127}),
            json!({"kind": "command", "label": "tool", "text": "make", "exit_code": 1}),
        ]
    );
}

#[test]
fn a_bash_posttooluse_produces_no_file_hint_no_read_touch_and_no_output() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    for (name, input) in [
        (
            "Bash",
            json!({"command": "cat a.cs", "file_path": s(&root.join("a.cs"))}),
        ),
        ("Grep", json!({"pattern": "x", "path": s(&root)})),
        ("Glob", json!({"pattern": "**/*.cs"})),
    ] {
        let run = h.run_hook(&post(&root, name, input));
        assert_eq!(run.stdout, "");
    }
    let j = journal_json(&h, "sess-a");
    assert_eq!(j["file_hinted"], json!([]));
    assert_eq!(j["edited"], json!([]));
    assert_eq!(
        records_of(&h)
            .iter()
            .map(|r| r["kind"].clone())
            .collect::<Vec<_>>(),
        vec![json!("command")]
    );
}

#[test]
fn precompact_yields_a_compaction_record() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    h.run_hook(&json!({"session_id": "sess-a", "cwd": s(&root), "hook_event_name": "PreCompact", "trigger": "manual", "custom_instructions": "giữ lại việc in đơn"}));
    h.run_hook(&json!({"session_id": "sess-a", "cwd": s(&root), "hook_event_name": "PreCompact", "trigger": "auto"}));
    assert_eq!(
        records_of(&h),
        vec![
            json!({"kind": "compaction", "label": "agent", "text": "giữ lại việc in đơn"}),
            json!({"kind": "compaction", "label": "agent", "text": "compaction: auto"})
        ]
    );
}

// ---- shell events stay cheap and truthful ----

#[test]
fn a_bash_posttooluse_with_the_hub_down_and_a_stale_cache_returns_fast_and_makes_no_network_request(
) {
    let mut h = TestHub::new();
    let root = started(&mut h);
    let fake = Fake::start(|_, _, _| (503, "{}".into(), Duration::from_millis(3000)));
    h.write_config(&fake.url(), true);
    let cache_file = h.workdir.join("repo.json");
    let mut cache: Value =
        serde_json::from_str(&std::fs::read_to_string(&cache_file).unwrap()).unwrap();
    cache["fetched_at"] = json!("2020-01-01T00:00:00.000Z"); // far past the freshness limit
    std::fs::write(&cache_file, cache.to_string()).unwrap();
    let run = h.run_hook(&post(&root, "Bash", json!({"command": "bun test"})));
    assert_eq!(run.code, 0);
    // the debug build is given a little more; the hub here holds a request for 3 s and the old path waited out a 2 s hub call
    assert!(
        run.ms < if cfg!(debug_assertions) { 1500 } else { 1000 },
        "{}",
        run.ms
    );
    assert_eq!(fake.paths(), Vec::<String>::new());
    for ev in [
        tool(
            &root,
            "Bash",
            json!({"command": "make"}),
            None,
            "PostToolUseFailure",
            json!({"error": "Exit code 2"}),
        ),
        json!({"session_id": "sess-a", "cwd": s(&root), "hook_event_name": "PreCompact", "trigger": "auto"}),
    ] {
        h.run_hook(&ev);
    }
    assert_eq!(fake.paths(), Vec::<String>::new());
    assert_eq!(
        records_of(&h)
            .iter()
            .map(|r| r["kind"].clone())
            .collect::<Vec<_>>(),
        vec![json!("command"), json!("command"), json!("compaction")]
    );
}

#[test]
fn a_session_with_no_journal_gets_no_records_file_and_no_git_work_from_a_bash_event() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(common::ORIGIN));
    h.run_hook(&post(&root, "Bash", json!({"command": "ls"})));
    assert!(!h.workdir.join("sessions").exists());
}

#[test]
fn an_interrupted_posttoolusefailure_bash_records_the_command_without_an_exit_code() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    h.run_hook(&tool(
        &root,
        "Bash",
        json!({"command": "sleep 99"}),
        None,
        "PostToolUseFailure",
        json!({"error": "Command interrupted", "is_interrupt": true}),
    ));
    assert_eq!(
        records_of(&h),
        vec![json!({"kind": "command", "label": "tool", "text": "sleep 99"})]
    );
}

#[test]
fn a_codex_bash_posttooluse_carrying_a_heredoc_patch_records_the_command_once_and_no_second_edit() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(common::ORIGIN));
    h.run_hook_as(&session_start(&root, "sess-a", "startup"), "codex");
    let command = "apply_patch <<'EOF'\n*** Begin Patch\n*** Update File: a.txt\n@@\n-init\n+x\n*** End Patch\nEOF";
    let base = |event: &str| json!({"session_id": "sess-a", "cwd": s(&root), "tool_name": "Bash", "tool_input": {"command": command}, "hook_event_name": event});
    h.run_hook_as(&base("PreToolUse"), "codex");
    let before = journal_json(&h, "sess-a");
    let edits = |h: &TestHub| records_of(h).iter().filter(|r| r["kind"] == "edit").count();
    let edits_before = edits(&h);
    let mut post = base("PostToolUse");
    post["tool_response"] = json!({"output": "Exit code: 0"});
    let run = h.run_hook_as(&post, "codex");
    assert_eq!(run.stdout, "");
    assert_eq!(edits(&h), edits_before);
    assert_eq!(journal_json(&h, "sess-a")["edited"], before["edited"]);
    let cmds: Vec<String> = records_of(&h)
        .iter()
        .filter(|r| r["kind"] == "command")
        .map(|r| r["text"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(cmds, vec![command.to_string()]);
}

// ---- merging appended records never drops one ----

fn sessions_files(h: &TestHub) -> Vec<String> {
    std::fs::read_dir(h.workdir.join("sessions"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

fn rec_line(text: &str) -> String {
    json!({"kind": "user", "label": "human", "text": text, "at": "2026-01-01T00:00:00.000Z"})
        .to_string()
        + "\n"
}

#[test]
fn a_leftover_merging_file_from_a_crashed_merge_is_merged_by_the_next_update_and_by_a_flush() {
    let mut h = TestHub::new();
    let root = started(&mut h);
    h.run_hook(&session_start(&root, "sess-b", "startup"));
    std::fs::write(
        h.workdir
            .join("sessions")
            .join("sess-a.records.jsonl.0000000000001-1-aaa.merging"),
        rec_line("left a"),
    )
    .unwrap();
    std::fs::write(
        h.workdir
            .join("sessions")
            .join("sess-b.records.jsonl.0000000000001-1-bbb.merging"),
        rec_line("left b"),
    )
    .unwrap(); // no main file at all
    assert_eq!(texts(&records_of_id(&h, "sess-a")), vec!["left a"]);
    h.run_hook(&session_start(&root, "sess-a", "startup")); // the flush finds sess-b by its leftover alone
    assert_eq!(
        texts(journal_json(&h, "sess-b")["records"].as_array().unwrap()),
        vec!["left b"]
    );
    assert_eq!(
        sessions_files(&h)
            .into_iter()
            .filter(|n| n.ends_with(".merging"))
            .collect::<Vec<_>>(),
        Vec::<String>::new()
    );
}

#[test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "needs chflags to make the journal unwritable (macOS only, as the TS case)"
)]
fn a_save_that_fails_leaves_the_files_the_next_merge_stores_the_records_once_with_no_seq_reused() {
    let mut h = TestHub::new();
    started(&mut h);
    let journal = journal_path(&h, "sess-a");
    let pending = |h: &TestHub| {
        sessions_files(h)
            .into_iter()
            .filter(|n| n.contains(".rec.") && n.ends_with(".jsonl"))
            .collect::<Vec<_>>()
    };
    let ctx = wd(&h);
    append_records(
        &ctx,
        "sess-a",
        vec![to_record(RecordKind::User, user("one")).unwrap()],
    );
    append_records(
        &ctx,
        "sess-a",
        vec![to_record(RecordKind::User, user("two")).unwrap()],
    );
    assert!(std::process::Command::new("chflags")
        .args(["uchg", &s(&journal)])
        .status()
        .unwrap()
        .success());
    update_journal(&ctx, "sess-a", |_| {});
    let kept = pending(&h).len(); // kept for the next merge
    let _ = std::process::Command::new("chflags")
        .args(["nouchg", &s(&journal)])
        .status();
    assert_eq!(kept, 2);
    assert_eq!(
        journal_json(&h, "sess-a")["records"]
            .as_array()
            .cloned()
            .unwrap_or_default(),
        Vec::<Value>::new()
    );
    append_records(
        &ctx,
        "sess-a",
        vec![to_record(RecordKind::User, user("three")).unwrap()],
    );
    assert_eq!(texts(&records_of(&h)), vec!["one", "two", "three"]);
    assert_eq!(journal_json(&h, "sess-a")["next_seq"], json!(3));
    assert_eq!(pending(&h), Vec::<String>::new());
}

#[test]
fn a_tmp_batch_still_being_written_is_left_alone_an_abandoned_one_is_deleted_files_seen_later_wait()
{
    let mut h = TestHub::new();
    started(&mut h);
    let dir = h.workdir.join("sessions");
    let fresh = dir.join("sess-a.rec.0000000000001-1-000000-aaaaa.tmp");
    let old = dir.join("sess-a.rec.0000000000002-1-000000-bbbbb.tmp");
    std::fs::write(&fresh, rec_line("half")).unwrap();
    std::fs::write(&old, rec_line("lost")).unwrap();
    let t = std::time::SystemTime::now() - Duration::from_secs(120);
    std::fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(t)
        .unwrap();
    assert_eq!(records_of(&h), Vec::<Value>::new());
    assert!(fresh.exists());
    assert!(!old.exists());
}

#[test]
fn writers_appending_while_merges_run_lose_nothing_3_runs() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(common::ORIGIN));
    for run in 0..3 {
        let id = format!("stress-{run}");
        h.run_hook(&session_start(&root, &id, "startup"));
        // exec of the big test binary is slow, so the writers are started on threads of their own and the merges run from the first millisecond
        let alive = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(4));
        let writers: Vec<_> = (0..4)
            .map(|w| {
                let (alive, workdir, id) = (alive.clone(), h.workdir.clone(), id.clone());
                std::thread::spawn(move || {
                    let status = std::process::Command::new(std::env::current_exe().unwrap())
                        .args([
                            "--exact",
                            "child_append_records",
                            "--ignored",
                            "--nocapture",
                        ])
                        .env("CTXHUB_CHILD_W", s(&workdir))
                        .env("CTXHUB_CHILD_ID", &id)
                        .env("CTXHUB_CHILD_WHO", w.to_string())
                        .env("CTXHUB_CHILD_N", "400")
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status()
                        .unwrap();
                    assert!(status.success());
                    alive.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                })
            })
            .collect();
        while alive.load(std::sync::atomic::Ordering::SeqCst) > 0 {
            update_journal(&wd(&h), &id, |_| {});
            std::thread::sleep(Duration::from_millis(1));
        }
        for w in writers {
            w.join().unwrap();
        }
        update_journal(&wd(&h), &id, |_| {});
        assert_eq!(journal_json(&h, &id)["next_seq"], json!(1600));
        let left: Vec<String> = sessions_files(&h)
            .into_iter()
            .filter(|n| n.starts_with(&id) && *n != format!("{id}.json"))
            .collect();
        assert_eq!(left, Vec::<String>::new());
    }
}

fn fill_pending(h: &TestHub, id: &str, n: usize) {
    let dir = h.workdir.join("sessions");
    for i in 0..n {
        std::fs::write(
            dir.join(format!("{id}.rec.{:013}-1-{:06}-zzzzz-s10.jsonl", i + 1, i)),
            rec_line(&format!("p{i}")),
        )
        .unwrap();
    }
}

fn pending_of(h: &TestHub, id: &str) -> Vec<String> {
    sessions_files(h)
        .into_iter()
        .filter(|n| n.starts_with(&format!("{id}.rec.")) && n.ends_with(".jsonl"))
        .collect()
}

#[test]
fn at_the_pending_file_cap_an_append_adds_no_file_and_the_next_merge_reports_records_dropped() {
    let mut h = TestHub::new();
    started(&mut h);
    assert_eq!(MAX_PENDING_FILES, 500);
    fill_pending(&h, "sess-a", 500);
    append_records(
        &wd(&h),
        "sess-a",
        vec![to_record(RecordKind::User, user("over")).unwrap()],
    );
    assert_eq!(pending_of(&h, "sess-a").len(), 500);
    let j = update_journal(&wd(&h), "sess-a", |_| {}).unwrap();
    assert!(j.records_dropped.unwrap() >= 1);
    assert!(
        journal_json(&h, "sess-a")["records_dropped"]
            .as_u64()
            .unwrap()
            >= 1
    );
    assert_eq!(pending_of(&h, "sess-a"), Vec::<String>::new());
    assert_eq!(
        sessions_files(&h)
            .into_iter()
            .filter(|n| n.contains(".dropped"))
            .collect::<Vec<_>>(),
        Vec::<String>::new()
    );
}

#[test]
fn an_append_with_499_pending_files_stays_cheap_under_50_ms() {
    let mut h = TestHub::new();
    started(&mut h);
    fill_pending(&h, "sess-a", 499);
    let t0 = Instant::now();
    append_records(
        &wd(&h),
        "sess-a",
        vec![to_record(RecordKind::User, user("last")).unwrap()],
    );
    let ms = t0.elapsed().as_millis();
    assert_eq!(pending_of(&h, "sess-a").len(), 500);
    assert!(ms < u128::from(budget_ms(50)), "{ms}");
}
