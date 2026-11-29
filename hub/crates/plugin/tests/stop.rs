//! Port of tests/plugin-stop.test.ts
mod common;

use common::{budget_ms, session_start, TestHub};
use ctxhub_plugin::events::stop::SECTION_TITLES;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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

fn pending_file(h: &TestHub, session_id: &str) -> PathBuf {
    h.workdir.join("notes").join(format!("{session_id}.md"))
}

fn journal_file(h: &TestHub) -> PathBuf {
    h.workdir.join("sessions").join("sess-a.json")
}

fn journal_of(h: &TestHub) -> Value {
    serde_json::from_str(&std::fs::read_to_string(journal_file(h)).unwrap()).unwrap()
}

fn outbox_files(h: &TestHub) -> Vec<String> {
    std::fs::read_dir(h.workdir.join("outbox"))
        .map(|d| {
            d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// `stop.ts` the way hooks.json runs it: no agent, the event JSON on stdin.
fn stop(h: &TestHub, cwd: &Path, active: bool, session_id: &str) -> common::HookRun {
    h.run_stop(&json!({"session_id": session_id, "cwd": s(cwd), "hook_event_name": "Stop", "stop_hook_active": active}))
}

fn edit(h: &TestHub, cwd: &Path, file: &str, session_id: &str) {
    h.run_hook(&json!({"session_id": session_id, "cwd": s(cwd), "hook_event_name": "PostToolUse", "tool_name": "Edit", "tool_input": {"file_path": s(&cwd.join(file))}}));
}

fn session_end(h: &TestHub, cwd: &Path) -> common::HookRun {
    h.run_hook(&json!({"session_id": "sess-a", "cwd": s(cwd), "hook_event_name": "SessionEnd", "reason": "other"}))
}

/// A repo with the session started (journal exists).
fn started_repo(h: &mut TestHub, session_id: &str) -> PathBuf {
    let root = h.make_repo(Some(common::ORIGIN));
    h.run_hook(&session_start(&root, session_id, "startup"));
    root
}

fn note_text(over: &[(&str, &str)]) -> String {
    TITLES
        .iter()
        .map(|t| {
            format!(
                "## {t}\n{}\n",
                over.iter()
                    .find(|(k, _)| k == t)
                    .map(|(_, v)| *v)
                    .unwrap_or("")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn write_pending(h: &TestHub, text: &str, session_id: &str) {
    std::fs::create_dir_all(h.workdir.join("notes")).unwrap();
    std::fs::write(pending_file(h, session_id), text).unwrap();
}

fn notes(h: &TestHub) -> Vec<Value> {
    h.state()["notes"].as_array().cloned().unwrap_or_default()
}

/// Automatic notes (no prose) are listed apart from the written ones.
fn unwritten(h: &TestHub) -> Vec<Value> {
    h.state()["unwritten"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn wait_for(read: impl Fn() -> Vec<Value>) -> Vec<Value> {
    let end = Instant::now() + Duration::from_millis(4000);
    while Instant::now() < end {
        let n = read();
        if !n.is_empty() {
            return n;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    read()
}

#[test]
fn section_titles_match_the_server() {
    assert_eq!(SECTION_TITLES, ctxhub_store::notes::SECTION_TITLES);
}

#[test]
fn no_work_no_block() {
    let mut h = TestHub::new();
    let root = started_repo(&mut h, "sess-a");
    let run = stop(&h, &root, false, "sess-a");
    assert_eq!(run.code, 0, "{}", run.stderr);
    assert_eq!(run.stdout, "");
}

#[test]
fn edited_file_without_a_commit_asks_for_a_work_note_once() {
    let mut h = TestHub::new();
    let root = started_repo(&mut h, "sess-a");
    edit(&h, &root, "a.cs", "sess-a");
    let first = stop(&h, &root, false, "sess-a");
    let out: Value = serde_json::from_str(&first.stdout).unwrap();
    assert_eq!(out["decision"], "block");
    assert!(out["reason"]
        .as_str()
        .unwrap()
        .contains(&s(&pending_file(&h, "sess-a"))));

    edit(&h, &root, "b.cs", "sess-a");
    let second = stop(&h, &root, false, "sess-a");
    assert_eq!(second.code, 0);
    assert_eq!(second.stdout, "");
}

#[test]
fn asks_again_after_30_minutes_of_new_work() {
    let mut h = TestHub::new();
    let root = started_repo(&mut h, "sess-a");
    edit(&h, &root, "a.cs", "sess-a");
    stop(&h, &root, false, "sess-a");
    let mut j = journal_of(&h);
    j["last_note_at"] = json!((chrono::Utc::now() - chrono::Duration::minutes(31))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    std::fs::write(journal_file(&h), j.to_string()).unwrap();
    edit(&h, &root, "b.cs", "sess-a");
    let run = stop(&h, &root, false, "sess-a");
    assert_eq!(
        serde_json::from_str::<Value>(&run.stdout).unwrap()["decision"],
        "block"
    );
}

#[test]
fn pending_note_file_is_submitted_with_mechanical_refs() {
    let mut h = TestHub::new();
    let root = started_repo(&mut h, "sess-a");
    edit(&h, &root, "a.cs", "sess-a");
    edit(&h, &root, "src/b.cs", "sess-a");
    write_pending(
        &h,
        &note_text(&[
            ("Đang làm dở", "Viết xong phần đọc"),
            ("Bước tiếp theo", "Nối với API"),
        ]),
        "sess-a",
    );
    let run = stop(&h, &root, true, "sess-a");
    assert_eq!(run.code, 0);
    assert_eq!(run.stdout, "");

    let all = notes(&h);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0]["auto"], false);
    assert_eq!(all[0]["refs"]["files"], json!(["a.cs", "src/b.cs"]));
    assert_eq!(all[0]["sections"]["doing"], "Viết xong phần đọc");
    assert_eq!(all[0]["sections"]["next"], "Nối với API");
    assert!(!pending_file(&h, "sess-a").exists());
    assert_eq!(journal_of(&h)["noted_files"], json!(["a.cs", "src/b.cs"]));
}

#[test]
fn work_note_and_ba_note_due_together_give_one_block() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(common::ORIGIN));
    std::fs::write(
        root.join("ctxhub.json"),
        json!({"project": "medviet", "repo": "his"}).to_string(),
    )
    .unwrap();
    common::git(&root, &["add", "ctxhub.json"]);
    common::git(&root, &["commit", "-q", "-m", "config"]);
    h.run_hook(&session_start(&root, "sess-a", "startup"));
    assert_eq!(stop(&h, &root, false, "sess-a").stdout, ""); // first run only records HEAD for the BA note
    h.commit(&root, "src/new.cs", "feature code");
    let run = stop(&h, &root, false, "sess-a");
    let lines: Vec<&str> = run.stdout.trim().split('\n').collect();
    assert_eq!(lines.len(), 1);
    let out: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(out["decision"], "block");
    assert!(out["reason"]
        .as_str()
        .unwrap()
        .contains(&s(&pending_file(&h, "sess-a"))));
    assert!(out["reason"].as_str().unwrap().contains("session-note"));
}

#[test]
fn redacts_before_the_outbox() {
    let mut h = TestHub::new();
    let root = started_repo(&mut h, "sess-a");
    edit(&h, &root, "a.cs", "sess-a");
    h.write_config("http://localhost:1", true); // hub down
    write_pending(
        &h,
        &note_text(&[("Chỗ cần biết", "Chuỗi kết nối\nPassword=Abc12345;\nhết")]),
        "sess-a",
    );
    stop(&h, &root, true, "sess-a");
    let files = outbox_files(&h);
    assert_eq!(files.len(), 1);
    let raw = std::fs::read_to_string(h.workdir.join("outbox").join(&files[0])).unwrap();
    assert!(!raw.contains("Abc12345"));
    assert!(raw.contains("redacted"));
    assert!(!pending_file(&h, "sess-a").exists());
}

#[test]
fn note_over_2000_characters_is_cut_at_a_section_boundary_before_sending_never_rejected() {
    let mut h = TestHub::new();
    let root = started_repo(&mut h, "sess-a");
    edit(&h, &root, "a.cs", "sess-a");
    write_pending(
        &h,
        &note_text(&[
            ("Đang làm dở", &"a".repeat(1500)),
            ("Đã xong", &"b".repeat(600)),
            ("Bước tiếp theo", "c"),
        ]),
        "sess-a",
    );
    stop(&h, &root, true, "sess-a");
    let mut all = notes(&h);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0]["sections"]["doing"], "a".repeat(1500));
    assert_eq!(all[0]["sections"]["done"], "");
    assert_eq!(all[0]["sections"]["next"], "");

    write_pending(
        &h,
        &note_text(&[("Đang làm dở", &"d".repeat(2500))]),
        "sess-b",
    );
    h.run_hook(&session_start(&root, "sess-b", "startup"));
    edit(&h, &root, "b.cs", "sess-b");
    stop(&h, &root, true, "sess-b");
    all = notes(&h);
    assert_eq!(all.len(), 2);
    assert!(all
        .iter()
        .any(|n| n["sections"]["doing"] == "d".repeat(2000)));
}

#[test]
fn note_written_without_a_prior_ask_goes_to_the_path_from_the_session_start_block() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(common::ORIGIN));
    let start = h.run_hook(&session_start(&root, "sess-a", "startup"));
    let context = common::context_of(&start.stdout).unwrap();
    let path = regex::Regex::new(r"(\S+/notes/sess-a\.md)")
        .unwrap()
        .captures(&context)
        .map(|c| c[1].to_string());
    assert_eq!(
        path.as_deref(),
        Some(s(&pending_file(&h, "sess-a")).as_str())
    );
    edit(&h, &root, "a.cs", "sess-a");
    std::fs::create_dir_all(h.workdir.join("notes")).unwrap();
    std::fs::write(
        path.unwrap(),
        note_text(&[("Đã xong", "viết ngay theo yêu cầu người dùng")]),
    )
    .unwrap();
    assert_eq!(stop(&h, &root, true, "sess-a").stdout, "");
    let all = notes(&h);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0]["auto"], false);
    assert_eq!(
        all[0]["sections"]["done"],
        "viết ngay theo yêu cầu người dùng"
    );
}

#[test]
fn pending_file_with_missing_or_reordered_sections_is_read_by_title() {
    let mut h = TestHub::new();
    let root = started_repo(&mut h, "sess-a");
    edit(&h, &root, "a.cs", "sess-a");
    write_pending(&h, "lời mở đầu bị bỏ\n\n## Bước tiếp theo\nlàm B\n\n## Đã xong\nxong A\n<!-- ghi chú mẫu -->\n", "sess-a");
    stop(&h, &root, true, "sess-a");
    let n = &notes(&h)[0];
    assert_eq!(n["sections"]["next"], "làm B");
    assert_eq!(n["sections"]["done"], "xong A");
    assert_eq!(n["sections"]["doing"], "");
}

#[test]
fn empty_pending_file_is_dropped_without_a_note() {
    let mut h = TestHub::new();
    let root = started_repo(&mut h, "sess-a");
    edit(&h, &root, "a.cs", "sess-a");
    write_pending(&h, "", "sess-a");
    stop(&h, &root, true, "sess-a");
    assert_eq!(notes(&h).len(), 0);
    assert!(!pending_file(&h, "sess-a").exists());
}

#[test]
fn journal_written_before_the_note_fields_existed_still_works() {
    let mut h = TestHub::new();
    let root = started_repo(&mut h, "sess-a");
    edit(&h, &root, "a.cs", "sess-a");
    let mut j = journal_of(&h);
    j.as_object_mut().unwrap().remove("noted_files");
    j.as_object_mut().unwrap().remove("last_note_at");
    std::fs::write(journal_file(&h), j.to_string()).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&stop(&h, &root, false, "sess-a").stdout).unwrap()
            ["decision"],
        "block"
    );
}

