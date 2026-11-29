//! Port of tests/plugin-tool.test.ts
mod common;

use common::{context_of, note_input, session_start, tool, Fake, TestHub};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn journal_file(h: &TestHub, session_id: &str) -> std::path::PathBuf {
    h.workdir
        .join("sessions")
        .join(format!("{session_id}.json"))
}

fn journal_of(h: &TestHub) -> Value {
    serde_json::from_str(&std::fs::read_to_string(journal_file(h, "sess-a")).unwrap()).unwrap()
}

fn noted_file(file: &str, decisions: &str) -> Value {
    note_input(
        1,
        json!({"refs": {"files": [file], "symbols": [], "features": [], "tickets": []}, "sections": {"doing": "đang làm", "done": "", "decisions": decisions, "abandoned": "", "pointers": "", "next": ""}}),
    )
}

const DECISION: &str = "Giữ nguyên chữ ký hàm vì client cũ còn gọi";

fn t(root: &Path, name: &str, file_path: &str) -> Value {
    tool(root, name, file_path, "sess-a")
}

#[test]
fn first_read_of_a_noted_file_injects_the_hint_once() {
    let mut h = TestHub::new();
    h.post_note(&noted_file("a.cs", DECISION));
    let root = h.make_repo(Some(common::ORIGIN));
    let first = h.run_hook(&t(&root, "Read", &s(&root.join("a.cs"))));
    assert_eq!(first.code, 0);
    let v: Value = serde_json::from_str(&first.stdout).unwrap();
    assert_eq!(v["hookSpecificOutput"]["hookEventName"], "PostToolUse");
    let text = context_of(&first.stdout).unwrap();
    assert!(text.contains("Quyết định và lý do"), "{text}");
    assert!(text.contains("source:"), "{text}");
    assert_eq!(
        h.run_hook(&t(&root, "Read", &s(&root.join("a.cs")))).stdout,
        ""
    );
    assert_eq!(journal_of(&h)["file_hinted"], json!(["a.cs"]));
}

#[test]
fn edit_records_the_path_in_the_journal() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(common::ORIGIN));
    let run = h.run_hook(&t(&root, "Edit", &s(&root.join("src").join("b.cs"))));
    assert_eq!(run.code, 0);
    assert_eq!(run.stdout, "");
    h.run_hook(&t(&root, "Write", &s(&root.join("src").join("b.cs"))));
    h.run_hook(&t(&root, "Read", &s(&root.join("c.cs"))));
    assert_eq!(journal_of(&h)["edited"], json!(["src/b.cs"]));
}

#[test]
fn file_with_no_notes_prints_nothing() {
    let mut h = TestHub::new();
    h.post_note(&noted_file("a.cs", DECISION));
    let root = h.make_repo(Some(common::ORIGIN));
    let run = h.run_hook(&t(&root, "Read", &s(&root.join("other.cs"))));
    assert_eq!(run.code, 0);
    assert_eq!(run.stdout, "");
}

#[test]
fn an_indexed_committed_file_with_no_work_note_prints_nothing() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(common::ORIGIN));
    // the TS test builds the index and posts it; here the real indexer builds and submits it (ctxhub.json names the repo, left untracked)
    std::fs::write(
        root.join("ctxhub.json"),
        json!({"project": "medviet", "repo": "his"}).to_string(),
    )
    .unwrap();
    let work = h.tmp();
    let (repo, cfg, work) = (s(&root), s(&h.config_dir), s(&work));
    let sub = common::run_ctxhub(
        &["index", "submit", "--repo", &repo],
        "",
        &[
            ("CTXHUB_CONFIG_DIR", &cfg),
            ("CTXHUB_WORKDIR", &work),
            ("HOME", &work),
        ],
    );
    assert_eq!(sub.code, 0, "{} {}", sub.stdout, sub.stderr);
    let file = h.call_get("/api/file?project=medviet&repo=his&path=a.txt");
    assert!(!file["commits"].as_array().unwrap().is_empty(), "{file}"); // the hub knows the file through its commits only
    assert_eq!(file["notes"], json!([]));
    let run = h.run_hook(&t(&root, "Read", &s(&root.join("a.txt"))));
    assert_eq!(run.code, 0);
    assert_eq!(run.stdout, "");
}

