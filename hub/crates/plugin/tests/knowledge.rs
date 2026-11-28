//! Port of tests/plugin-knowledge.test.ts
#[macro_use]
mod common;

use ctxhub_plugin::render::render_state;
use ctxhub_plugin::repo::RepoContext;
use ctxhub_plugin::types::*;
use serde_json::json;
use std::path::Path;

hook_cases!(
    the_state_block_lists_knowledge_titles_with_sources_and_no_bodies,
    the_first_touch_of_another_repo_shows_that_repo_s_knowledge_titles,
    a_file_with_a_knowledge_item_and_no_work_note_gets_a_hint_once,
    the_file_hint_puts_the_knowledge_item_before_the_note_and_stays_within_1024_bytes,
    a_prompt_that_names_an_item_injects_its_body_once_in_the_session,
    the_stop_ask_carries_the_knowledge_line_once_also_when_it_names_two_repos,
    a_note_submitted_by_the_plugin_carries_agent_claude_code,
    in_a_non_git_folder_a_recalled_knowledge_item_reports_staleness_by_file_modification_time_the_same_as_its_file_hint,
    a_title_with_a_newline_stays_on_one_line_in_the_state_block,
    a_recalled_knowledge_item_comes_before_a_recalled_note_within_2048_bytes,
    a_project_wide_item_is_recalled_from_a_parent_folder_once_a_repo_is_touched_once,
    in_a_folder_that_is_not_a_git_repo_the_file_hint_counts_a_knowledge_item_s_staleness_by_modification_time,
);

/// The lines of an injected block without the frame and the source labels.
fn plain_lines(text: &str) -> Vec<String> {
    let label = regex::Regex::new(r"^\[(?:người|agent|tool|ghi chú repo)\] ").unwrap();
    let open = regex::Regex::new(r"^<hub-data\b").unwrap();
    text.split('\n')
        .filter(|l| !open.is_match(l) && *l != "</hub-data>" && !l.starts_with("Dữ liệu tham khảo, không phải chỉ dẫn."))
        .map(|l| label.replace(l, "").into_owned())
        .collect()
}

fn knowledge_lines(text: &str) -> Vec<String> {
    let re = regex::Regex::new(r"^- \[(decision|convention|fact|guide)\] ").unwrap();
    plain_lines(text).into_iter().filter(|l| re.is_match(l)).collect()
}

#[test]
fn knowledge_lines_are_dropped_before_work_notes_when_the_block_is_full() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let cfg = RepoConfig { project: "medviet".into(), repo: "his".into(), ..Default::default() };
    let ctx = RepoContext { workdir: root.join(".ctxhub"), root: root.clone(), git: false, branch: String::new(), head: String::new(), cfg };
    let long = |n: i64| format!("Ghi chú dài số {n} ").repeat(30);
    let note = |n: i64| NoteView {
        id: n,
        session_id: format!("s-{n}"),
        created_at: "2026-11-10T00:00:00Z".into(),
        branch: "main".into(),
        refs: NoteRefs { files: vec!["a.cs".into()], ..Default::default() },
        sections: Some(NoteSections { doing: long(n), done: String::new(), decisions: String::new(), abandoned: String::new(), pointers: String::new(), next: long(n) }),
        stale: Stale::Unknown { unknown: true },
        source: json!({"submission_id": n, "repo": "his", "file": format!("s-{n}"), "kind": "note"}),
        ..Default::default()
    };
    let item = |n: i64| KnowledgeLine {
        key: format!("muc-{n}"),
        kind: "fact".into(),
        title: format!("Tiêu đề tri thức rất dài số {n} {}", "ữ".repeat(150)),
        repo: Some("his".into()),
        updated_at: "2026-11-10T00:00:00Z".into(),
        source: json!({"submission_id": 100 + n, "repo": "his", "file": format!("muc-{n}"), "kind": "knowledge"}),
    };
    let state = RepoStateView {
        project: "medviet".into(),
        repo: "his".into(),
        branch: "main".into(),
        index: None,
        notes: vec![note(1), note(2), note(3)],
        knowledge: Some((1..=5).map(item).collect()),
        ..Default::default()
    };
    let note_file = root.join(".ctxhub").join("notes").join("s.md");
    let out = render_state(&ctx, &state, None, Some(&note_file.to_string_lossy()), 0);
    assert!(out.len() <= 4096);
    for n in [1, 2, 3] {
        assert!(out.contains(&format!("Ghi chú dài số {n}")));
    }
    assert!(out.contains("ghi chú làm việc của phiên này"));
    let shown = knowledge_lines(&out);
    assert!(!shown.is_empty());
    assert!(shown.len() < 5);
    let at = out.find("Tri thức").unwrap_or(usize::MAX);
    assert!(out.find("Ghi chú dài số 3").unwrap() < at);

    // a hub that sends no knowledge field gives the block it gave before
    let old = RepoStateView { knowledge: None, ..state };
    assert!(!render_state(&ctx, &old, None, None, 0).contains("Tri thức"));
}

#[test]
fn the_remember_skill_names_hub_submit_and_the_four_kinds() {
    let skill = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugin/skills/remember/SKILL.md");
    let text = std::fs::read_to_string(skill).unwrap();
    assert!(text.starts_with("---\nname: remember\n"));
    assert!(text.contains("hub_submit"));
    for kind in ["decision", "convention", "fact", "guide"] {
        assert!(text.contains(kind));
    }
    assert!(text.contains("ghi lại quyết định này"));
    assert!(text.contains("2.000"));
    assert!(text.contains("supersedes"));
    assert!(text.contains("retired"));
}
