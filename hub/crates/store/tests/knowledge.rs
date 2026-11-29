//! Port of tests/server-knowledge.test.ts. Cases that go through the MCP tools (hub_submit, hub_search, hub_get, hub_timeline, hub_state,
//! hub_file, the tool log) or through an old Bun database file are marked "Moved to Task N" below; the store functions behind them are
//! checked here with the same data.
mod common;

use common::{
    count, enroll, http_error, merge, new_user, payload_dirs, store_with_projects, strings,
};
use ctxhub_store::auth::{Role, User};
use ctxhub_store::knowledge::{
    derive_key, ensure_knowledge_chunks, get_knowledge, put_knowledge, KnowledgeItem, Put,
    KNOWLEDGE_GAP_SQL,
};
use ctxhub_store::notes::ingest_work_note;
use ctxhub_store::queries::common::{Answer, SourceKind};
use ctxhub_store::queries::history::{timeline, TimelineFilter};
use ctxhub_store::queries::memory::{
    file_history, recall, repo_state, FileView, RecallItem, RecallQuery, RepoStateView,
};
use ctxhub_store::queries::r#ref::{decode_ref, encode_ref, with_ref};
use ctxhub_store::queries::search::{search, SearchKind, SearchOptions};
use ctxhub_store::queries::source::get_source;
use ctxhub_store::submissions::delete_submission;
use ctxhub_store::Store;
use serde_json::{json, Value};

struct Hub {
    store: Store,
    dir: tempfile::TempDir,
    dev: User,
    ba: User,
}

fn hub() -> Hub {
    let store = store_with_projects(&[(1, "his")]);
    let dev = new_user(&store, "dev1", Role::Dev);
    let ba = new_user(&store, "an", Role::Ba);
    for name in ["his-server", "his-web"] {
        enroll(&store, &dev, "his", name);
    }
    Hub {
        store,
        dir: tempfile::tempdir().unwrap(),
        dev,
        ba,
    }
}

fn input(over: Value) -> Value {
    merge(
        json!({
            "project": "his", "repo": "his-server", "kind": "decision", "title": "Dùng PostgreSQL cho báo cáo", "body": "Báo cáo đọc từ bản sao PostgreSQL.",
            "refs": { "files": ["src/Report.cs"], "features": ["M02F00720"], "tickets": ["HIS-12"] },
        }),
        over,
    )
}

fn try_put(h: &Hub, over: Value) -> anyhow::Result<Put> {
    put_knowledge(&h.store, h.dir.path(), &h.dev, &input(over), None)
}

fn put(h: &Hub, over: Value) -> Put {
    try_put(h, over).unwrap()
}

fn get(h: &Hub, repo: Option<&str>, key: &str) -> Option<KnowledgeItem> {
    h.store
        .read(|c| get_knowledge(c, "his", repo, key))
        .unwrap()
}

fn item(h: &Hub, key: &str) -> KnowledgeItem {
    get(h, Some("his-server"), key).unwrap_or_else(|| panic!("no item {key}"))
}

fn expect_http(r: anyhow::Result<impl std::fmt::Debug>, status: u16, message: &str) {
    assert_eq!(http_error(&r.unwrap_err()), (status, message.to_string()));
}

