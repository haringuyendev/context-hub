//! Port of tests/server-memory-queries.test.ts (repoState, fileHistory, recall, getSymbol notes, knowledge staleness).
mod common;

use common::{
    enroll, enroll_his, know_feature, merge, new_user, store_with_projects, submit, synthetic_index,
};
use ctxhub_core::format::{Commit, Feature, IndexJson, Loc, Symbol};
use ctxhub_store::auth::{Role, User};
use ctxhub_store::knowledge::put_knowledge;
use ctxhub_store::notes::ingest_work_note;
use ctxhub_store::queries::common::{Answer, SourceKind, Stale};
use ctxhub_store::queries::memory::{
    file_history, recall, repo_state, FileView, RecallItem, RecallQuery, RepoStateView,
};
use ctxhub_store::queries::search::SearchKind;
use ctxhub_store::queries::source::get_source;
use ctxhub_store::queries::symbols::{get_symbol, SymbolResult};
use ctxhub_store::Store;
use serde_json::{json, Value};

struct Hub {
    store: Store,
    dir: tempfile::TempDir,
    dev: User,
}

fn hub() -> Hub {
    let store = store_with_projects(&[(1, "p")]);
    let dev = new_user(&store, "hai", Role::Dev);
    Hub {
        store,
        dir: tempfile::tempdir().unwrap(),
        dev,
    }
}

fn refs(over: Value) -> Value {
    merge(
        json!({ "files": [], "symbols": [], "features": [], "tickets": [] }),
        over,
    )
}

fn sections(doing: &str) -> Value {
    json!({ "doing": doing, "done": "-", "decisions": "-", "abandoned": "-", "pointers": "-", "next": "-" })
}

fn commit(hash: &str, files: &[&str]) -> Commit {
    Commit {
        hash: hash.into(),
        date: "2026-11-01T00:00:00Z".into(),
        author: "Tester".into(),
        message: format!("change {hash}"),
        features: vec![],
        jira: vec![],
        files: files.iter().map(|f| f.to_string()).collect(),
    }
}

