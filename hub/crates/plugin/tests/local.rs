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
