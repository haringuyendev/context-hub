//! Port of tests/plugin-render.test.ts (and the "state block" case of tests/server-instructions.test.ts)
mod common;

use common::git;
use ctxhub_plugin::render::{cap_items, local_stale, render_file_hint, render_state};
use ctxhub_plugin::repo::RepoContext;
use ctxhub_plugin::types::*;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn commit_file(root: &Path, rel: &str, text: &str) -> String {
    std::fs::write(root.join(rel), text).unwrap();
    git(root, &["add", "--", rel]);
    git(root, &["commit", "-q", "-m", &format!("edit {rel} {text}")]);
    git(root, &["rev-parse", "HEAD"])
}

fn cfg() -> RepoConfig {
    RepoConfig {
        project: "p".into(),
        repo: "r".into(),
        origin: String::new(),
        conventions: "his-server".into(),
        default_branch: "main".into(),
        exclude: vec![],
        feature_regex: String::new(),
        ..Default::default()
    }
}

fn make_repo() -> (RepoContext, String, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["config", "user.name", "T"]);
    let first = commit_file(&root, "a.cs", "0");
    let ctx = RepoContext {
        workdir: root.join(".ctxhub"),
        root,
        git: true,
        branch: "main".into(),
        head: first.clone(),
        cfg: cfg(),
    };
    (ctx, first, dir)
}

fn source(id: i64) -> Value {
    json!({"submission_id": id, "file": "a.cs", "kind": "note", "commit": "abc"})
}

fn sections() -> NoteSections {
    NoteSections {
        doing: "Đang sửa bộ lọc".into(),
        done: String::new(),
        decisions: String::new(),
        abandoned: String::new(),
        pointers: String::new(),
        next: "Viết test cho bộ lọc".into(),
    }
}

fn note(id: i64, commit: &str) -> NoteView {
    NoteView {
        id,
        session_id: format!("session-{id}"),
        created_at: "2026-11-16T10:00:00.000Z".into(),
        branch: "main".into(),
        commit: commit.into(),
        refs: NoteRefs {
            files: vec!["a.cs".into()],
            ..Default::default()
        },
        sections: Some(sections()),
        stale: Stale::Unknown { unknown: true },
        source: source(id),
        ..Default::default()
    }
}

fn state() -> RepoStateView {
    RepoStateView {
        project: "p".into(),
        repo: "r".into(),
        branch: "main".into(),
        index: Some(IndexInfo {
            commit: "1234567890abcdef".into(),
            submitted_at: "2026-11-16T09:00:00.000Z".into(),
        }),
        ..Default::default()
    }
}

// ---- capItems ----

#[test]
fn cap_items_never_exceeds_the_cap_and_never_cuts_an_item() {
    let unit = "Đang làm dở bộ lọc bệnh nhân. ";
    let mut item = String::new();
    while (item.clone() + unit).len() <= 1500 {
        item.push_str(unit);
    }
    let items: Vec<String> = (1..=5)
        .map(|n| format!("{n}:{item}").chars().take(1400).collect())
        .collect();
    let more = "… còn 3 mục";
    let out = cap_items("# Đầu", &items, 4096, more);
    assert!(out.len() <= 4096);
    assert!(out.contains(&items[0]));
    assert!(out.contains(&items[1]));
    assert!(!out.contains(&items[2]));
    assert!(out.ends_with(more));
}

#[test]
fn cap_items_cuts_a_multi_byte_header_instead_of_overflowing() {
    let out = cap_items(&"Đ".repeat(100), &["x".to_string()], 51, "…");
    assert!(out.len() <= 51);
}

#[test]
fn cap_items_adds_no_more_line_when_everything_fits() {
    assert_eq!(
        cap_items("h", &["a".into(), "b".into()], 100, "more"),
        "h\na\nb"
    );
}

// ---- render ----

#[test]
fn state_block_lists_three_notes_with_sources() {
    let (ctx, first, _d) = make_repo();
    let s = RepoStateView {
        notes: vec![note(1, &first), note(2, &first), note(3, &first)],
        ..state()
    };
    let out = render_state(&ctx, &s, None, None, 0);
    assert_eq!(out.matches("Đang làm dở").count(), 3);
    assert_eq!(out.matches("Bước tiếp theo").count(), 3);
    for n in &s.notes {
        assert!(out.contains(&format!(
            "source: {}",
            serde_json::to_string(&n.source).unwrap()
        )));
    }
    assert!(out.len() <= 4096);
}