/// Newest first, like git log: c3, c2, c1.
fn code_index(repo: &str) -> IndexJson {
    let mut idx = synthetic_index();
    idx.repo = repo.into();
    idx.branch = "main".into();
    idx.commit = "c3".into();
    idx.ancestors = vec!["c2".into(), "c1".into()];
    idx.indexed_at = "2026-11-02T00:00:00Z".into();
    idx.conventions = "his-server".into();
    idx.files = [
        "a.cs",
        "b.ts",
        "src/cart/total.ts",
        "src/x/index.ts",
        "src/y/index.ts",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    idx.features = vec![Feature {
        code: "M02F00720".into(),
        module: "M02".into(),
        name: Some("Kê đơn".into()),
        files: vec!["a.cs".into()],
    }];
    idx.symbols = vec![Symbol {
        id: "a.cs#Svc.Run".into(),
        kind: "method".into(),
        name: "Run".into(),
        container: Some("Svc".into()),
        signature: "void Run()".into(),
        body: None,
        attributes: vec![],
        attr_args: None,
        feature: Some("M02F00720".into()),
        module: None,
        loc: Loc {
            file: "a.cs".into(),
            line: 3,
            end_line: None,
        },
    }];
    idx.commits = vec![
        commit("c3", &["a.cs"]),
        commit("c2", &["a.cs", "b.ts"]),
        commit("c1", &["a.cs"]),
    ];
    idx
}

fn index_repo(h: &Hub, repo: &str) {
    submit(&h.store, h.dir.path(), &h.dev, "p", &code_index(repo), "s").unwrap();
}

fn note(h: &Hub, over: Value) -> i64 {
    let n = merge(
        json!({ "project": "p", "repo": "r1", "branch": "main", "commit": "c3", "session_id": "s", "auto": false, "dirty": false, "refs": refs(json!({})), "sections": sections("việc đang làm") }),
        over,
    );
    ingest_work_note(&h.store, h.dir.path(), &h.dev, &n)
        .unwrap()
        .id
}

fn auto_note(h: &Hub, over: Value) -> i64 {
    note(h, merge(json!({ "auto": true, "sections": null }), over))
}

fn state(h: &Hub, repo: &str, branch: &str) -> RepoStateView {
    match h.store.read(|c| repo_state(c, "p", repo, branch)).unwrap() {
        Answer::Found(s) => s,
        Answer::Empty(e) => panic!("expected a state, got {}", e.reason),
    }
}

fn ask(h: &Hub, prompt: &str, repo: &str, exclude: &[String]) -> Vec<RecallItem> {
    h.store
        .read(|c| {
            recall(
                c,
                &RecallQuery {
                    project: "p",
                    repo,
                    prompt,
                    exclude,
                },
            )
        })
        .unwrap()
}

fn ask1(h: &Hub, prompt: &str) -> Vec<RecallItem> {
    ask(h, prompt, "r1", &[])
}

fn note_ids(items: &[RecallItem]) -> Vec<Option<i64>> {
    items
        .iter()
        .map(|i| i.note.as_ref().map(|n| n.id))
        .collect()
}

fn file_view(h: &Hub, project: &str, repo: &str, path: &str) -> Answer<FileView> {
    h.store
        .read(|c| file_history(c, project, repo, path))
        .unwrap()
}

mod repo_state_cases {
    use super::*;

    #[test]
    fn state_keeps_the_newest_prose_note_per_session_three_at_most_same_branch_first() {
        let h = hub();
        index_repo(&h, "r1");
        note(&h, json!({ "session_id": "s1", "branch": "main" }));
        note(&h, json!({ "session_id": "s2", "branch": "main" }));
        note(&h, json!({ "session_id": "s3", "branch": "main" }));
        let newest_s3 = note(
            &h,
            json!({ "session_id": "s3", "branch": "main", "sections": sections("bản mới của s3") }),
        );
        note(&h, json!({ "session_id": "s4", "branch": "other" }));
        note(&h, json!({ "session_id": "s5", "branch": "other" }));
        let notes = state(&h, "r1", "main").notes;
        assert_eq!(notes.len(), 3);
        assert!(notes.iter().all(|n| n.branch == "main"));
        assert_eq!(
            notes
                .iter()
                .map(|n| n.session_id.as_str())
                .collect::<Vec<_>>(),
            ["s3", "s2", "s1"]
        );
        assert_eq!(notes[0].id, newest_s3);
        assert_eq!(notes[0].sections.as_ref().unwrap().doing, "bản mới của s3");
    }

    #[test]
    fn later_auto_note_becomes_later_files() {
        let h = hub();
        index_repo(&h, "r1");
        note(
            &h,
            json!({ "session_id": "s", "refs": refs(json!({ "files": ["a.cs"] })) }),
        );
        auto_note(
            &h,
            json!({ "session_id": "s", "refs": refs(json!({ "files": ["a.cs", "b.ts"] })) }),
        );
        let s = state(&h, "r1", "main");
        assert_eq!(s.notes.len(), 1);
        assert_eq!(s.notes[0].later_files, ["b.ts"]);
        assert!(s.unwritten.is_empty());
    }

    #[test]
    fn auto_notes_older_than_the_prose_note_do_not_count_as_later() {
        let h = hub();
        index_repo(&h, "r1");
        auto_note(
            &h,
            json!({ "session_id": "s", "refs": refs(json!({ "files": ["old.ts"] })) }),
        );
        note(&h, json!({ "session_id": "s" }));
        assert!(state(&h, "r1", "main").notes[0].later_files.is_empty());
    }

    #[test]
    fn session_with_only_an_auto_note_is_listed_as_unwritten() {
        let h = hub();
        index_repo(&h, "r1");
        auto_note(
            &h,
            json!({ "session_id": "u1", "refs": refs(json!({ "files": ["a.cs"] })) }),
        );
        let newest = auto_note(
            &h,
            json!({ "session_id": "u1", "refs": refs(json!({ "files": ["b.ts", "a.cs"] })) }),
        );
        let s = state(&h, "r1", "main");
        assert!(s.notes.is_empty());
        assert_eq!(s.unwritten.len(), 1);
        assert_eq!(s.unwritten[0].session_id, "u1");
        let mut files = s.unwritten[0].files.clone();
        files.sort();
        assert_eq!(files, ["a.cs", "b.ts"]);
        let src = &s.unwritten[0].source;
        assert_eq!(
            (src.submission_id, src.kind, src.file.as_str(), src.line),
            (newest, SourceKind::Note, "note.md", Some(1))
        );
    }

    #[test]
    fn unwritten_sessions_newest_first_five_at_most() {
        let h = hub();
        for i in 1..=7 {
            auto_note(&h, json!({ "session_id": format!("u{i}") }));
        }
        let ids: Vec<String> = state(&h, "r1", "main")
            .unwritten
            .iter()
            .map(|u| u.session_id.clone())
            .collect();
        assert_eq!(ids, ["u7", "u6", "u5", "u4", "u3"]);
    }

    #[test]
    fn two_checkouts_on_different_branches_in_one_session_keep_a_note_each_the_others_auto_note_stays_unwritten(
    ) {
        let h = hub();
        index_repo(&h, "r1");
        let on_main = note(
            &h,
            json!({ "session_id": "S", "branch": "main", "sections": sections("việc trên main") }),
        );
        let on_b = note(
            &h,
            json!({ "session_id": "S", "branch": "feat-b", "sections": sections("việc trên feat-b") }),
        );
        let for_b = state(&h, "r1", "feat-b").notes;
        assert_eq!(
            for_b.iter().map(|n| n.id).collect::<Vec<_>>(),
            [on_b, on_main]
        ); // asked branch first
        assert_eq!(
            for_b[0].sections.as_ref().unwrap().doing,
            "việc trên feat-b"
        );
        assert_eq!(
            state(&h, "r1", "main")
                .notes
                .iter()
                .map(|n| n.id)
                .collect::<Vec<_>>(),
            [on_main, on_b]
        );

        auto_note(
            &h,
            json!({ "session_id": "T", "branch": "main", "refs": refs(json!({ "files": ["a.cs"] })) }),
        );
        auto_note(
            &h,
            json!({ "session_id": "T", "branch": "feat-b", "refs": refs(json!({ "files": ["b.ts"] })) }),
        );
        note(
            &h,
            json!({ "session_id": "T", "branch": "main", "sections": sections("chỉ main ghi") }),
        );
        let s = state(&h, "r1", "feat-b");
        assert_eq!(
            s.unwritten
                .iter()
                .map(|u| (u.session_id.as_str(), u.files.clone()))
                .collect::<Vec<_>>(),
            [("T", vec!["b.ts".to_string()])]
        );
        assert!(s
            .notes
            .iter()
            .find(|n| n.session_id == "T")
            .unwrap()
            .later_files
            .is_empty()); // feat-b's files are not main's later files
    }

    #[test]
    fn notes_are_shared_across_checkouts_and_branches() {
        let h = hub();
        index_repo(&h, "r1");
        let id = note(
            &h,
            json!({ "branch": "fix/PROJ-2646", "session_id": "other" }),
        );
        assert_eq!(
            state(&h, "r1", "main")
                .notes
                .iter()
                .map(|n| n.id)
                .collect::<Vec<_>>(),
            [id]
        );
    }

    #[test]
    fn index_is_null_when_the_repo_has_no_code_index_set_when_it_has() {
        let h = hub();
        note(&h, json!({}));
        assert!(state(&h, "r1", "main").index.is_none());
        index_repo(&h, "r1");
        let index = state(&h, "r1", "main").index.unwrap();
        assert_eq!(index.commit, "c3");
        assert!(!index.submitted_at.is_empty());
    }

    #[test]
    fn an_index_on_another_branch_is_used_when_the_asked_one_has_none() {
        let h = hub();
        index_repo(&h, "r1");
        assert_eq!(state(&h, "r1", "feature/x").index.unwrap().commit, "c3");
    }

    #[test]
    fn stale_counts_indexed_commits_touching_the_note_files() {
        let h = hub();
        index_repo(&h, "r1");
        note(
            &h,
            json!({ "session_id": "a", "commit": "c1", "refs": refs(json!({ "files": ["a.cs"] })) }),
        );
        note(
            &h,
            json!({ "session_id": "b", "commit": "c1", "refs": refs(json!({ "files": ["unrelated.ts"] })) }),
        );
        note(
            &h,
            json!({ "session_id": "c", "commit": "zzz", "refs": refs(json!({ "files": ["a.cs"] })) }),
        );
        let notes = state(&h, "r1", "main").notes;
        let by = |s: &str| {
            notes
                .iter()
                .find(|n| n.session_id == s)
                .unwrap()
                .stale
                .clone()
        };
        assert_eq!(
            by("a"),
            Stale::Commits {
                commits: 2,
                index_commit: "c3".into()
            }
        );
        assert_eq!(
            by("b"),
            Stale::Commits {
                commits: 0,
                index_commit: "c3".into()
            }
        );
        assert_eq!(by("c"), Stale::Unknown { unknown: true });
    }

    #[test]
    fn a_note_without_files_at_an_indexed_commit_is_not_stale() {
        let h = hub();
        index_repo(&h, "r1");
        note(&h, json!({ "commit": "c3", "refs": refs(json!({})) }));
        assert_eq!(
            state(&h, "r1", "main").notes[0].stale,
            Stale::Commits {
                commits: 0,
                index_commit: "c3".into()
            }
        );
    }

    #[test]
    fn stale_is_unknown_without_an_index() {
        let h = hub();
        note(&h, json!({ "refs": refs(json!({ "files": ["a.cs"] })) }));
        assert_eq!(
            state(&h, "r1", "main").notes[0].stale,
            Stale::Unknown { unknown: true }
        );
    }

    #[test]
    fn the_note_source_can_be_read_back_with_get_source() {
        let h = hub();
        let id = note(
            &h,
            json!({ "session_id": "s", "sections": sections("đọc lại được") }),
        );
        let view = state(&h, "r1", "main").notes.remove(0);
        let s = &view.source;
        assert_eq!(
            (
                s.submission_id,
                s.kind,
                s.file.as_str(),
                s.line,
                s.repo.as_deref()
            ),
            (id, SourceKind::Note, "note.md", Some(1), Some("r1"))
        );
        let text = h
            .store
            .read(|c| get_source(c, h.dir.path(), &view.source))
            .unwrap()
            .found()
            .expect("source not found");
        assert!(text.text.contains("đọc lại được"));
    }

    #[test]
    fn state_of_an_unknown_repo_is_empty_with_reason_repo_not_found() {
        let h = hub();
        index_repo(&h, "r1");
        let r = h
            .store
            .read(|c| repo_state(c, "p", "nope", "main"))
            .unwrap();
        assert_eq!(r.reason(), Some("repo_not_found"));
        let Answer::Empty(e) = r else { panic!() };
        assert!(e.items.is_empty());
    }

    #[test]
    fn unknown_project_is_empty_with_reason_project_not_found_an_enrolled_repo_without_data_is_known(
    ) {
        let h = hub();
        assert_eq!(
            h.store
                .read(|c| repo_state(c, "zzz", "r1", "main"))
                .unwrap()
                .reason(),
            Some("project_not_found")
        );
        h.store
            .write(|c| {
                Ok(c.execute(
                    "INSERT INTO repos(project_id, name, origin, conventions, default_branch, feature_regex) VALUES (1, 'fresh', 'example.com/fresh', 'generic', 'main', 'x')",
                    [],
                )
                .map(|_| ())?)
            })
            .unwrap();
        let s = state(&h, "fresh", "main");
        assert!(s.index.is_none() && s.notes.is_empty() && s.unwritten.is_empty());
    }
}

mod file_history_cases {
    use super::*;

    #[test]
    fn file_history_returns_notes_commits_feature_and_symbols_of_a_file() {
        let h = hub();
        index_repo(&h, "r1");
        let id = note(&h, json!({ "refs": refs(json!({ "files": ["a.cs"] })) }));
        note(
            &h,
            json!({ "session_id": "z", "refs": refs(json!({ "files": ["b.ts"] })) }),
        );
        let view = file_view(&h, "p", "r1", "a.cs")
            .found()
            .expect("expected a view");
        assert_eq!(view.path, "a.cs");
        assert_eq!(view.notes.iter().map(|n| n.id).collect::<Vec<_>>(), [id]);
        assert_eq!(
            view.commits
                .iter()
                .map(|c| c.hash.as_str())
                .collect::<Vec<_>>(),
            ["c3", "c2", "c1"]
        );
        let c0 = &view.commits[0].source;
        assert_eq!(
            (c0.kind, c0.file.as_str(), c0.repo.as_deref()),
            (SourceKind::Commit, "c3", Some("r1"))
        );
        assert_eq!(view.features, ["M02F00720"]);
        assert_eq!(
            view.symbols
                .iter()
                .map(|s| (s.name.as_str(), s.kind.as_str(), s.line))
                .collect::<Vec<_>>(),
            [("Run", "method", 3)]
        );
    }

    #[test]
    fn a_file_nobody_mentions_is_empty_with_reason_no_match() {
        let h = hub();
        index_repo(&h, "r1");
        assert_eq!(
            file_view(&h, "p", "r1", "nothing.cs").reason(),
            Some("no_match")
        );
    }

    #[test]
    fn unknown_repo_and_unknown_project() {
        let h = hub();
        index_repo(&h, "r1");
        assert_eq!(
            file_view(&h, "p", "nope", "a.cs").reason(),
            Some("repo_not_found")
        );
        assert_eq!(
            file_view(&h, "zzz", "r1", "a.cs").reason(),
            Some("project_not_found")
        );
    }
}

mod recall_cases {
    use super::*;

    #[test]
    fn a_feature_code_in_the_prompt_finds_notes_about_it_then_the_feature_itself() {
        let h = hub();
        enroll_his(&h.store, &h.dev, "p", "r1");
        index_repo(&h, "r1");
        let id = note(
            &h,
            json!({ "refs": refs(json!({ "features": ["M02F00720"] })) }),
        );
        let items = ask1(&h, "sửa M02F00720 giúp anh");
        assert_eq!(
            items.iter().map(|i| i.kind).collect::<Vec<_>>(),
            [SearchKind::Note, SearchKind::Feature]
        );
        assert_eq!(items[0].note.as_ref().unwrap().id, id);
        assert_eq!(items[0].key, format!("note:{id}:note.md:1"));
        assert_eq!(items[1].source.kind, SourceKind::Code);
    }

    #[test]
    fn a_ticket_key_finds_the_notes_that_name_it() {
        let h = hub();
        let id = note(
            &h,
            json!({ "refs": refs(json!({ "tickets": ["PROJ-2646"] })) }),
        );
        assert_eq!(note_ids(&ask1(&h, "làm tiếp PROJ-2646 nhé")), [Some(id)]);
    }

    #[test]
    fn a_greeting_finds_nothing() {
        let h = hub();
        index_repo(&h, "r1");
        note(
            &h,
            json!({ "refs": refs(json!({ "features": ["M02F00720"] })) }),
        );
        assert!(ask1(&h, "chào em").is_empty());
    }

    #[test]
    fn a_file_name_in_the_prompt_finds_the_file_and_the_notes_about_it() {
        let h = hub();
        index_repo(&h, "r1");
        let id = note(
            &h,
            json!({ "refs": refs(json!({ "files": ["src/cart/total.ts"] })) }),
        );
        let items = ask1(&h, "sao total.ts tính sai");
        assert_eq!(
            items.iter().map(|i| i.kind).collect::<Vec<_>>(),
            [SearchKind::Note, SearchKind::File]
        );
        assert_eq!(items[0].note.as_ref().unwrap().id, id);
        assert_eq!(items[1].source.file, "src/cart/total.ts");
        assert!(ask1(&h, "xem src/cart/total.ts đi")
            .iter()
            .any(|i| i.kind == SearchKind::File));
    }

    #[test]
    fn a_bare_file_name_shared_by_two_files_of_a_repo_is_not_a_clear_match() {
        let h = hub();
        index_repo(&h, "r1");
        assert!(ask1(&h, "mở index.ts giúp").is_empty());
        assert_eq!(
            ask1(&h, "mở src/x/index.ts giúp")
                .iter()
                .map(|i| i.source.file.as_str())
                .collect::<Vec<_>>(),
            ["src/x/index.ts"]
        );
    }

    #[test]
    fn a_symbol_name_finds_notes_that_reference_it_and_the_symbol() {
        let h = hub();
        index_repo(&h, "r1");
        let id = note(
            &h,
            json!({ "refs": refs(json!({ "symbols": ["Svc.Run"] })) }),
        );
        let items = ask1(&h, "hàm Run bị lỗi gì vậy");
        assert_eq!(
            items.iter().map(|i| i.kind).collect::<Vec<_>>(),
            [SearchKind::Note, SearchKind::Symbol]
        );
        assert_eq!(items[0].note.as_ref().unwrap().id, id);
        assert_eq!(items[1].title, "Svc.Run");
    }

    #[test]
    fn symbol_names_are_case_sensitive() {
        let h = hub();
        index_repo(&h, "r1");
        assert!(ask1(&h, "please run it").is_empty());
    }

    #[test]
    fn two_meaningful_words_in_one_note_match_it() {
        let h = hub();
        note(
            &h,
            json!({ "sections": sections("Tính voucher cho giỏ hàng khi thanh toán") }),
        );
        let items = ask1(&h, "tính voucher cho giỏ hàng");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, SearchKind::Note);
        assert_eq!(items[0].note.as_ref().unwrap().session_id, "s");
    }

    #[test]
    fn a_single_shared_word_is_not_enough() {
        let h = hub();
        note(
            &h,
            json!({ "sections": sections("Tính voucher cho giỏ hàng") }),
        );
        assert!(ask1(&h, "voucher xyzabc").is_empty());
    }

    #[test]
    fn an_unknown_ticket_does_not_suppress_the_word_rule() {
        let h = hub();
        let id = note(
            &h,
            json!({ "sections": sections("Tính tổng hoá đơn bị lệch") }),
        );
        assert_eq!(
            note_ids(&ask1(&h, "PROJ-9999 lỗi tính tổng hoá đơn")),
            [Some(id)]
        );
    }

    #[test]
    fn an_unknown_ticket_with_fewer_than_two_matching_words_finds_nothing() {
        let h = hub();
        note(
            &h,
            json!({ "sections": sections("Tính tổng hoá đơn bị lệch") }),
        );
        assert!(ask1(&h, "PROJ-9999 lỗi tổng quát").is_empty());
    }

    #[test]
    fn an_unknown_feature_code_does_not_suppress_the_word_rule() {
        let h = hub();
        let id = note(
            &h,
            json!({ "sections": sections("Tính tổng hoá đơn bị lệch") }),
        );
        assert_eq!(
            note_ids(&ask1(&h, "M99F99999 tính tổng hoá đơn")),
            [Some(id)]
        );
    }

    #[test]
    fn words_typed_without_diacritics_find_text_with_đ() {
        let h = hub();
        let id = note(&h, json!({ "sections": sections("đăng nhập hoá đơn") }));
        assert_eq!(note_ids(&ask1(&h, "dang nhap hoa don")), [Some(id)]);
    }

    #[test]
    fn words_typed_with_đ_find_text_without_diacritics() {
        let h = hub();
        let id = note(&h, json!({ "sections": sections("dang nhap hoa don") }));
        assert_eq!(note_ids(&ask1(&h, "đăng nhập hoá đơn")), [Some(id)]);
    }

    #[test]
    fn every_word_of_the_match_may_need_the_đ_swap() {
        let h = hub();
        let id = note(&h, json!({ "sections": sections("đơn đăng đồng") }));
        assert_eq!(note_ids(&ask1(&h, "don dang dong")), [Some(id)]);
        let id2 = note(
            &h,
            json!({ "session_id": "t", "sections": sections("dieu duong") }),
        );
        assert_eq!(note_ids(&ask1(&h, "điều dưỡng")), [Some(id2)]);
    }

    #[test]
    fn stop_words_do_not_make_a_match() {
        let h = hub();
        note(
            &h,
            json!({ "sections": sections("giúp anh sửa the and with") }),
        );
        assert!(ask1(&h, "giúp anh sửa the and with").is_empty());
    }

    #[test]
    fn exclude_lists_keys_that_are_not_returned_again() {
        let h = hub();
        enroll_his(&h.store, &h.dev, "p", "r1");
        know_feature(&h.store, "p", "r1", "M02F00720"); // an index of the repo has the feature the prompt names
        note(
            &h,
            json!({ "refs": refs(json!({ "features": ["M02F00720"] })) }),
        );
        let first = ask1(&h, "M02F00720");
        assert_eq!(first.len(), 1);
        assert!(ask(&h, "M02F00720", "r1", &[first[0].key.clone()]).is_empty());
    }

    #[test]
    fn never_more_than_three_items() {
        let h = hub();
        enroll_his(&h.store, &h.dev, "p", "r1");
        know_feature(&h.store, "p", "r1", "M02F00720"); // an index of the repo has the feature the prompt names
        for i in 0..6 {
            note(
                &h,
                json!({ "session_id": format!("s{i}"), "refs": refs(json!({ "features": ["M02F00720"] })) }),
            );
        }
        assert_eq!(ask1(&h, "M02F00720").len(), 3);
    }

    #[test]
    fn items_of_the_same_repo_come_first_then_newest_first() {
        let h = hub();
        enroll_his(&h.store, &h.dev, "p", "r1");
        know_feature(&h.store, "p", "r1", "M02F00720"); // an index of the repo has the feature the prompt names
        let other = note(
            &h,
            json!({ "repo": "r2", "session_id": "x", "refs": refs(json!({ "features": ["M02F00720"] })) }),
        );
        let mine = note(
            &h,
            json!({ "repo": "r1", "session_id": "y", "refs": refs(json!({ "features": ["M02F00720"] })) }),
        );
        let newer_other = note(
            &h,
            json!({ "repo": "r2", "session_id": "z", "refs": refs(json!({ "features": ["M02F00720"] })) }),
        );
        assert_eq!(
            note_ids(&ask(&h, "M02F00720", "r1", &[])),
            [Some(mine), Some(newer_other), Some(other)]
        );
        assert_eq!(
            note_ids(&ask(&h, "M02F00720", "r2", &[])),
            [Some(newer_other), Some(other), Some(mine)]
        );
    }

    #[test]
    fn odd_and_huge_prompts_do_not_throw() {
        let h = hub();
        index_repo(&h, "r1");
        note(
            &h,
            json!({ "refs": refs(json!({ "features": ["M02F00720"] })) }),
        );
        assert!(ask1(&h, "\"a*b:(c").is_empty());
        assert!(ask1(&h, "NEAR( OR AND \"' -- ; DROP TABLE x").is_empty());
        assert!(ask1(&h, &"x".repeat(20000)).is_empty());
        assert!(ask1(&h, &"tên đúng đắn đầy đủ ".repeat(500)).is_empty());
    }

    #[test]
    fn only_the_first_2000_characters_are_examined() {
        let h = hub();
        enroll_his(&h.store, &h.dev, "p", "r1");
        know_feature(&h.store, "p", "r1", "M02F00720"); // an index of the repo has the feature the prompt names
        note(
            &h,
            json!({ "refs": refs(json!({ "features": ["M02F00720"] })) }),
        );
        assert!(ask1(&h, &format!("{}M02F00720", "x ".repeat(1500))).is_empty());
        assert_eq!(
            ask1(&h, &format!("M02F00720 {}", "x ".repeat(1500))).len(),
            1
        );
    }

    #[test]
    fn an_unknown_project_gives_nothing() {
        let h = hub();
        let r = h
            .store
            .read(|c| {
                recall(
                    c,
                    &RecallQuery {
                        project: "zzz",
                        repo: "r1",
                        prompt: "M02F00720",
                        exclude: &[],
                    },
                )
            })
            .unwrap();
        assert!(r.is_empty());
    }
}

