//! Sessions in a folder the hub does not know: a journal on this machine that hub_resume reads, and nothing for the hub.
mod common;

use common::{git, init_repo, prompt, session_start, tool, Silent, TestHub, ORIGIN};
use ctxhub_core::config::project_dir_of;
use ctxhub_plugin::local_tools::{call, LocalCtx};
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const ENV: [(&str, &str); 1] = [("CTXHUB_WORKDIR", "")];

fn dir_of(root: &Path) -> PathBuf {
    project_dir_of(&root.canonicalize().unwrap())
}

fn run(h: &TestHub, input: &Value) -> String {
    let r = h.run_hook_env(input, &ENV);
    assert_eq!(r.code, 0, "{}", r.stderr);
    r.stdout
}

fn bash(cwd: &Path, command: &str, session: &str) -> Value {
    json!({"session_id": session, "cwd": cwd, "hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_input": {"command": command}, "tool_response": {"stdout": "", "stderr": ""}})
}

fn resume(h: &TestHub, dir: &Path) -> String {
    let ctx = LocalCtx::new(dir, dir, "s").with_store_dir(h.config_dir.join("sandbox"));
    let r = call("hub_resume", &json!({}), &ctx).unwrap();
    r["content"][0]["text"].as_str().unwrap().to_string()
}

#[test]
fn a_session_in_any_folder_is_journaled_and_resumed_and_nothing_is_kept_for_the_hub() {
    let mut h = TestHub::new();
    let folder = h.tmp();
    let sub = folder.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    assert!(resume(&h, &folder).contains("chưa ghi danh với hub"));
    assert_eq!(run(&h, &session_start(&folder, "s1", "startup")), "");
    run(&h, &prompt(&folder, "đổi màu nút đăng nhập", "s1"));
    run(&h, &bash(&sub, "ls billing-dir", "s1")); // the session moved into a subfolder
    run(
        &h,
        &tool(&folder, "Edit", &sub.join("a.txt").to_string_lossy(), "s1"),
    );
    let stop = h.run_stop_env(
        &json!({"session_id": "s1", "cwd": folder, "hook_event_name": "Stop", "stop_hook_active": false}),
        &ENV,
    );
    assert_eq!((stop.code, stop.stdout.as_str()), (0, "")); // no note is asked for

    for dir in [&folder, &sub] {
        let text = resume(&h, dir);
        assert!(text.contains("đổi màu nút đăng nhập"), "{text}");
        assert!(text.contains("ls billing-dir"), "{text}");
        assert!(text.contains("sub/a.txt"), "{text}");
    }
    let work = dir_of(&folder);
    assert!(!work.join("session-outbox.jsonl").exists());
    assert!(!work.join("outbox").exists());
    assert!(!dir_of(&sub).exists());
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1); // nothing is written in the folder itself
}

#[test]
fn a_git_repo_the_hub_does_not_know_keeps_one_journal_at_its_root() {
    let mut h = TestHub::new();
    let root = h.tmp();
    init_repo(&root, Some("git@example.com:org/unknown.git"));
    let sub = root.join("src");
    std::fs::create_dir_all(&sub).unwrap();
    run(&h, &session_start(&sub, "s1", "startup"));
    run(&h, &prompt(&sub, "sửa lỗi in hóa đơn", "s1"));
    assert!(resume(&h, &root).contains("sửa lỗi in hóa đơn"));
    assert!(!dir_of(&sub).exists());
    assert!(!dir_of(&root).join("session-outbox.jsonl").exists());
}

#[test]
fn an_edit_in_an_enrolled_repo_stays_out_of_the_local_journal_of_the_parent_folder() {
    let mut h = TestHub::new();
    let parent = h.tmp();
    let repo = parent.join("his");
    std::fs::create_dir_all(&repo).unwrap();
    init_repo(&repo, Some(ORIGIN));
    run(&h, &session_start(&parent, "s1", "startup"));
    run(
        &h,
        &tool(&parent, "Edit", &repo.join("a.txt").to_string_lossy(), "s1"),
    );
    let edited = |root: &Path| -> Value {
        let file = dir_of(root).join("sessions/s1.json");
        serde_json::from_str::<Value>(&std::fs::read_to_string(file).unwrap()).unwrap()["edited"]
            .clone()
    };
    assert_eq!(edited(&repo), json!(["a.txt"]));
    assert_eq!(edited(&parent), json!([]));
}