// ---- session end ----

#[test]
fn session_end_submits_an_auto_note_for_un_noted_work() {
    let mut h = TestHub::new();
    let root = started_repo(&mut h, "sess-a");
    edit(&h, &root, "a.cs", "sess-a");
    let run = session_end(&h, &root);
    assert_eq!(run.code, 0);
    assert_eq!(run.stdout, "");
    let auto = wait_for(|| unwritten(&h));
    assert_eq!(auto.len(), 1);
    assert_eq!(auto[0]["session_id"], "sess-a");
    assert_eq!(auto[0]["files"], json!(["a.cs"]));
    assert_eq!(notes(&h).len(), 0);
}

#[test]
fn session_end_submits_a_pending_note_file_first_then_nothing_more() {
    let mut h = TestHub::new();
    let root = started_repo(&mut h, "sess-a");
    edit(&h, &root, "a.cs", "sess-a");
    write_pending(&h, &note_text(&[("Đã xong", "xong a")]), "sess-a");
    session_end(&h, &root);
    let all = wait_for(|| notes(&h));
    assert_eq!(all[0]["auto"], false);
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(notes(&h).len(), 1);
    assert_eq!(unwritten(&h).len(), 0);
}

#[test]
fn session_end_with_nothing_un_noted_submits_nothing() {
    let mut h = TestHub::new();
    let root = started_repo(&mut h, "sess-a");
    let run = session_end(&h, &root);
    assert_eq!(run.code, 0);
    std::thread::sleep(Duration::from_millis(1000));
    assert_eq!(notes(&h).len(), 0);
    assert_eq!(unwritten(&h).len(), 0);
    assert_eq!(outbox_files(&h).len(), 0);
}

#[test]
fn session_end_with_the_hub_down_queues_the_auto_note() {
    let mut h = TestHub::new();
    let root = started_repo(&mut h, "sess-a");
    edit(&h, &root, "a.cs", "sess-a");
    h.write_config("http://localhost:1", true);
    let run = session_end(&h, &root);
    assert!(run.ms < u128::from(budget_ms(1500)), "{}", run.ms);
    let end = Instant::now() + Duration::from_millis(6000);
    while outbox_files(&h).is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(outbox_files(&h).len(), 1);
}