#[test]
fn file_outside_the_repo_prints_nothing() {
    let mut h = TestHub::new();
    h.post_note(&noted_file("a.cs", DECISION));
    let root = h.make_repo(Some(common::ORIGIN));
    let outside = h.tmp();
    let run = h.run_hook(&t(&root, "Edit", &s(&outside.join("a.cs"))));
    assert_eq!(run.stdout, "");
    assert!(!journal_file(&h, "sess-a").exists());
}

#[test]
fn path_under_the_workdir_is_not_journaled() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(common::ORIGIN));
    h.run_hook(&t(
        &root,
        "Edit",
        &s(&h.workdir.join("sessions").join("x.json")),
    ));
    h.run_hook(&t(&root, "Edit", &s(&root.join("real.cs"))));
    assert_eq!(journal_of(&h)["edited"], json!(["real.cs"]));
}

#[test]
fn hint_is_at_most_1024_bytes() {
    let mut h = TestHub::new();
    for n in 1..=4 {
        h.post_note(&note_input(
            n,
            json!({"session_id": format!("big-{n}"), "refs": {"files": ["a.cs"], "symbols": [], "features": [], "tickets": []}, "sections": {"doing": "x", "done": "", "decisions": "ệệệệệệệệ ".repeat(80), "abandoned": "", "pointers": "", "next": ""}}),
        ));
    }
    let root = h.make_repo(Some(common::ORIGIN));
    let text = context_of(&h.run_hook(&t(&root, "Read", &s(&root.join("a.cs")))).stdout).unwrap();
    assert!(text.len() <= 1024, "{}", text.len());
}

#[test]
fn absolute_and_relative_tool_paths_map_to_the_same_repo_relative_path() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(common::ORIGIN));
    std::fs::create_dir(root.join("src")).unwrap();
    h.run_hook(&t(&root, "Edit", &s(&root.join("src").join("m.cs"))));
    h.run_hook(&t(&root, "Edit", "src/m.cs"));
    h.run_hook(&t(&root.join("src"), "Edit", "m.cs"));
    h.run_hook(&t(&root.join("src"), "Edit", "../src/m.cs"));
    assert_eq!(journal_of(&h)["edited"], json!(["src/m.cs"]));
}

#[cfg(unix)]
#[test]
fn a_symlinked_repo_path_and_a_name_with_spaces_and_accents_map_to_the_real_path() {
    let mut h = TestHub::new();
    h.post_note(&noted_file("thư mục/tệp 1.cs", DECISION));
    let root = h.make_repo(Some(common::ORIGIN));
    std::fs::create_dir(root.join("thư mục")).unwrap();
    std::fs::write(root.join("thư mục").join("tệp 1.cs"), "x").unwrap();
    let link = h.tmp().join("repo-link");
    std::os::unix::fs::symlink(&root, &link).unwrap();
    let run = h.run_hook(&t(
        &root,
        "Edit",
        &s(&link.join("thư mục").join("tệp 1.cs")),
    ));
    assert!(
        context_of(&run.stdout)
            .unwrap()
            .contains("Quyết định và lý do"),
        "{}",
        run.stdout
    );
    assert_eq!(journal_of(&h)["edited"], json!(["thư mục/tệp 1.cs"]));
}

#[test]
fn hub_down_exit_0_empty_stdout_edit_still_journaled() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(common::ORIGIN));
    h.run_hook(&session_start(&root, "sess-a", "startup"));
    h.write_config("http://127.0.0.1:1", true);
    let run = h.run_hook(&t(&root, "Edit", &s(&root.join("gone.cs"))));
    assert_eq!(run.code, 0);
    assert_eq!(run.stdout, "");
    assert!(run.ms < common::budget_ms(2000) as u128, "{} ms", run.ms);
    assert_eq!(journal_of(&h)["edited"], json!(["gone.cs"]));
}