fn rows(h: &Hub, sql: &str, p: impl rusqlite::Params) -> Vec<(String, String, String)> {
    h.store
        .read(|c| {
            let mut q = c.prepare(sql)?;
            let v = q
                .query_map(p, |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(v)
        })
        .unwrap()
}

fn age(h: &Hub, key: &str, at: &str) {
    h.store
        .write(|c| Ok(c.execute("UPDATE submissions SET created_at = ?1 WHERE id IN (SELECT submission_id FROM knowledge WHERE key = ?2)", [at, key]).map(|_| ())?))
        .unwrap();
}

fn state_of(h: &Hub, repo: &str) -> RepoStateView {
    h.store
        .read(|c| repo_state(c, "his", repo, "main"))
        .unwrap()
        .found()
        .unwrap()
}

fn file_of(h: &Hub, path: &str, repo: &str) -> FileView {
    h.store
        .read(|c| file_history(c, "his", repo, path))
        .unwrap()
        .found()
        .unwrap()
}

fn ask(h: &Hub, prompt: &str, exclude: &[&str], repo: &str) -> Vec<RecallItem> {
    let exclude: Vec<String> = exclude.iter().map(|s| s.to_string()).collect();
    h.store
        .read(|c| {
            recall(
                c,
                &RecallQuery {
                    project: "his",
                    repo,
                    prompt,
                    exclude: &exclude,
                },
            )
        })
        .unwrap()
}

fn keys(items: &[RecallItem]) -> Vec<String> {
    items.iter().map(|i| i.key.clone()).collect()
}

fn work_note(h: &Hub, doing: &str, over: Value) -> i64 {
    let n = merge(
        json!({
            "project": "his", "repo": "his-server", "branch": "main", "commit": "c1", "session_id": "s1", "auto": false, "dirty": false,
            "refs": { "files": [], "symbols": [], "features": [], "tickets": [] },
            "sections": { "doing": doing, "done": "-", "decisions": "-", "abandoned": "-", "pointers": "-", "next": "-" },
        }),
        over,
    );
    ingest_work_note(&h.store, h.dir.path(), &h.dev, &n)
        .unwrap()
        .id
}

fn search_hits(
    h: &Hub,
    q: &str,
    kinds: Vec<SearchKind>,
) -> Answer<Vec<ctxhub_store::queries::search::SearchHit>> {
    h.store
        .read(|c| {
            search(
                c,
                q,
                &SearchOptions {
                    project: Some("his"),
                    kinds,
                    ..SearchOptions::default()
                },
            )
        })
        .unwrap()
}

mod put_knowledge_cases {
    use super::*;

    #[test]
    fn put_stores_a_decision_for_a_repo_and_get_returns_it_with_refs() {
        let h = hub();
        let r = put(
            &h,
            json!({ "key": "dung-postgres", "agent": "claude-code" }),
        );
        assert_eq!(
            r,
            Put {
                key: "dung-postgres".into(),
                version: 1,
                created: true
            }
        );
        let item = item(&h, "dung-postgres");
        let v = &item.view;
        assert_eq!(
            (v.key.as_str(), v.kind.as_str(), v.title.as_str()),
            ("dung-postgres", "decision", "Dùng PostgreSQL cho báo cáo")
        );
        assert_eq!(v.body, "Báo cáo đọc từ bản sao PostgreSQL.");
        assert_eq!(
            (
                v.repo.as_deref(),
                v.status.as_str(),
                v.version,
                v.agent.as_deref()
            ),
            (Some("his-server"), "active", 1, Some("claude-code"))
        );
        assert_eq!(
            (&v.refs.files, &v.refs.features, &v.refs.tickets),
            (
                &vec!["src/Report.cs".to_string()],
                &vec!["M02F00720".to_string()],
                &vec!["HIS-12".to_string()]
            )
        );
        assert!(v.superseded_by.is_none());
        assert!(regex::Regex::new(r"^\d{4}-\d{2}-\d{2}T")
            .unwrap()
            .is_match(&v.updated_at));
        assert_eq!(
            (
                v.source.repo.as_deref(),
                v.source.file.as_str(),
                v.source.kind
            ),
            (Some("his-server"), "dung-postgres", SourceKind::Knowledge)
        );
        let sid = v.source.submission_id;
        let sub = rows(
            &h,
            "SELECT kind, repo, branch || '|' || \"commit\" FROM submissions WHERE id = ?1",
            [sid],
        );
        assert_eq!(
            sub,
            [(
                "knowledge".to_string(),
                "his-server".to_string(),
                "|".to_string()
            )]
        );
        let refs = rows(
            &h,
            "SELECT repo, kind, value FROM note_refs WHERE submission_id = ?1 ORDER BY kind",
            [sid],
        );
        let expect = [
            ("feature", "M02F00720"),
            ("file", "src/Report.cs"),
            ("ticket", "HIS-12"),
        ];
        assert_eq!(
            refs,
            expect
                .iter()
                .map(|(k, x)| ("his-server".to_string(), k.to_string(), x.to_string()))
                .collect::<Vec<_>>()
        );
        assert!(get(&h, Some("his-server"), "khong-co").is_none());
        assert!(get(&h, None, "dung-postgres").is_none());
    }

    #[test]
    fn writing_the_same_key_again_makes_version_2_and_keeps_version_1_readable() {
        let h = hub();
        put(
            &h,
            json!({ "key": "k1", "title": "Bản một", "body": "nội dung một", "agent": "codex" }),
        );
        let r = put(
            &h,
            json!({ "key": "k1", "title": "Bản hai", "body": "nội dung hai" }),
        );
        assert_eq!(
            r,
            Put {
                key: "k1".into(),
                version: 2,
                created: false
            }
        );
        let i = item(&h, "k1");
        assert_eq!(
            (i.view.version, i.view.title.as_str(), i.view.body.as_str()),
            (2, "Bản hai", "nội dung hai")
        );
        assert!(i.view.agent.is_none());
        let versions: Vec<_> = i
            .versions
            .iter()
            .map(|v| {
                (
                    v.version,
                    v.title.as_str(),
                    v.body.as_str(),
                    v.agent.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            versions,
            [
                (1, "Bản một", "nội dung một", Some("codex")),
                (2, "Bản hai", "nội dung hai", None)
            ]
        );
        assert_eq!(
            count(
                &h.store,
                "SELECT COUNT(*) FROM submissions WHERE kind = 'knowledge'"
            ),
            2
        );
    }

    #[test]
    fn a_missing_key_is_derived_from_a_vietnamese_title() {
        let h = hub();
        assert_eq!(
            put(&h, json!({ "title": "Dùng PostgreSQL cho báo cáo" })).key,
            "dung-postgresql-cho-bao-cao"
        );
        assert_eq!(
            put(
                &h,
                json!({ "title": "Đường dẫn  &  Điều kiện!!", "repo": "his-web" })
            )
            .key,
            "duong-dan-dieu-kien"
        );
        assert_eq!(
            put(&h, json!({ "title": "a".repeat(100), "repo": "his-web" })).key,
            "a".repeat(64)
        );
        assert_eq!(
            put(
                &h,
                json!({ "title": format!("{} b", "a".repeat(63)), "repo": "his-web" })
            )
            .key,
            "a".repeat(63)
        );
        assert!(try_put(&h, json!({ "title": "!!! 🎉" }))
            .unwrap_err()
            .to_string()
            .contains("invalid_field:key"));
        assert_eq!(derive_key("Dùng UTC"), "dung-utc");
    }

    #[test]
    fn the_same_key_may_exist_once_per_repo_and_once_for_the_project() {
        let h = hub();
        assert!(
            put(
                &h,
                json!({ "key": "chung", "repo": "his-server", "title": "của server" })
            )
            .created
        );
        assert!(
            put(
                &h,
                json!({ "key": "chung", "repo": "his-web", "title": "của web" })
            )
            .created
        );
        assert!(
            put(
                &h,
                json!({ "key": "chung", "repo": null, "title": "của project" })
            )
            .created
        );
        assert_eq!(
            get(&h, Some("his-server"), "chung").unwrap().view.title,
            "của server"
        );
        assert_eq!(
            get(&h, Some("his-web"), "chung").unwrap().view.title,
            "của web"
        );
        let p = get(&h, None, "chung").unwrap();
        assert_eq!(p.view.title, "của project");
        assert!(p.view.repo.is_none());
        assert!(p.view.source.repo.is_none());
        let again = put(
            &h,
            json!({ "key": "chung", "repo": "his-server", "title": "server lần 2" }),
        );
        assert_eq!((again.version, again.created), (2, false));
        assert_eq!(get(&h, None, "chung").unwrap().view.version, 1);
    }

    #[test]
    fn supersedes_marks_the_old_item_and_must_name_an_existing_key_in_the_same_scope() {
        let h = hub();
        put(&h, json!({ "key": "cu", "title": "Cũ" }));
        put(&h, json!({ "key": "khac-repo", "repo": "his-web" }));
        put(&h, json!({ "key": "cua-project", "repo": null }));
        let r = put(
            &h,
            json!({ "key": "moi", "title": "Mới", "supersedes": "cu" }),
        );
        assert_eq!(
            r,
            Put {
                key: "moi".into(),
                version: 1,
                created: true
            }
        );
        let old = item(&h, "cu").view;
        assert_eq!(
            (
                old.status.as_str(),
                old.superseded_by.as_deref(),
                old.version
            ),
            ("superseded", Some("moi"), 1)
        );
        assert_eq!(item(&h, "moi").view.status, "active");

        let before = count(&h.store, "SELECT COUNT(*) FROM submissions");
        for (key, supersedes) in [
            ("x1", "khong-co"),
            ("x2", "khac-repo"),
            ("x3", "cua-project"),
            ("x4", "x4"),
            ("moi", "moi"),
            ("x5", "BAD KEY"),
        ] {
            expect_http(
                try_put(&h, json!({ "key": key, "supersedes": supersedes })),
                422,
                "invalid_field:supersedes",
            );
        }
        assert_eq!(count(&h.store, "SELECT COUNT(*) FROM submissions"), before);
        assert_eq!(
            get(&h, Some("his-web"), "khac-repo").unwrap().view.status,
            "active"
        );

        // an item that is already superseded or retired keeps its own state
        put(&h, json!({ "key": "nghi", "status": "retired" }));
        put(&h, json!({ "key": "moi-hai", "supersedes": "nghi" }));
        put(&h, json!({ "key": "moi-ba", "supersedes": "cu" }));
        assert_eq!(item(&h, "nghi").view.status, "retired");
        let cu = item(&h, "cu").view;
        assert_eq!(
            (cu.status.as_str(), cu.superseded_by.as_deref()),
            ("superseded", Some("moi"))
        );
    }

    fn active_keys(h: &Hub) -> Vec<String> {
        state_of(h, "his-server")
            .knowledge
            .iter()
            .map(|l| l.key.clone())
            .collect()
    }

    #[test]
    fn an_item_that_was_superseded_and_is_resubmitted_with_supersedes_becomes_active_and_its_target_superseded(
    ) {
        let h = hub();
        put(&h, json!({ "key": "a", "title": "Mục A" }));
        put(
            &h,
            json!({ "key": "b", "title": "Mục B", "supersedes": "a" }),
        );
        let a = item(&h, "a").view;
        assert_eq!(
            (a.status.as_str(), a.superseded_by.as_deref()),
            ("superseded", Some("b"))
        );
        put(
            &h,
            json!({ "key": "a", "title": "Mục A", "supersedes": "b" }),
        );
        let a = item(&h, "a").view;
        assert_eq!((a.status.as_str(), a.version), ("active", 2));
        assert!(a.superseded_by.is_none());
        let b = item(&h, "b").view;
        assert_eq!(
            (b.status.as_str(), b.superseded_by.as_deref()),
            ("superseded", Some("a"))
        );
        assert_eq!(active_keys(&h), ["a"]);
    }

    #[test]
    fn a_retired_item_resubmitted_with_supersedes_becomes_active() {
        let h = hub();
        put(
            &h,
            json!({ "key": "a", "title": "Mục A", "status": "retired" }),
        );
        put(&h, json!({ "key": "b", "title": "Mục B" }));
        put(
            &h,
            json!({ "key": "a", "title": "Mục A", "supersedes": "b" }),
        );
        let a = item(&h, "a").view;
        assert_eq!((a.status.as_str(), a.version), ("active", 2));
        let b = item(&h, "b").view;
        assert_eq!(
            (b.status.as_str(), b.superseded_by.as_deref()),
            ("superseded", Some("a"))
        );
        assert_eq!(active_keys(&h), ["a"]);
    }

    #[test]
    fn supersedes_with_an_explicit_non_active_status_is_refused_and_neither_item_changes() {
        let h = hub();
        put(&h, json!({ "key": "a", "title": "Mục A" }));
        put(&h, json!({ "key": "b", "title": "Mục B" }));
        let before = count(&h.store, "SELECT COUNT(*) FROM submissions");
        expect_http(
            try_put(
                &h,
                json!({ "key": "b", "title": "Mục B", "supersedes": "a", "status": "retired" }),
            ),
            422,
            "invalid_field:status",
        );
        assert_eq!(count(&h.store, "SELECT COUNT(*) FROM submissions"), before);
        let (a, b) = (item(&h, "a").view, item(&h, "b").view);
        assert_eq!(
            (a.status.as_str(), a.version, b.status.as_str(), b.version),
            ("active", 1, "active", 1)
        );
    }

    #[test]
    fn retiring_an_item_keeps_its_history() {
        let h = hub();
        put(&h, json!({ "key": "k", "title": "Một", "body": "b1" }));
        let r = put(
            &h,
            json!({ "key": "k", "title": "Hai", "body": "b2", "status": "retired" }),
        );
        assert_eq!(
            r,
            Put {
                key: "k".into(),
                version: 2,
                created: false
            }
        );
        let i = item(&h, "k");
        assert_eq!(i.view.status, "retired");
        assert_eq!(
            i.versions.iter().map(|v| v.version).collect::<Vec<_>>(),
            [1, 2]
        );
        assert_eq!(i.versions[0].body, "b1");
        put(&h, json!({ "key": "k", "title": "Ba", "body": "b3" }));
        assert_eq!(item(&h, "k").versions.len(), 3);
    }

    #[test]
    fn rewriting_a_retired_item_without_a_status_keeps_it_retired() {
        let h = hub();
        put(&h, json!({ "key": "k", "status": "retired" }));
        assert_eq!(
            put(&h, json!({ "key": "k", "title": "Sửa lỗi chính tả" })).version,
            2
        );
        let k = item(&h, "k").view;
        assert_eq!(
            (k.status.as_str(), k.version, k.title.as_str()),
            ("retired", 2, "Sửa lỗi chính tả")
        );
        put(&h, json!({ "key": "cu" }));
        put(&h, json!({ "key": "moi", "supersedes": "cu" }));
        put(&h, json!({ "key": "cu", "body": "sửa nhỏ" }));
        let cu = item(&h, "cu").view;
        assert_eq!(
            (cu.status.as_str(), cu.superseded_by.as_deref(), cu.version),
            ("superseded", Some("moi"), 2)
        );
    }

    #[test]
    fn an_explicit_status_active_brings_a_retired_item_back() {
        let h = hub();
        put(&h, json!({ "key": "k", "status": "retired" }));
        put(&h, json!({ "key": "k", "status": "active" }));
        let k = item(&h, "k").view;
        assert_eq!((k.status.as_str(), k.version), ("active", 2));
        put(&h, json!({ "key": "cu" }));
        put(&h, json!({ "key": "moi", "supersedes": "cu" }));
        put(&h, json!({ "key": "cu", "status": "active" }));
        let back = item(&h, "cu").view;
        assert_eq!(back.status, "active");
        assert!(back.superseded_by.is_none());
    }

    #[test]
    fn a_derived_key_that_collides_with_a_different_title_is_refused_with_key_exists_and_nothing_is_written(
    ) {
        let h = hub();
        put(&h, json!({ "title": "Dùng UTC", "body": "bản đầu" }));
        let before = count(&h.store, "SELECT COUNT(*) FROM submissions");
        expect_http(
            try_put(&h, json!({ "title": "dùng utc!", "body": "bản khác" })),
            409,
            "key_exists",
        );
        let long = "x".repeat(70);
        put(
            &h,
            json!({ "title": format!("{long}1"), "repo": "his-web" }),
        );
        expect_http(
            try_put(
                &h,
                json!({ "title": format!("{long}2"), "repo": "his-web" }),
            ),
            409,
            "key_exists",
        );
        assert_eq!(
            count(&h.store, "SELECT COUNT(*) FROM submissions"),
            before + 1
        );
        let k = item(&h, "dung-utc").view;
        assert_eq!((k.version, k.body.as_str()), (1, "bản đầu"));
        assert_eq!(payload_dirs(h.dir.path()).len() as i64, before + 1);
        // an explicit key still rewrites on purpose
        let r = put(
            &h,
            json!({ "key": "dung-utc", "title": "dùng utc!", "body": "bản khác" }),
        );
        assert_eq!(
            r,
            Put {
                key: "dung-utc".into(),
                version: 2,
                created: false
            }
        );
    }

    #[test]
    fn the_same_title_without_a_key_rewrites_the_item() {
        let h = hub();
        put(&h, json!({ "title": "Dùng UTC", "body": "bản đầu" }));
        let r = put(&h, json!({ "title": "Dùng UTC", "body": "bản hai" }));
        assert_eq!(
            r,
            Put {
                key: "dung-utc".into(),
                version: 2,
                created: false
            }
        );
        assert_eq!(item(&h, "dung-utc").view.body, "bản hai");
    }

    #[test]
    fn a_title_that_is_only_a_masked_secret_is_refused() {
        let h = hub();
        expect_http(
            try_put(&h, json!({ "title": "password=Zz9Fake12345" })),
            422,
            "invalid_field:title",
        );
        expect_http(
            try_put(
                &h,
                json!({ "key": "co-khoa", "title": "password=Zz9Fake12345" }),
            ),
            422,
            "invalid_field:title",
        );
        assert_eq!(count(&h.store, "SELECT COUNT(*) FROM submissions"), 0);
        assert!(payload_dirs(h.dir.path()).is_empty());
    }

    #[test]
    fn a_knowledge_item_with_a_file_ref_is_not_returned_as_a_work_note_by_the_existing_queries() {
        let h = hub();
        put(
            &h,
            json!({ "key": "ref-file", "title": "Chuyện Report", "body": "về Report", "refs": { "files": ["src/Report.cs"], "features": ["M02F00720"], "tickets": [] } }),
        );
        work_note(
            &h,
            "sửa Report",
            json!({ "refs": { "files": ["src/Report.cs"], "symbols": [], "features": [], "tickets": [] },
            "sections": { "doing": "sửa Report", "done": "b", "decisions": "c", "abandoned": "d", "pointers": "e", "next": "f" } }),
        );
        let file = file_of(&h, "src/Report.cs", "his-server");
        assert_eq!(file.notes.len(), 1);
        let state = state_of(&h, "his-server");
        assert_eq!((state.notes.len(), state.unwritten.len()), (1, 0));
        let items = ask(
            &h,
            "Report src/Report.cs M02F00720 Chuyện",
            &[],
            "his-server",
        );
        // recall may return the item, as a knowledge item with its own key, never as a work note
        let as_knowledge: Vec<_> = items
            .iter()
            .filter(|i| i.title == "Chuyện Report")
            .map(|i| (i.kind, i.source.kind, i.key.clone()))
            .collect();
        assert_eq!(
            as_knowledge,
            [(
                SearchKind::Knowledge,
                SourceKind::Knowledge,
                "knowledge:his-server:ref-file".to_string()
            )]
        );
        for i in items.iter().filter(|x| x.kind == SearchKind::Note) {
            assert_eq!(i.source.kind, SourceKind::Note);
        }
    }

    #[test]
    fn empty_title_body_over_2000_characters_bad_key_bad_kind_and_unknown_repo_are_refused_and_nothing_is_written(
    ) {
        let h = hub();
        let bad: Vec<(Value, &str)> = vec![
            (json!({ "title": "" }), "invalid_field:title"),
            (json!({ "title": "   " }), "invalid_field:title"),
            (json!({ "title": "x".repeat(201) }), "invalid_field:title"),
            (json!({ "body": "" }), "invalid_field:body"),
            (json!({ "body": "x".repeat(2001) }), "invalid_field:body"),
            (json!({ "key": "Có-Hoa" }), "invalid_field:key"),
            (json!({ "key": "UPPER" }), "invalid_field:key"),
            (json!({ "key": "-bat-dau" }), "invalid_field:key"),
            (json!({ "key": "a".repeat(65) }), "invalid_field:key"),
            (json!({ "key": "" }), "invalid_field:key"),
            (json!({ "kind": "idea" }), "invalid_field:kind"),
            (json!({ "repo": "khong-ghi-danh" }), "invalid_field:repo"),
            (json!({ "agent": "Claude Code" }), "invalid_field:agent"),
            (json!({ "status": "superseded" }), "invalid_field:status"),
            (
                json!({ "refs": { "files": "a" } }),
                "invalid_field:refs.files",
            ),
            (
                json!({ "refs": { "files": (0..51).map(|i| format!("f{i}.cs")).collect::<Vec<_>>() } }),
                "invalid_field:refs.files",
            ),
            (json!({ "title": null }), "missing_field:title"),
            (json!({ "body": 5 }), "missing_field:body"),
            (json!({ "kind": null }), "missing_field:kind"),
        ];
        for (over, reason) in bad {
            expect_http(try_put(&h, over.clone()), 422, reason);
        }
        expect_http(
            try_put(&h, json!({ "project": "nope" })),
            404,
            "project_not_found",
        );
        for t in ["submissions", "knowledge", "note_refs"] {
            assert_eq!(
                count(&h.store, &format!("SELECT COUNT(*) FROM {t}")),
                0,
                "{t}"
            );
        }
        assert!(payload_dirs(h.dir.path()).is_empty());
    }

    #[test]
    fn a_title_and_a_body_at_the_limits_are_accepted_counted_in_code_points() {
        let h = hub();
        assert_eq!(
            put(
                &h,
                json!({ "key": "gioi-han", "title": "😀".repeat(200), "body": "ệ😀".repeat(1000) })
            )
            .version,
            1
        );
        assert_eq!(item(&h, "gioi-han").view.body, "ệ😀".repeat(1000));
        assert!(try_put(
            &h,
            json!({ "key": "qua-gioi-han", "body": "😀".repeat(2001) })
        )
        .unwrap_err()
        .to_string()
        .contains("invalid_field:body"));
    }

    #[test]
    fn refs_are_de_duplicated_empty_entries_dropped_and_secrets_removed() {
        let h = hub();
        let r = put(
            &h,
            json!({ "key": "refs", "refs": { "files": ["a.cs", "a.cs", "", "  ", "b.cs", "token=AbcDef123456789"], "features": [], "tickets": [] } }),
        );
        let sid = item(&h, &r.key).view.source.submission_id;
        let values = strings(
            &h.store,
            &format!("SELECT value FROM note_refs WHERE submission_id = {sid} ORDER BY value"),
        );
        assert_eq!(values, ["a.cs", "b.cs"]);
        assert_eq!(item(&h, "refs").view.refs.files, ["a.cs", "b.cs"]);
        assert_eq!(
            put(&h, json!({ "key": "no-refs", "refs": null })).version,
            1
        );
        let refs = item(&h, "no-refs").view.refs;
        assert!(refs.files.is_empty() && refs.features.is_empty() && refs.tickets.is_empty());
    }

    #[test]
    fn a_ba_user_cannot_write_knowledge() {
        let h = hub();
        let e = put_knowledge(&h.store, h.dir.path(), &h.ba, &input(json!({})), None).unwrap_err();
        assert_eq!(http_error(&e).0, 403);
        assert_eq!(count(&h.store, "SELECT COUNT(*) FROM knowledge"), 0);
        let admin = User {
            id: h.dev.id,
            name: "root".into(),
            role: Role::Admin,
        };
        assert!(
            put_knowledge(
                &h.store,
                h.dir.path(),
                &admin,
                &input(json!({ "key": "boi-admin" })),
                None
            )
            .unwrap()
            .created
        );
    }

    #[test]
    fn a_password_line_in_the_body_is_redacted_before_it_is_stored() {
        let h = hub();
        let secret = "Server=db;User Id=sa;Password=Abc12345;";
        let r = put(
            &h,
            json!({ "key": "bi-mat", "title": "Cấu hình", "body": format!("Dùng cấu hình\n{secret}\nxong phần này") }),
        );
        let body = item(&h, &r.key).view.body;
        assert!(!body.contains("Abc12345"));
        assert!(regex::Regex::new(r"\[ctxhub: redacted \w+\]")
            .unwrap()
            .is_match(&body));
        assert!(body.contains("Dùng cấu hình") && body.contains("xong phần này"));
        let titled = put(
            &h,
            json!({ "key": "tieu-de-bi-mat", "title": "Cấu hình\npassword=Zz9Fake12345" }),
        );
        let title = item(&h, &titled.key).view.title;
        assert!(
            regex::Regex::new(r"^Cấu hình\n\[ctxhub: redacted \w+\]$")
                .unwrap()
                .is_match(&title),
            "{title}"
        );
        let files: String = payload_dirs(h.dir.path())
            .iter()
            .map(|d| {
                std::fs::read_to_string(
                    h.dir
                        .path()
                        .join("submissions")
                        .join(d)
                        .join("knowledge.md"),
                )
                .unwrap()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!files.contains("Abc12345") && !files.contains("Zz9Fake12345"));
        let all = strings(&h.store, "SELECT title || body || refs_json FROM knowledge").join("");
        assert!(!all.contains("Abc12345"));
        let subs = strings(
            &h.store,
            "SELECT coalesce(summary, '') || coalesce(meta_json, '') FROM submissions",
        )
        .join("");
        assert!(!subs.contains("Zz9Fake12345"));
    }

    #[test]
    fn a_work_note_and_a_knowledge_item_keep_the_agent_that_wrote_them_old_notes_have_none() {
        let h = hub();
        let old = work_note(&h, "a", json!({}));
        let named = work_note(&h, "a", json!({ "session_id": "s2", "agent": "codex" }));
        let agent_of = |id: i64| -> Option<String> {
            h.store
                .read(|c| {
                    Ok(c.query_row(
                        "SELECT agent FROM work_notes WHERE submission_id = ?1",
                        [id],
                        |r| r.get(0),
                    )?)
                })
                .unwrap()
        };
        assert_eq!(agent_of(old), None);
        assert_eq!(agent_of(named).as_deref(), Some("codex"));
        for bad in ["Có Hoa", "-x"] {
            let n = json!({ "project": "his", "repo": "his-server", "branch": "main", "commit": "c1", "session_id": "s1", "auto": false, "dirty": false,
                "refs": {}, "agent": bad, "sections": { "doing": "a", "done": "b", "decisions": "c", "abandoned": "d", "pointers": "e", "next": "f" } });
            assert!(ingest_work_note(&h.store, h.dir.path(), &h.dev, &n)
                .unwrap_err()
                .to_string()
                .contains("invalid_field:agent"));
        }
        assert_eq!(
            put(&h, json!({ "key": "a1", "agent": "antigravity" })).version,
            1
        );
        let a1 = item(&h, "a1");
        assert_eq!(a1.view.agent.as_deref(), Some("antigravity"));
        assert_eq!(a1.versions[0].agent.as_deref(), Some("antigravity"));
        put(&h, json!({ "key": "a2" }));
        assert!(serde_json::to_value(item(&h, "a2").view)
            .unwrap()
            .get("agent")
            .is_none());
    }
}

// Moved to Task 3 (tests/migrate.rs): "schema: an existing database gets the knowledge table without losing data" (a Bun file with no
// knowledge table is opened by the migration, not by Store::open).
// Moved to Task 15 (tool layer): "hub_submit kind knowledge" (stores an item and tools/list has 15 tools; reports key_exists and logs
// the size of a knowledge payload), "the logged arguments of a hub_note call hold none of the section text" (the size-only log is
// toollog::logged_args, tested in log_scrub.rs).

mod reading_knowledge {
    use super::*;

    #[test]
    fn state_lists_at_most_five_active_items_repo_items_before_project_items_newest_first() {
        let h = hub();
        for (i, key) in ["r1", "r2", "r3", "r4"].iter().enumerate() {
            put(
                &h,
                json!({ "key": key, "title": format!("Mục repo {key}") }),
            );
            age(&h, key, &format!("2026-10-0{}T00:00:00.000Z", i + 1));
        }
        for (i, key) in ["p1", "p2", "p3"].iter().enumerate() {
            put(
                &h,
                json!({ "key": key, "repo": null, "title": format!("Mục project {key}") }),
            );
            age(&h, key, &format!("2026-10-1{i}T00:00:00.000Z"));
        }
        let lines = state_of(&h, "his-server").knowledge;
        assert_eq!(
            lines.iter().map(|l| l.key.as_str()).collect::<Vec<_>>(),
            ["r4", "r3", "r2", "r1", "p3"]
        );
        let sorted_keys = |v: &Value| {
            let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
            k.sort();
            k
        };
        let first = serde_json::to_value(&lines[0]).unwrap();
        assert_eq!(
            sorted_keys(&first),
            ["key", "kind", "repo", "source", "title", "updated_at"]
        );
        assert_eq!(
            (
                first["kind"].as_str(),
                first["title"].as_str(),
                first["repo"].as_str()
            ),
            (Some("decision"), Some("Mục repo r4"), Some("his-server"))
        );
        assert_eq!(
            (
                first["source"]["file"].as_str(),
                first["source"]["kind"].as_str(),
                first["source"]["repo"].as_str()
            ),
            (Some("r4"), Some("knowledge"), Some("his-server"))
        );
        let last = serde_json::to_value(&lines[4]).unwrap();
        assert_eq!(
            sorted_keys(&last),
            ["key", "kind", "source", "title", "updated_at"]
        );
        assert_eq!(
            (
                last["source"]["kind"].as_str(),
                last["source"]["file"].as_str()
            ),
            (Some("knowledge"), Some("p3"))
        );
        assert!(last["source"].get("repo").is_none());
        assert!(!serde_json::to_string(&lines)
            .unwrap()
            .contains("Báo cáo đọc từ bản sao"));
    }

    #[test]
    fn an_item_rewritten_five_times_is_one_line_with_its_current_title_and_200_items_still_give_five_lines(
    ) {
        let h = hub();
        for i in 1..=5 {
            put(
                &h,
                json!({ "key": "viet-lai", "title": format!("Bản số {i}") }),
            );
        }
        let lines = state_of(&h, "his-server").knowledge;
        assert_eq!(
            lines
                .iter()
                .map(|l| (l.key.as_str(), l.title.as_str()))
                .collect::<Vec<_>>(),
            [("viet-lai", "Bản số 5")]
        );
        for i in 0..200 {
            put(
                &h,
                json!({ "key": format!("pj-{i}"), "repo": null, "title": format!("Mục project số {i}") }),
            );
        }
        assert_eq!(state_of(&h, "his-server").knowledge.len(), 5);
    }

    #[test]
    fn items_of_another_repo_of_the_same_project_are_not_in_this_repos_state_project_items_are() {
        let h = hub();
        put(
            &h,
            json!({ "key": "cua-server", "title": "Mục của server" }),
        );
        put(
            &h,
            json!({ "key": "cua-web", "repo": "his-web", "title": "Mục của web" }),
        );
        put(
            &h,
            json!({ "key": "chung", "repo": null, "title": "Mục chung" }),
        );
        let sorted = |repo: &str| {
            let mut k: Vec<String> = state_of(&h, repo)
                .knowledge
                .iter()
                .map(|l| l.key.clone())
                .collect();
            k.sort();
            k
        };
        assert_eq!(sorted("his-server"), ["chung", "cua-server"]);
        assert_eq!(sorted("his-web"), ["chung", "cua-web"]);
        assert!(keys(&ask(&h, "Mục của web", &[], "his-server")).is_empty());
    }

    #[test]
    fn superseded_and_retired_items_are_not_in_state_file_or_recall() {
        let h = hub();
        let refs = json!({ "files": ["src/Report.cs"], "features": [], "tickets": ["HIS-9"] });
        put(
            &h,
            json!({ "key": "x", "title": "Dùng ElasticSearch tìm kiếm", "body": "ElasticSearch tìm kiếm toàn văn", "refs": refs }),
        );
        put(
            &h,
            json!({ "key": "z", "title": "Quy ước Redis bộ nhớ đệm", "body": "Redis bộ nhớ đệm phiên", "refs": refs }),
        );
        put(
            &h,
            json!({ "key": "y", "title": "Dùng Lucene thay thế", "body": "Lucene tìm kiếm thay thế", "refs": refs, "supersedes": "x" }),
        );
        put(
            &h,
            json!({ "key": "z", "status": "retired", "title": "Quy ước Redis bộ nhớ đệm", "body": "Redis bộ nhớ đệm phiên", "refs": refs }),
        );
        assert_eq!(
            state_of(&h, "his-server")
                .knowledge
                .iter()
                .map(|l| l.key.as_str())
                .collect::<Vec<_>>(),
            ["y"]
        );
        let file = file_of(&h, "src/Report.cs", "his-server");
        assert_eq!(
            file.knowledge
                .iter()
                .map(|l| l.line.key.as_str())
                .collect::<Vec<_>>(),
            ["y"]
        );
        assert_eq!(
            keys(&ask(&h, "HIS-9", &[], "his-server")),
            ["knowledge:his-server:y"]
        );
        assert!(!ask(&h, "ElasticSearch tìm kiếm", &[], "his-server")
            .iter()
            .any(|i| i.title == "Dùng ElasticSearch tìm kiếm"));
        assert!(ask(&h, "Redis bộ nhớ đệm", &[], "his-server").is_empty());
    }

    #[test]
    fn file_view_lists_the_items_that_reference_the_file_with_the_first_line_of_the_body() {
        let h = hub();
        put(
            &h,
            json!({ "key": "a", "kind": "convention", "title": "Quy ước báo cáo", "body": "Dòng đầu tiên\n\nDòng hai", "refs": { "files": ["src/Report.cs", "src/Báo cáo/Tệp 1.cs"] } }),
        );
        put(
            &h,
            json!({ "key": "b", "repo": null, "title": "Mục chung", "body": "Chung cho mọi repo", "refs": { "files": ["src/Report.cs"] } }),
        );
        put(
            &h,
            json!({ "key": "c", "title": "Mục khác", "body": "Về file khác", "refs": { "files": ["src/Other.cs"] } }),
        );
        put(
            &h,
            json!({ "key": "d", "repo": "his-web", "title": "Mục của repo kia", "body": "x", "refs": { "files": ["src/Report.cs"] } }),
        );
        let items = file_of(&h, "src/Report.cs", "his-server").knowledge;
        let mut ks: Vec<&str> = items.iter().map(|i| i.line.key.as_str()).collect();
        ks.sort();
        assert_eq!(ks, ["a", "b"]);
        let a = items.iter().find(|i| i.line.key == "a").unwrap();
        assert_eq!(
            (
                a.line.kind.as_str(),
                a.line.title.as_str(),
                a.first_line.as_str(),
                a.line.repo.as_deref()
            ),
            (
                "convention",
                "Quy ước báo cáo",
                "Dòng đầu tiên",
                Some("his-server")
            )
        );
        assert_eq!(
            (
                a.line.source.file.as_str(),
                a.line.source.kind,
                a.line.source.repo.as_deref()
            ),
            ("a", SourceKind::Knowledge, Some("his-server"))
        );
        assert!(regex::Regex::new(r"^\d{4}-\d{2}-\d{2}T")
            .unwrap()
            .is_match(&a.line.updated_at));
        assert_eq!(
            file_of(&h, "src/Báo cáo/Tệp 1.cs", "his-server")
                .knowledge
                .iter()
                .map(|i| i.line.key.as_str())
                .collect::<Vec<_>>(),
            ["a"]
        );
        // a file only an item names is still a file the hub knows something about
        assert_eq!(
            file_of(&h, "src/Other.cs", "his-server").knowledge[0]
                .line
                .key,
            "c"
        );
        let none = h
            .store
            .read(|c| file_history(c, "his", "his-server", "src/Nothing.cs"))
            .unwrap();
        assert_eq!(none.reason(), Some("no_match"));
    }

    #[test]
    fn recall_puts_a_matching_knowledge_item_before_a_matching_note_and_honours_exclude() {
        let h = hub();
        work_note(&h, "Đang xem báo cáo PostgreSQL bản sao đọc", json!({}));
        put(&h, json!({ "key": "dung-postgres" }));
        let prompt = "báo cáo đọc từ bản sao PostgreSQL";
        let items = ask(&h, prompt, &[], "his-server");
        assert_eq!(
            items.iter().map(|i| i.kind).collect::<Vec<_>>(),
            [SearchKind::Knowledge, SearchKind::Note]
        );
        assert_eq!(items[0].key, "knowledge:his-server:dung-postgres");
        assert_eq!(items[0].title, "Dùng PostgreSQL cho báo cáo");
        assert_eq!(
            items[0].body.as_deref(),
            Some("Báo cáo đọc từ bản sao PostgreSQL.")
        );
        assert_eq!(
            (items[0].source.kind, items[0].source.file.as_str()),
            (SourceKind::Knowledge, "dung-postgres")
        );
        assert_ne!(items[0].key, items[1].key);
        let after = ask(&h, prompt, &[&items[0].key], "his-server");
        assert_eq!(
            after.iter().map(|i| i.kind).collect::<Vec<_>>(),
            [SearchKind::Note]
        );
        assert!(ask(&h, prompt, &[&items[0].key, &items[1].key], "his-server").is_empty());
        // the same item matched by an identifier, a ticket here, keeps the same key
        assert_eq!(
            keys(&ask(&h, "HIS-12", &[], "his-server")),
            [items[0].key.clone()]
        );
    }

    #[test]
    fn a_recalled_knowledge_item_carries_its_file_refs_and_updated_at() {
        let h = hub();
        put(
            &h,
            json!({ "key": "co-file", "title": "Quy ước báo cáo PostgreSQL", "body": "báo cáo PostgreSQL bản sao", "refs": { "files": ["src/Report.cs", "src/A.cs"] } }),
        );
        put(
            &h,
            json!({ "key": "khong-file", "repo": null, "title": "Mục chung PostgreSQL báo cáo", "body": "báo cáo PostgreSQL chung", "refs": { "files": [], "features": [], "tickets": [] } }),
        );
        let items = ask(&h, "báo cáo PostgreSQL bản sao", &[], "his-server");
        let with_files = items
            .iter()
            .find(|i| i.key == "knowledge:his-server:co-file")
            .unwrap();
        assert_eq!(
            with_files.refs.as_ref().unwrap().files,
            ["src/Report.cs", "src/A.cs"]
        );
        assert_eq!(
            with_files.updated_at,
            Some(
                file_of(&h, "src/Report.cs", "his-server").knowledge[0]
                    .line
                    .updated_at
                    .clone()
            )
        );
        let no_files = items
            .iter()
            .find(|i| i.key == "knowledge::khong-file")
            .unwrap();
        assert!(no_files.refs.as_ref().unwrap().files.is_empty());
        assert!(regex::Regex::new(r"^\d{4}-\d{2}-\d{2}T")
            .unwrap()
            .is_match(no_files.updated_at.as_deref().unwrap()));
    }

    #[test]
    fn recall_keeps_three_items_in_total_and_the_knowledge_ones_first() {
        let h = hub();
        for n in [1, 2] {
            put(
                &h,
                json!({ "key": format!("k{n}"), "title": format!("Cấu hình báo cáo {n}"), "body": "cấu hình báo cáo PostgreSQL" }),
            );
        }
        for n in [1, 2, 3] {
            work_note(
                &h,
                &format!("cấu hình báo cáo PostgreSQL {n}"),
                json!({ "session_id": format!("s{n}") }),
            );
        }
        let kinds: Vec<SearchKind> = ask(&h, "cấu hình báo cáo PostgreSQL", &[], "his-server")
            .iter()
            .map(|i| i.kind)
            .collect();
        assert_eq!(
            kinds,
            [
                SearchKind::Knowledge,
                SearchKind::Knowledge,
                SearchKind::Note
            ]
        );
    }

    #[test]
    fn a_prompt_that_matches_nothing_clearly_returns_no_knowledge_item() {
        let h = hub();
        put(&h, json!({ "key": "dung-postgres" }));
        assert!(ask(&h, "chào anh giúp em sửa lỗi", &[], "his-server").is_empty());
        assert!(ask(&h, "PostgreSQL", &[], "his-server").is_empty()); // one meaningful word is not a clear match
        assert!(ask(&h, "", &[], "his-server").is_empty());
        for prompt in [
            "\"báo cáo\" * : ( PostgreSQL".to_string(),
            format!("báo cáo {}", "đọc ".repeat(5000)),
            "báo AND cáo OR NEAR(x)".to_string(),
        ] {
            ask(&h, &prompt, &[], "his-server");
        }
        let kinds: Vec<SearchKind> = ask(&h, "\"báo cáo\" * : ( PostgreSQL", &[], "his-server")
            .iter()
            .map(|i| i.kind)
            .collect();
        assert_eq!(kinds, [SearchKind::Knowledge]);
    }

    #[test]
    fn a_code_named_only_by_another_repos_knowledge_item_does_not_relax_the_match_rule() {
        let h = hub();
        put(
            &h,
            json!({ "key": "web-only", "repo": "his-web", "title": "Mục của web", "body": "nội dung riêng", "refs": { "tickets": ["HIS-77"], "features": [], "files": [] } }),
        );
        put(&h, json!({ "key": "dung-postgres" }));
        // HIS-77 is no identifier for his-server, so the word rule still applies and finds the PostgreSQL item
        assert_eq!(
            keys(&ask(
                &h,
                "HIS-77 báo cáo đọc từ bản sao PostgreSQL",
                &[],
                "his-server"
            )),
            ["knowledge:his-server:dung-postgres"]
        );
        assert_eq!(
            keys(&ask(&h, "HIS-77", &[], "his-web")),
            ["knowledge:his-web:web-only"]
        );
        assert!(ask(&h, "HIS-77", &[], "his-server").is_empty());
    }

    #[test]
    fn a_retired_replaced_or_older_version_that_names_a_code_does_not_make_the_prompt_name_it() {
        let h = hub();
        put(&h, json!({ "key": "dung-postgres" }));
        put(
            &h,
            json!({ "key": "da-nghi", "title": "Mục đã nghỉ", "body": "nội dung nghỉ", "refs": { "tickets": ["HIS-88"] } }),
        );
        put(
            &h,
            json!({ "key": "da-nghi", "status": "retired", "title": "Mục đã nghỉ", "body": "nội dung nghỉ", "refs": { "tickets": ["HIS-88"] } }),
        );
        put(
            &h,
            json!({ "key": "ban-cu", "title": "Bản cũ", "body": "nội dung cũ", "refs": { "tickets": ["HIS-89"] } }),
        );
        put(
            &h,
            json!({ "key": "ban-cu", "title": "Bản cũ", "body": "nội dung cũ", "refs": { "tickets": [] } }),
        );
        let words = "báo cáo đọc từ bản sao PostgreSQL";
        assert_eq!(
            keys(&ask(&h, &format!("HIS-88 {words}"), &[], "his-server")),
            ["knowledge:his-server:dung-postgres"]
        );
        assert_eq!(
            keys(&ask(&h, &format!("HIS-89 {words}"), &[], "his-server")),
            ["knowledge:his-server:dung-postgres"]
        );
        // the other direction: an active newest version that names the code makes it an identifier
        put(
            &h,
            json!({ "key": "dang-dung", "title": "Mục đang dùng", "body": "nội dung đang dùng", "refs": { "tickets": ["HIS-90"] } }),
        );
        assert_eq!(
            keys(&ask(&h, &format!("HIS-90 {words}"), &[], "his-server")),
            ["knowledge:his-server:dang-dung"]
        );
    }

    #[test]
    fn an_item_stored_before_search_chunks_existed_is_backfilled_when_the_database_is_opened_once()
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.sqlite");
        let first = Store::open(&path).unwrap();
        first.write(|c| Ok(c.execute("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')", []).map(|_| ())?)).unwrap();
        let user = new_user(&first, "dev1", Role::Dev);
        enroll(&first, &user, "his", "his-server");
        let data = tempfile::tempdir().unwrap();
        let body = input(json!({ "key": "dung-postgres" }));
        put_knowledge(&first, data.path(), &user, &body, None).unwrap();
        put_knowledge(&first, data.path(), &user, &body, None).unwrap(); // a second version: still one chunk
        first
            .write(|c| {
                c.execute("DELETE FROM chunk_fts WHERE rowid IN (SELECT id FROM chunk WHERE origin = 'knowledge')", [])?;
                c.execute("DELETE FROM chunk WHERE origin = 'knowledge'", [])?;
                Ok(())
            })
            .unwrap();
        drop(first);

        let chunks = |s: &Store| count(s, "SELECT COUNT(*) FROM chunk WHERE origin = 'knowledge'");
        let again = Store::open(&path).unwrap();
        assert_eq!(chunks(&again), 1);
        let hits = again
            .read(|c| {
                search(
                    c,
                    "PostgreSQL",
                    &SearchOptions {
                        project: Some("his"),
                        ..SearchOptions::default()
                    },
                )
            })
            .unwrap()
            .found()
            .unwrap();
        assert_eq!(
            hits.iter().map(|h| h.kind).collect::<Vec<_>>(),
            [SearchKind::Knowledge]
        );
        let items = again
            .read(|c| {
                recall(
                    c,
                    &RecallQuery {
                        project: "his",
                        repo: "his-server",
                        prompt: "báo cáo đọc từ bản sao PostgreSQL",
                        exclude: &[],
                    },
                )
            })
            .unwrap();
        assert_eq!(
            items.iter().map(|i| i.kind).collect::<Vec<_>>(),
            [SearchKind::Knowledge]
        );
        drop(again);
        let third = Store::open(&path).unwrap();
        assert_eq!(chunks(&third), 1);
        assert_eq!(count(&third, "SELECT COUNT(*) FROM chunk_fts"), 1);
    }

    #[test]
    fn the_backfill_check_looks_chunks_up_through_an_index_and_adds_nothing_on_a_hub_that_is_up_to_date(
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("many.sqlite");
        let big = Store::open(&path).unwrap();
        big.write(|c| {
            Ok(c.execute(
                "INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')",
                [],
            )
            .map(|_| ())?)
        })
        .unwrap();
        let user = new_user(&big, "dev1", Role::Dev);
        big.write(|c| {
            let tx = c.transaction()?;
            {
                let mut add = tx.prepare("INSERT INTO chunk(submission_id, rsk, file, heading, text, origin) VALUES (NULL, '1|f|', 'f', 'h', 't', 'document')")?;
                for _ in 0..20000 {
                    add.execute([])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .unwrap();
        let data = tempfile::tempdir().unwrap();
        for i in 0..300 {
            put_knowledge(&big, data.path(), &user, &json!({ "project": "his", "key": format!("k{i}"), "kind": "fact", "title": format!("Mục {i}"), "body": "nội dung" }), None).unwrap();
        }
        drop(big);

        let reopened = Store::open(&path).unwrap();
        let plan: String = reopened
            .read(|c| {
                let mut q = c.prepare(&format!("EXPLAIN QUERY PLAN {KNOWLEDGE_GAP_SQL}"))?;
                let rows = q
                    .query_map(
                        rusqlite::params![None::<i64>, None::<String>, None::<String>],
                        |r| r.get::<_, String>(3),
                    )?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows.join("\n"))
            })
            .unwrap();
        assert!(
            !regex::Regex::new(r"SCAN c\b|SCAN chunk\b")
                .unwrap()
                .is_match(&plan),
            "{plan}"
        );
        assert!(plan.contains("idx_chunk_knowledge"), "{plan}");
        let gap: i64 = count(
            &reopened,
            &format!("SELECT count(*) FROM ({KNOWLEDGE_GAP_SQL})")
                .replace("?1", "NULL")
                .replace("?2", "NULL")
                .replace("?3", "NULL"),
        );
        assert_eq!(gap, 0);
        let before = count(&reopened, "SELECT COUNT(*) FROM chunk");
        reopened
            .write(|c| ensure_knowledge_chunks(c, None))
            .unwrap();
        assert_eq!(count(&reopened, "SELECT COUNT(*) FROM chunk"), before);
    }

    #[test]
    fn deleting_the_newest_version_leaves_the_previous_one_current_and_searchable() {
        let h = hub();
        put(
            &h,
            json!({ "key": "k", "title": "Bản một", "body": "nội dung zebra" }),
        );
        put(
            &h,
            json!({ "key": "k", "title": "Bản hai", "body": "nội dung hươu" }),
        );
        let newest = item(&h, "k").view.source.submission_id;
        delete_submission(&h.store, h.dir.path(), newest).unwrap();
        let k = item(&h, "k").view;
        assert_eq!((k.version, k.title.as_str()), (1, "Bản một"));
        let zebra = search_hits(&h, "zebra", vec![]).found().unwrap();
        assert_eq!(
            zebra
                .iter()
                .map(|x| x.source.file.as_str())
                .collect::<Vec<_>>(),
            ["k"]
        );
        assert_eq!(search_hits(&h, "hươu", vec![]).reason(), Some("no_match"));
        assert_eq!(
            count(
                &h.store,
                "SELECT COUNT(*) FROM chunk WHERE origin = 'knowledge'"
            ),
            1
        );
        assert_eq!(count(&h.store, "SELECT COUNT(*) FROM chunk_fts"), 1);
        // deleting an older version changes nothing
        put(
            &h,
            json!({ "key": "k", "title": "Bản ba", "body": "nội dung sói" }),
        );
        assert_eq!(item(&h, "k").versions.len(), 2);
        let v1 = count(
            &h.store,
            "SELECT submission_id FROM knowledge WHERE key = 'k' AND version = 1",
        );
        delete_submission(&h.store, h.dir.path(), v1).unwrap();
        assert_eq!(
            count(
                &h.store,
                "SELECT COUNT(*) FROM chunk WHERE origin = 'knowledge'"
            ),
            1
        );
    }

    /// The migration of a Bun hub copies the knowledge chunks without a submission; the item is still found by its scope and key.
    /// A migrated chunk has no submission, so search and recall (which join on it) cannot return it: the backfill replaces it.
    #[test]
    fn a_migrated_knowledge_chunk_without_a_submission_is_searchable_after_the_backfill() {
        let h = hub();
        put(
            &h,
            json!({ "key": "k", "title": "Bản một", "body": "nội dung zebra báo cáo" }),
        );
        h.store
            .write(|c| {
                Ok(c.execute(
                    "UPDATE chunk SET submission_id = NULL WHERE origin = 'knowledge'",
                    [],
                )
                .map(|_| ())?)
            })
            .unwrap();
        assert_eq!(search_hits(&h, "zebra", vec![]).reason(), Some("no_match"));
        h.store.write(|c| ensure_knowledge_chunks(c, None)).unwrap();
        assert_eq!(search_hits(&h, "zebra", vec![]).found().unwrap().len(), 1);
        assert_eq!(
            count(
                &h.store,
                "SELECT COUNT(*) FROM chunk WHERE origin = 'knowledge'"
            ),
            1
        );
        assert_eq!(count(&h.store, "SELECT COUNT(*) FROM chunk_fts"), 1);
        assert_eq!(
            keys(&ask(&h, "nội dung zebra báo cáo", &[], "his-server")),
            ["knowledge:his-server:k"]
        );
    }

    #[test]
    fn a_migrated_knowledge_chunk_without_a_submission_is_replaced_not_duplicated() {
        let h = hub();
        put(
            &h,
            json!({ "key": "k", "title": "Bản một", "body": "nội dung zebra" }),
        );
        h.store
            .write(|c| {
                Ok(c.execute(
                    "UPDATE chunk SET submission_id = NULL WHERE origin = 'knowledge'",
                    [],
                )
                .map(|_| ())?)
            })
            .unwrap();
        h.store.write(|c| ensure_knowledge_chunks(c, None)).unwrap();
        assert_eq!(
            count(
                &h.store,
                "SELECT COUNT(*) FROM chunk WHERE origin = 'knowledge'"
            ),
            1
        );
        put(
            &h,
            json!({ "key": "k", "title": "Bản hai", "body": "nội dung hươu" }),
        );
        assert_eq!(
            count(
                &h.store,
                "SELECT COUNT(*) FROM chunk WHERE origin = 'knowledge'"
            ),
            1
        );
        assert_eq!(count(&h.store, "SELECT COUNT(*) FROM chunk_fts"), 1);
        assert_eq!(search_hits(&h, "zebra", vec![]).reason(), Some("no_match"));
        let v2 = item(&h, "k").view.source.submission_id;
        delete_submission(&h.store, h.dir.path(), v2).unwrap();
        assert_eq!(search_hits(&h, "zebra", vec![]).found().unwrap().len(), 1);
        assert_eq!(
            count(
                &h.store,
                "SELECT COUNT(*) FROM chunk WHERE origin = 'knowledge'"
            ),
            1
        );
    }

    #[test]
    fn a_prompt_typed_without_diacritics_with_d_for_đ_still_finds_an_item() {
        let h = hub();
        put(
            &h,
            json!({ "key": "dinh-dang", "title": "Định dạng ngày", "body": "Ngày hiển thị theo định dạng dd/MM/yyyy" }),
        );
        assert_eq!(
            keys(&ask(&h, "dinh dang ngay", &[], "his-server")),
            ["knowledge:his-server:dinh-dang"]
        );
    }
}

// The tests "through the MCP tools" of the TS file, on the store functions behind each tool.
mod through_the_store_functions_behind_the_mcp_tools {
    use super::*;

    #[test]
    fn hub_search_finds_a_superseded_item_and_labels_it() {
        let h = hub();
        put(
            &h,
            json!({ "key": "cu", "title": "Dùng ElasticSearch", "body": "Tìm kiếm toàn văn bằng ElasticSearch" }),
        );
        put(
            &h,
            json!({ "key": "moi", "title": "Dùng Lucene", "body": "Tìm kiếm bằng Lucene", "supersedes": "cu" }),
        );
        put(
            &h,
            json!({ "key": "nghi", "title": "Dùng Solr", "body": "Tìm kiếm bằng Solr", "status": "retired" }),
        );
        let hits = search_hits(&h, "tìm kiếm", vec![SearchKind::Knowledge])
            .found()
            .unwrap();
        let mut by_key: Vec<(String, Value)> = hits
            .iter()
            .map(|x| {
                (
                    decode_ref(with_ref(x)["ref"].as_str().unwrap())
                        .unwrap()
                        .file,
                    with_ref(x),
                )
            })
            .collect();
        by_key.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            by_key.iter().map(|k| k.0.as_str()).collect::<Vec<_>>(),
            ["cu", "moi", "nghi"]
        );
        let cu = &by_key[0].1;
        assert_eq!(
            (
                cu["kind"].as_str(),
                cu["title"].as_str(),
                cu["status"].as_str(),
                cu["at"].as_str()
            ),
            (
                Some("knowledge"),
                Some("Dùng ElasticSearch"),
                Some("superseded"),
                Some("knowledge:cu")
            )
        );
        assert_eq!(by_key[2].1["status"], "retired");
        assert_eq!(by_key[1].1["status"], "active");
        let all = search_hits(&h, "ElasticSearch", vec![]).found().unwrap();
        assert_eq!(
            all.iter().map(|x| x.kind).collect::<Vec<_>>(),
            [SearchKind::Knowledge]
        );
    }

    #[test]
    fn hub_get_returns_the_body_and_both_versions() {
        let h = hub();
        put(
            &h,
            json!({ "key": "k", "title": "Bản một", "body": "nội dung một zebra" }),
        );
        put(
            &h,
            json!({ "key": "k", "title": "Bản hai", "body": "nội dung hai", "agent": "codex" }),
        );
        let hit = search_hits(&h, "hai", vec![SearchKind::Knowledge])
            .found()
            .unwrap()
            .remove(0);
        let got = h
            .store
            .read(|c| {
                get_source(
                    c,
                    h.dir.path(),
                    &decode_ref(&encode_ref(&hit.source)).unwrap(),
                )
            })
            .unwrap()
            .found()
            .unwrap();
        assert!(got.text.contains("nội dung hai"));
        assert!(got.meta.current);
        let versions = got.versions.unwrap();
        assert_eq!(
            versions
                .iter()
                .map(|v| (
                    v.version,
                    v.title.as_str(),
                    v.body.as_str(),
                    v.agent.as_deref()
                ))
                .collect::<Vec<_>>(),
            [
                (1, "Bản một", "nội dung một zebra", None),
                (2, "Bản hai", "nội dung hai", Some("codex"))
            ]
        );
        // the source of the older version still opens the item, and says it is no longer the newest
        let mut older = hit.source.clone();
        older.submission_id -= 1;
        let got = h
            .store
            .read(|c| get_source(c, h.dir.path(), &older))
            .unwrap()
            .found()
            .unwrap();
        assert!(got.text.contains("nội dung hai"));
        assert!(!got.meta.current);
        let mut missing = hit.source.clone();
        missing.file = "khong-co".into();
        assert_eq!(
            h.store
                .read(|c| get_source(c, h.dir.path(), &missing))
                .unwrap()
                .reason(),
            Some("no_match")
        );
    }

    #[test]
    fn a_new_version_replaces_the_searchable_text_of_the_old_one() {
        let h = hub();
        put(
            &h,
            json!({ "key": "k", "title": "Bản một", "body": "nội dung zebra" }),
        );
        assert_eq!(search_hits(&h, "zebra", vec![]).found().unwrap().len(), 1);
        put(
            &h,
            json!({ "key": "k", "title": "Bản hai", "body": "nội dung hươu" }),
        );
        assert_eq!(search_hits(&h, "zebra", vec![]).reason(), Some("no_match"));
        assert_eq!(search_hits(&h, "hươu", vec![]).found().unwrap().len(), 1);
        assert_eq!(
            count(
                &h.store,
                "SELECT COUNT(*) FROM chunk WHERE origin = 'knowledge'"
            ),
            1
        );
        assert_eq!(count(&h.store, "SELECT COUNT(*) FROM chunk_fts"), 1);
    }

    #[test]
    fn the_timeline_lists_a_knowledge_submission_with_a_source_get_source_opens() {
        let h = hub();
        put(
            &h,
            json!({ "key": "k", "title": "Bản một", "body": "nội dung một" }),
        );
        put(
            &h,
            json!({ "key": "k", "title": "Bản hai", "body": "nội dung hai" }),
        );
        let t = h
            .store
            .read(|c| timeline(c, "his", &TimelineFilter::default()))
            .unwrap()
            .found()
            .unwrap();
        let items: Vec<_> = t
            .submissions
            .iter()
            .filter(|s| s.kind == "knowledge")
            .collect();
        assert_eq!(items.len(), 2);
        for s in &items {
            assert_eq!(
                (
                    s.source.kind,
                    s.source.file.as_str(),
                    s.source.repo.as_deref()
                ),
                (SourceKind::Knowledge, "k", Some("his-server"))
            );
        }
        assert_eq!(
            items.iter().map(|s| s.summary.as_str()).collect::<Vec<_>>(),
            ["Bản hai", "Bản một"]
        );
        let got = h
            .store
            .read(|c| get_source(c, h.dir.path(), &items[0].source))
            .unwrap()
            .found()
            .unwrap();
        assert!(got.text.contains("nội dung hai"));
        assert_eq!(got.versions.unwrap().len(), 2);
    }

    #[test]
    fn hub_state_and_hub_file_return_knowledge() {
        let h = hub();
        put(
            &h,
            json!({ "key": "k", "title": "Bản một", "body": "dòng đầu\ndòng sau", "refs": { "files": ["src/A.cs"] } }),
        );
        assert_eq!(
            state_of(&h, "his-server")
                .knowledge
                .iter()
                .map(|l| l.key.as_str())
                .collect::<Vec<_>>(),
            ["k"]
        );
        let file = file_of(&h, "src/A.cs", "his-server");
        assert_eq!(
            (
                file.knowledge[0].line.key.as_str(),
                file.knowledge[0].first_line.as_str()
            ),
            ("k", "dòng đầu")
        );
    }
}