mod get_symbol_notes {
    use super::*;

    fn one(h: &Hub) -> Box<ctxhub_store::queries::symbols::SymbolAnswer> {
        match h.store.read(|c| get_symbol(c, "p", "Run", None)).unwrap() {
            SymbolResult::One(o) => o,
            _ => panic!("expected one symbol"),
        }
    }

    #[test]
    fn get_symbol_returns_notes_that_reference_the_symbol() {
        let h = hub();
        index_repo(&h, "r1");
        let by_qualified = note(
            &h,
            json!({ "session_id": "a", "refs": refs(json!({ "symbols": ["Svc.Run"] })) }),
        );
        let by_name = note(
            &h,
            json!({ "session_id": "b", "refs": refs(json!({ "symbols": ["Run"] })) }),
        );
        note(
            &h,
            json!({ "session_id": "c", "refs": refs(json!({ "symbols": ["Svc.Other"] })) }),
        );
        let r = one(&h);
        let mut ids: Vec<i64> = r.notes.iter().map(|n| n.id).collect();
        ids.sort();
        let mut want = vec![by_qualified, by_name];
        want.sort();
        assert_eq!(ids, want);
        assert_eq!(r.notes[0].source.kind, SourceKind::Note);
    }

    #[test]
    fn a_symbol_nobody_mentions_has_an_empty_notes_list() {
        let h = hub();
        index_repo(&h, "r1");
        assert!(one(&h).notes.is_empty());
    }
}