#[test]
fn a_journal_written_before_file_hinted_existed_still_works() {
    let mut h = TestHub::new();
    h.post_note(&noted_file("a.cs", DECISION));
    let root = h.make_repo(Some(common::ORIGIN));
    h.run_hook(&session_start(&root, "sess-a", "startup"));
    let mut old = journal_of(&h);
    old.as_object_mut().unwrap().remove("file_hinted");
    std::fs::write(journal_file(&h, "sess-a"), old.to_string()).unwrap();
    assert!(context_of(&h.run_hook(&t(&root, "Read", &s(&root.join("a.cs")))).stdout).is_some());
    assert_eq!(journal_of(&h)["file_hinted"], json!(["a.cs"]));
}

#[test]
fn an_edit_that_finishes_while_a_slow_read_waits_on_the_hub_is_not_lost() {
    let mut h = TestHub::new();
    h.post_note(&noted_file("a.cs", DECISION));
    let root = h.make_repo(Some(common::ORIGIN));
    h.run_hook(&session_start(&root, "sess-a", "startup"));
    // the TS proxy holds the read of a.cs until released; here a stand-in hub forwards every request to the real one and holds that one
    let gate = Arc::new((Mutex::new((false, false)), Condvar::new())); // (arrived, released)
    let (real, token, g) = (h.url(), h.token.clone(), gate.clone());
    let proxy = Fake::start(move |method, path, body| {
        if path.starts_with("/api/file") && path.contains("path=a.cs") {
            let (lock, cv) = &*g;
            let mut st = lock.lock().unwrap();
            st.0 = true;
            cv.notify_all();
            while !st.1 {
                st = cv.wait(st).unwrap();
            }
        }
        let url = format!("{real}{path}");
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let res = if method == "POST" {
            agent
                .post(&url)
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .send(body.as_bytes().to_vec())
        } else {
            agent
                .get(&url)
                .header("authorization", format!("Bearer {token}"))
                .call()
        };
        match res {
            Ok(mut r) => (
                r.status().as_u16(),
                r.body_mut().read_to_string().unwrap_or_default(),
                Duration::ZERO,
            ),
            Err(_) => (502, "{}".into(), Duration::ZERO),
        }
    });
    h.write_config(&proxy.url(), true);
    let read_input = t(&root, "Read", &s(&root.join("a.cs")));
    let read = std::thread::scope(|sc| {
        let reader = sc.spawn(|| h.run_hook(&read_input));
        {
            let (lock, cv) = &*gate;
            let mut st = lock.lock().unwrap();
            while !st.0 {
                st = cv.wait(st).unwrap();
            }
        }
        h.run_hook(&t(&root, "Edit", &s(&root.join("y.cs"))));
        {
            let (lock, cv) = &*gate;
            lock.lock().unwrap().1 = true;
            cv.notify_all();
        }
        reader.join().unwrap()
    });
    assert!(
        context_of(&read.stdout).is_some(),
        "{} {}",
        read.stdout,
        read.stderr
    );
    let journal = journal_of(&h);
    assert_eq!(journal["edited"], json!(["y.cs"]));
    assert_eq!(journal["file_hinted"], json!(["a.cs"]));
}

#[test]
fn a_tool_with_no_path_or_a_tool_the_agent_does_not_know_prints_nothing() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(common::ORIGIN));
    assert_eq!(h.run_hook(&json!({"session_id": "sess-a", "cwd": s(&root), "hook_event_name": "PostToolUse", "tool_name": "Read", "tool_input": {}})).stdout, "");
    assert_eq!(
        h.run_hook(&t(&root, "Bash", &s(&root.join("a.cs")))).stdout,
        ""
    );
}