#[test]
fn two_folders_do_not_see_each_others_sessions() {
    let mut h = TestHub::new();
    let outer = h.tmp();
    let inner = outer.join("inner");
    std::fs::create_dir_all(&inner).unwrap();
    run(&h, &session_start(&outer, "s1", "startup"));
    run(&h, &prompt(&outer, "việc của thư mục ngoài", "s1"));
    run(&h, &session_start(&inner, "s2", "startup"));
    run(&h, &prompt(&inner, "việc của thư mục trong", "s2"));
    let (o, i) = (resume(&h, &outer), resume(&h, &inner));
    assert!(
        o.contains("thư mục ngoài") && !o.contains("thư mục trong"),
        "{o}"
    );
    assert!(
        i.contains("thư mục trong") && !i.contains("thư mục ngoài"),
        "{i}"
    );
}

#[test]
fn the_switch_and_a_shared_workdir_turn_it_off() {
    let mut h = TestHub::new();
    let folder = h.tmp();
    let start = session_start(&folder, "s1", "startup");
    h.run_hook_env(
        &start,
        &[("CTXHUB_WORKDIR", ""), ("CTXHUB_SESSION_LOG", "0")],
    );
    assert!(!dir_of(&folder).exists());
    h.run_hook(&start); // CTXHUB_WORKDIR names one directory for every folder
    assert!(!dir_of(&folder).exists());
    assert!(!h.workdir.join("sessions").exists());
}

#[test]
fn a_hub_that_never_answers_does_not_cost_the_journal() {
    let mut h = TestHub::new();
    let silent = Silent::start(None);
    h.write_config(&format!("http://127.0.0.1:{}", silent.port), true);
    let root = h.tmp();
    init_repo(&root, Some("git@example.com:org/unknown.git"));
    run(&h, &session_start(&root, "s1", "startup"));
    run(&h, &prompt(&root, "việc khi hub treo", "s1"));
    assert!(resume(&h, &root).contains("việc khi hub treo"));
}

#[test]
fn a_repo_the_hub_turns_out_to_know_keeps_one_prompt_and_its_start_commit() {
    let mut h = TestHub::new();
    let root = h.tmp();
    init_repo(&root, Some(ORIGIN)); // enrolled on the hub, no cache on this machine yet
    run(&h, &prompt(&root, "việc đầu tiên", "s1"));
    let file = dir_of(&root).join("sessions/s1.json");
    let j: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(j["start_head"], json!(git(&root, &["rev-parse", "HEAD"])));
    assert_eq!(j["records"].as_array().unwrap().len(), 1, "{j}");
    assert_eq!(j["records"][0]["text"], json!("việc đầu tiên"));
    let queued = std::fs::read_to_string(dir_of(&root).join("session-outbox.jsonl")).unwrap();
    assert_eq!(queued.lines().count(), 1, "{queued}");
}