mod knowledge_staleness {
    use super::*;

    fn age(h: &Hub, key: &str, at: &str) {
        h.store
            .write(|c| Ok(c.execute("UPDATE submissions SET created_at = ?1 WHERE id IN (SELECT submission_id FROM knowledge WHERE key = ?2)", [at, key]).map(|_| ())?))
            .unwrap();
    }

    fn item(h: &Hub, key: &str, files: &[&str], repo: &str) {
        let v = json!({ "project": "p", "repo": repo, "key": key, "kind": "fact", "title": format!("Mục {key}"), "body": format!("nội dung {key}"), "refs": { "files": files } });
        put_knowledge(&h.store, h.dir.path(), &h.dev, &v, None).unwrap();
    }

    fn file_items(h: &Hub, path: &str, repo: &str) -> Vec<(String, Option<Stale>)> {
        file_view(h, "p", repo, path)
            .found()
            .unwrap()
            .knowledge
            .into_iter()
            .map(|k| (k.line.key, k.stale))
            .collect()
    }

    #[test]
    fn an_item_with_file_refs_reports_the_commits_that_touched_those_files_since_it_was_written() {
        let h = hub();
        enroll(&h.store, &h.dev, "p", "r1");
        enroll(&h.store, &h.dev, "p", "r2");
        index_repo(&h, "r1"); // commits c3 (a.cs), c2 (a.cs, b.ts), c1 (a.cs), all dated 2026-11-01
        item(&h, "old-a", &["a.cs"], "r1");
        item(&h, "old-b", &["b.ts", "src/none.cs"], "r1");
        item(&h, "fresh", &["a.cs"], "r1");
        let plain = json!({ "project": "p", "repo": "r1", "key": "no-refs", "kind": "convention", "title": "Quy ước đặt tên bảng", "body": "Tên bảng viết thường." });
        put_knowledge(&h.store, h.dir.path(), &h.dev, &plain, None).unwrap();
        age(&h, "old-a", "2026-10-01T00:00:00.000Z");
        age(&h, "old-b", "2026-10-01T00:00:00.000Z");
        age(&h, "fresh", "2026-11-15T00:00:00.000Z");
        let by_key = |path: &str| -> std::collections::BTreeMap<String, Option<Stale>> {
            file_items(&h, path, "r1").into_iter().collect()
        };
        let a = by_key("a.cs");
        assert_eq!(a.len(), 2);
        assert_eq!(
            a["old-a"],
            Some(Stale::Commits {
                commits: 3,
                index_commit: "c3".into()
            })
        );
        assert_eq!(
            a["fresh"],
            Some(Stale::Commits {
                commits: 0,
                index_commit: "c3".into()
            })
        );
        let b = by_key("b.ts");
        assert_eq!(b.len(), 1);
        assert_eq!(
            b["old-b"],
            Some(Stale::Commits {
                commits: 1,
                index_commit: "c3".into()
            })
        );
        let asked = ask(&h, "đặt tên bảng viết thường", "r1", &[]);
        assert_eq!(
            asked.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(),
            ["Quy ước đặt tên bảng"]
        );
        assert!(asked[0].stale.is_none());

        item(&h, "elsewhere", &["a.cs"], "r2"); // repo without an index
        assert_eq!(
            file_items(&h, "a.cs", "r2")
                .into_iter()
                .map(|x| x.1)
                .collect::<Vec<_>>(),
            [Some(Stale::Unknown { unknown: true })]
        );
    }