#[test]
fn state_block_names_the_indexed_commit_and_the_indexing_line() {
    let (ctx, _f, _d) = make_repo();
    let out = render_state(
        &ctx,
        &state(),
        Some("đang index lại, kết quả có thể chưa đủ"),
        None,
        0,
    );
    assert!(out.contains("1234567890abcdef"));
    assert!(out.contains("đang index lại, kết quả có thể chưa đủ"));
}

#[test]
fn unwritten_session_renders_as_one_line_with_chua_co_phan_loi() {
    let (ctx, _f, _d) = make_repo();
    let unwritten = vec![Unwritten {
        session_id: "abcdef123456".into(),
        created_at: "2026-11-16T10:00:00.000Z".into(),
        files: vec!["a.cs".into(), "b.cs".into()],
        source: source(9),
    }];
    let out = render_state(
        &ctx,
        &RepoStateView {
            unwritten,
            ..state()
        },
        None,
        None,
        0,
    );
    let lines: Vec<&str> = out
        .split('\n')
        .filter(|l| l.contains("chưa có phần lời"))
        .collect();
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("source:"));
}

#[test]
fn file_hint_for_an_auto_note_says_phien_nay_da_sua_file_khong_co_phan_loi() {
    let (ctx, first, _d) = make_repo();
    let mut n = note(1, &first);
    n.auto = true;
    n.sections = None;
    let f = FileView {
        path: "a.cs".into(),
        notes: vec![n],
        ..Default::default()
    };
    let out = render_file_hint(&ctx, &f, None);
    assert!(out.contains("phiên này đã sửa file, không có phần lời"));
    assert!(out.len() <= 1024);
}

#[test]
fn file_hint_shows_date_decisions_staleness_and_source_and_drops_commits_that_do_not_fit() {
    let (ctx, first, _d) = make_repo();
    let decisions = "Chọn khoá ngoại thay vì bảng trung gian vì truy vấn đơn giản hơn";
    let commits: Vec<FileCommit> = (0..10)
        .map(|i| FileCommit {
            hash: format!("deadbeef{i}"),
            date: "2026-11-15T00:00:00Z".into(),
            author: "T".into(),
            message: "m".repeat(80),
            source: source(50 + i),
        })
        .collect();
    let mut n = note(1, &first);
    n.sections = Some(NoteSections {
        decisions: decisions.into(),
        ..sections()
    });
    let f = FileView {
        path: "a.cs".into(),
        notes: vec![n],
        commits,
        ..Default::default()
    };
    let out = render_file_hint(&ctx, &f, None);
    assert!(out.contains(&format!("Quyết định và lý do: {decisions}")));
    assert!(out.contains("2026-11-16"));
    assert!(out.contains("chưa có commit nào đổi các file này từ khi ghi chú"));
    assert!(out.contains(&format!(
        "source: {}",
        serde_json::to_string(&f.notes[0].source).unwrap()
    )));
    assert!(!out.contains("Bước tiếp theo"));
    assert!(out.len() <= 1024);
}

#[test]
fn local_stale_counts_commits_touching_the_note_files() {
    let (ctx, first, _d) = make_repo();
    assert_eq!(
        local_stale(&ctx, &note(1, &first)),
        "chưa có commit nào đổi các file này từ khi ghi chú"
    );
    commit_file(&ctx.root, "b.cs", "1"); // another file: not counted
    commit_file(&ctx.root, "a.cs", "1");
    commit_file(&ctx.root, "a.cs", "2");
    assert_eq!(
        local_stale(&ctx, &note(1, &first)),
        "2 commit đã đổi file này từ khi ghi chú"
    );
    assert_eq!(
        local_stale(&ctx, &note(2, "0123456789abcdef0123456789abcdef01234567")),
        "không kiểm được ghi chú còn đúng không"
    );
}

// ---- tests/server-instructions.test.ts, "state block": carried from the Task 17 review ----

#[test]
fn the_state_block_names_head_and_how_to_pass_it() {
    let dir = tempfile::tempdir().unwrap();
    let root: PathBuf = dir.path().to_path_buf();
    let ctx = RepoContext {
        workdir: root.join(".ctxhub"),
        root,
        git: true,
        branch: "main".into(),
        head: "abcdef0123456789".into(),
        cfg: cfg(),
    };
    let s = RepoStateView {
        project: "p".into(),
        repo: "r".into(),
        branch: "main".into(),
        index: None,
        ..Default::default()
    };
    let out = render_state(&ctx, &s, None, None, 0);
    assert!(out.contains("HEAD abcdef0; truyền head vào hub để biết độ tươi"));
    assert!(out.len() <= 4096);
}