#[test]
fn the_projects_folder_is_private_whatever_writes_there_first() {
    let mut h = TestHub::new();
    let (home, root) = (h.tmp().join("home"), h.tmp());
    init_repo(&root, Some(ORIGIN));
    std::fs::write(
        root.join("ctxhub.json"),
        r#"{"project":"example","repo":"his"}"#,
    )
    .unwrap();
    let home_s = home.to_string_lossy().into_owned();
    let r = h.run_hook_env(
        &session_start(&root, "s1", "startup"),
        &[("CTXHUB_WORKDIR", ""), ("CTXHUB_HOME", &home_s)],
    );
    assert_eq!(r.code, 0);
    let mode = std::fs::metadata(home.join("projects"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[test]
fn an_enrolled_repo_seen_before_its_cache_does_not_take_the_files_of_a_nested_repo() {
    let mut h = TestHub::new();
    let root = h.tmp();
    init_repo(&root, Some(ORIGIN));
    let nested = root.join("vendor/other");
    std::fs::create_dir_all(&nested).unwrap();
    init_repo(&nested, Some("git@example.com:org/other.git"));
    run(&h, &session_start(&root, "s1", "startup")); // the journal starts before the hub says the repo is enrolled
    run(
        &h,
        &tool(&root, "Edit", &nested.join("x.cs").to_string_lossy(), "s1"),
    );
    let text = std::fs::read_to_string(dir_of(&root).join("sessions/s1.json")).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap()["edited"],
        json!([])
    );
}

fn stop_input(root: &Path, session: &str) -> Value {
    json!({"session_id": session, "cwd": root, "hook_event_name": "Stop", "stop_hook_active": false, "last_assistant_message": format!("kết luận của {session}")})
}

/// What the hub holds of the sessions: record texts, edited files, and the text and files of the notes.
fn on_the_hub(h: &TestHub) -> String {
    h.store
        .read(|c| {
            let mut out = vec![];
            for sql in [
                "SELECT coalesce(text, '') || ' ' || coalesce(file, '') FROM session_record",
                "SELECT coalesce(sections_json, '') || ' ' || refs_json FROM work_notes",
            ] {
                let mut q = c.prepare(sql)?;
                let rows = q.query_map([], |r| r.get::<_, String>(0))?;
                for r in rows {
                    out.push(r?);
                }
            }
            Ok(out.join("\n"))
        })
        .unwrap()
}

/// The hub gets to know the repo between two hooks.
fn enrol(root: &Path) {
    git(root, &["remote", "add", "origin", ORIGIN]);
}

#[test]
fn enrolling_a_folder_sends_nothing_of_what_was_recorded_before() {
    let mut h = TestHub::new();
    let root = h.tmp();
    init_repo(&root, None);
    for s in ["old", "open"] {
        run(&h, &session_start(&root, s, "startup"));
        run(&h, &prompt(&root, &format!("prompt riêng {s}"), s));
        let file = root.join(format!("rieng-{s}.txt"));
        std::fs::write(&file, "x").unwrap();
        run(&h, &tool(&root, "Edit", &file.to_string_lossy(), s));
        run(&h, &bash(&root, &format!("echo rieng-{s}"), s));
    }
    h.run_stop_env(&stop_input(&root, "old"), &ENV); // its conclusion is pending when the session ends

    enrol(&root);
    run(&h, &session_start(&root, "new", "startup")); // flushes what every session of the repo left
    run(&h, &session_start(&root, "open", "resume")); // and an open one goes on under the enrolled repo
    run(&h, &prompt(&root, "prompt chung", "open"));
    let shared = root.join("chung.txt");
    std::fs::write(&shared, "x").unwrap();
    run(&h, &tool(&root, "Edit", &shared.to_string_lossy(), "open"));
    h.run_stop_env(&stop_input(&root, "open"), &ENV);
    ctxhub_plugin::events::session_end::run_session_end_job(
        &root.to_string_lossy(),
        "open",
        Some("claude-code"),
    );
    run(&h, &session_start(&root, "last", "startup"));

    let sent = on_the_hub(&h);
    assert!(sent.contains("prompt chung"), "{sent}");
    assert!(sent.contains("chung.txt"), "{sent}");
    assert!(sent.contains("kết luận của open"), "{sent}");
    assert!(!sent.contains("rieng"), "{sent}");
    assert!(!sent.contains("riêng"), "{sent}");
    assert!(!sent.contains("kết luận của old"), "{sent}");
    let queued = std::fs::read_to_string(dir_of(&root).join("session-outbox.jsonl"));
    assert!(!queued.unwrap_or_default().contains("ri"));

    // still there on this machine
    let journal = std::fs::read_to_string(dir_of(&root).join("sessions/open.json")).unwrap();
    assert!(journal.contains("prompt riêng open") && journal.contains("rieng-open.txt"));
}

#[test]
fn files_changed_before_a_repo_was_enrolled_are_not_the_work_of_the_session() {
    let mut h = TestHub::new();
    // the first hook after the enrolment is the stop, a tool or the session end
    for first in ["stop", "tool", "end"] {
        let root = h.tmp();
        init_repo(&root, None);
        for f in ["user1.txt", "user2.txt"] {
            std::fs::write(root.join(f), "của người dùng").unwrap();
        }
        run(&h, &session_start(&root, first, "startup"));
        enrol(&root);
        if first == "tool" {
            let mine = root.join("mine.txt");
            std::fs::write(&mine, "x").unwrap();
            run(&h, &tool(&root, "Edit", &mine.to_string_lossy(), first));
        }
        if first != "end" {
            let r = h.run_stop_env(&stop_input(&root, first), &ENV);
            assert_eq!(
                r.stdout.contains("(1 file"),
                first == "tool",
                "{}",
                r.stdout
            );
            assert_eq!(r.stdout.is_empty(), first == "stop", "{}", r.stdout);
        }
        ctxhub_plugin::events::session_end::run_session_end_job(
            &root.to_string_lossy(),
            first,
            Some("claude-code"),
        );
    }
    let sent = on_the_hub(&h);
    assert!(sent.contains("mine.txt"), "{sent}");
    assert!(!sent.contains("user1.txt"), "{sent}");
}