    /// The TS test counts the statements that hold a julianday scan; here the same count comes from SQLite's statement trace.
    #[test]
    fn staleness_is_computed_only_for_the_items_that_are_returned() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SCANS: AtomicUsize = AtomicUsize::new(0);
        let h = hub();
        enroll_his(&h.store, &h.dev, "p", "r1");
        index_repo(&h, "r1");
        for i in 0..40 {
            let v = json!({ "project": "p", "repo": "r1", "key": format!("m{i}"), "kind": "fact", "title": format!("Mục số {i}"), "body": "nội dung",
                "refs": { "files": ["a.cs"], "features": ["M02F00720"] } });
            put_knowledge(&h.store, h.dir.path(), &h.dev, &v, None).unwrap();
        }
        h.store
            .write(|c| {
                c.trace_v2(
                    rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT,
                    Some(|e: rusqlite::trace::TraceEvent| {
                        if let rusqlite::trace::TraceEvent::Stmt(_, sql) = e {
                            if sql.contains("julianday") {
                                SCANS.fetch_add(1, Ordering::SeqCst);
                            }
                        }
                    }),
                );
                Ok(())
            })
            .unwrap();
        SCANS.store(0, Ordering::SeqCst);
        let items = ask(&h, "M02F00720", "r1", &[]);
        assert_eq!(items.len(), 3);
        assert!(items
            .iter()
            .all(|i| i.kind == SearchKind::Knowledge && i.stale.is_some()));
        assert_eq!(SCANS.load(Ordering::SeqCst), 3);
        SCANS.store(0, Ordering::SeqCst);
        assert_eq!(file_items(&h, "a.cs", "r1").len(), 5);
        assert_eq!(SCANS.load(Ordering::SeqCst), 5);
    }
}
