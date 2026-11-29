//! Port of tests/server-candidates.test.ts. Cases through hub_submit / hub_file / hub_state (from_candidate, "tránh:" labels), the admin CLI
//! and the Bun-file migration of the knowledge table belong to Tasks 15 and 3; the store functions behind them are checked here.
mod common;

use common::{http_error, merge, new_user, store_with_projects};
use ctxhub_store::auth::{Role, User};
use ctxhub_store::candidates::{
    accept_candidate, detect_reversal, list_candidates, reject_candidate, AcceptExtra,
};
use ctxhub_store::knowledge::{get_knowledge, put_knowledge};
use ctxhub_store::queries::history::iso_of;
use ctxhub_store::queries::memory::file_history;
use ctxhub_store::sessions::{ingest_records, now_ms};
use ctxhub_store::Store;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicI64, Ordering};

static SEQ: AtomicI64 = AtomicI64::new(0);

fn rec(over: Value) -> Value {
    merge(
        json!({ "seq": SEQ.fetch_add(1, Ordering::SeqCst) + 1, "kind": "user", "label": "human", "at": iso_of(now_ms()) }),
        over,
    )
}

struct Hub {
    store: Store,
    dir: tempfile::TempDir,
    dev: User,
    ba: User,
}

fn setup() -> Hub {
    let store = store_with_projects(&[(1, "syn")]);
    let dev = new_user(&store, "dev1", Role::Dev);
    let ba = new_user(&store, "ba1", Role::Ba);
    Hub {
        store,
        dir: tempfile::tempdir().unwrap(),
        dev,
        ba,
    }
}

fn put(h: &Hub, records: Vec<Value>) {
    put_in(h, records, "s-1");
}

fn put_in(h: &Hub, records: Vec<Value>, session: &str) {
    let body = json!({ "agent": "claude-code", "session": session, "project": "syn", "repo": "synthetic", "branch": "main", "head": "aaa", "records": records });
    ingest_records(&h.store, &h.dev, &body, now_ms()).unwrap();
}

fn list(h: &Hub, state: Option<&str>) -> Vec<ctxhub_store::candidates::Candidate> {
    h.store.read(|c| list_candidates(c, 1, state)).unwrap()
}

fn accept(
    h: &Hub,
    user: &User,
    project: &str,
    id: i64,
    kind: &str,
    title: &str,
) -> anyhow::Result<String> {
    accept_candidate(
        &h.store,
        h.dir.path(),
        user,
        project,
        id,
        kind,
        title,
        &AcceptExtra::default(),
    )
}

fn status_of(r: &anyhow::Result<impl std::fmt::Debug>) -> u16 {
    http_error(r.as_ref().unwrap_err()).0
}

#[test]
fn đã_revert_cách_cache_theo_file_becomes_a_pending_candidate_with_the_last_command_as_evidence() {
    let h = setup();
    put(
        &h,
        vec![
            rec(
                json!({ "kind": "edit", "label": "tool", "file": "src/Cache.cs", "line": 1, "end_line": 9 }),
            ),
            rec(
                json!({ "kind": "command", "label": "tool", "text": "bun test tests/cache.test.ts", "exit_code": 1 }),
            ),
            rec(
                json!({ "kind": "conclusion", "label": "agent", "text": "Tôi đã revert cách cache theo file vì test đỏ." }),
            ),
        ],
    );
    let c = &list(&h, Some("pending"))[0];
    assert!(c.text.contains("đã revert cách cache theo file"));
    let cmd = c.evidence.command.as_ref().unwrap();
    assert_eq!(
        (cmd.text.as_str(), cmd.exit_code),
        ("bun test tests/cache.test.ts", Some(1))
    );
    assert_eq!(c.evidence.files, ["src/Cache.cs"]);
    assert_eq!(c.state, "pending");
}

#[test]
fn failed_or_lỗi_alone_is_not_a_candidate() {
    let h = setup();
    put(
        &h,
        vec![
            rec(json!({ "text": "Build failed và có lỗi ở màn hình kê đơn, code bị hỏng" })),
            rec(
                json!({ "kind": "conclusion", "label": "agent", "text": "The migration is broken; tests failed." }),
            ),
        ],
    );
    assert!(list(&h, None).is_empty());
    for t in ["lỗi", "hỏng", "failed", "broken"] {
        assert!(!detect_reversal(t), "{t}");
    }
}

#[test]
fn patterns_match_whole_words_in_both_languages_curly_apostrophes_and_the_gap_pattern() {
    for t in [
        "đã revert",
        "Revert lại cách cũ",
        "rollback",
        "bỏ cách này",
        "quay lại cách cũ",
        "Không dùng cache này nữa",
        "reverted it",
        "we rolled back",
        "I gave up on it",
        "I’ve backed out",
        "dropped the approach",
    ] {
        assert!(detect_reversal(t), "{t}");
    }
    for t in [
        "rollbacks happen",
        "preverted",
        "không dùng",
        "không dùng. Xong nữa",
        "unreverted",
    ] {
        assert!(!detect_reversal(t), "{t}");
    }
}

#[test]
fn only_user_and_conclusion_records_are_examined_and_a_resent_record_adds_no_second_candidate() {
    let h = setup();
    let batch = vec![
        rec(
            json!({ "kind": "command", "label": "tool", "text": "git revert HEAD; echo reverted", "exit_code": 0 }),
        ),
        rec(json!({ "text": "rollback đi" })),
    ];
    put(&h, batch.clone());
    put(&h, batch);
    assert_eq!(list(&h, None).len(), 1);
}

#[test]
fn accepting_a_candidate_creates_a_knowledge_item_linked_to_its_session() {
    let h = setup();
    put(
        &h,
        vec![
            rec(
                json!({ "kind": "edit", "label": "tool", "file": "src/Cache.cs", "line": 1, "end_line": 2 }),
            ),
            rec(
                json!({ "kind": "conclusion", "label": "agent", "text": "Đã revert cách cache theo file." }),
            ),
        ],
    );
    let c = list(&h, None).remove(0);
    let key = accept(&h, &h.dev, "syn", c.id, "decision", "Không cache theo file").unwrap();
    let item = h
        .store
        .read(|x| get_knowledge(x, "syn", None, &key))
        .unwrap()
        .unwrap();
    assert_eq!(item.view.status, "active");
    assert_eq!(item.view.refs.files, ["src/Cache.cs"]);
    let session: i64 = common::count(
        &h.store,
        &format!("SELECT source_session FROM knowledge WHERE key = '{key}'"),
    );
    assert_eq!(session, c.session_id);
    assert_eq!(list(&h, Some("accepted")).len(), 1);
    assert!(accept(&h, &h.dev, "syn", c.id, "decision", "Lần hai").is_err());
}

#[test]
fn rejecting_a_candidate_creates_nothing() {
    let h = setup();
    put(&h, vec![rec(json!({ "text": "bỏ cách này đi" }))]);
    let c = list(&h, None).remove(0);
    reject_candidate(&h.store, &h.dev, "syn", c.id).unwrap();
    assert_eq!(list(&h, Some("rejected")).len(), 1);
    assert_eq!(common::count(&h.store, "SELECT count(*) FROM knowledge"), 0);
}

// "hub_submit with from_candidate accepts it": the tool layer maps from_candidate to accept_candidate with these extras (Task 15).
#[test]
fn accepting_with_a_status_and_refs_of_the_reviewer_as_hub_submit_from_candidate_does() {
    let h = setup();
    put(&h, vec![rec(json!({ "text": "quay lại cách cũ nhé" }))]);
    let c = list(&h, None).remove(0);
    let extra = AcceptExtra {
        body: Some("Cách mới không chạy được.".into()),
        status: Some("rejected".into()),
        files: vec!["src/A.cs".into()],
        ..AcceptExtra::default()
    };
    let key = accept_candidate(
        &h.store,
        h.dir.path(),
        &h.dev,
        "syn",
        c.id,
        "fact",
        "Quay lại cách cũ",
        &extra,
    )
    .unwrap();
    assert_eq!(list(&h, Some("accepted")).len(), 1);
    let item = h
        .store
        .read(|x| get_knowledge(x, "syn", None, &key))
        .unwrap()
        .unwrap();
    assert_eq!(item.view.status, "rejected");
    assert_eq!(item.view.refs.files, ["src/A.cs"]);
}

// "a knowledge item set to rejected shows as tránh: in hub_file for its file" is hub_file / hub_state (Task 15); the store view behind it:
#[test]
fn a_knowledge_item_set_to_rejected_shows_as_tránh_in_the_file_view_for_its_file_and_not_in_the_state(
) {
    let h = setup();
    h.store.write(|c| Ok(c.execute("INSERT INTO repos(project_id, name, origin, conventions, default_branch, feature_regex) VALUES (1, 'synthetic', 'example.com/synthetic', 'generic', 'main', 'x')", []).map(|_| ())?)).unwrap();
    let put_item = |v: Value| put_knowledge(&h.store, h.dir.path(), &h.dev, &v, None).unwrap();
    put_item(
        json!({ "project": "syn", "kind": "decision", "title": "Cache theo file", "body": "Đã thử, bỏ vì chậm.", "status": "rejected", "refs": { "files": ["src/A.cs"] } }),
    );
    put_item(
        json!({ "project": "syn", "kind": "fact", "title": "Quy ước tên", "body": "x", "refs": { "files": ["src/A.cs"] } }),
    );
    let file = h
        .store
        .read(|c| file_history(c, "syn", "synthetic", "src/A.cs"))
        .unwrap()
        .found()
        .unwrap();
    let titles: Vec<&str> = file
        .knowledge
        .iter()
        .map(|k| k.line.title.as_str())
        .collect();
    assert!(titles.contains(&"tránh: Cache theo file"), "{titles:?}");
    assert!(titles.contains(&"Quy ước tên"));
    let state = h
        .store
        .read(|c| ctxhub_store::queries::memory::repo_state(c, "syn", "synthetic", "main"))
        .unwrap()
        .found()
        .unwrap();
    assert!(!serde_json::to_string(&state.knowledge)
        .unwrap()
        .contains("Cache theo file"));
}

#[test]
fn a_ba_user_cannot_accept_or_reject() {
    let h = setup();
    put(&h, vec![rec(json!({ "text": "rollback" }))]);
    let c = list(&h, None).remove(0);
    let e = accept(&h, &h.ba, "syn", c.id, "fact", "x").unwrap_err();
    assert!(e.to_string().contains("không được phép"));
    let e = reject_candidate(&h.store, &h.ba, "syn", c.id).unwrap_err();
    assert!(e.to_string().contains("không được phép"));
    assert_eq!(list(&h, Some("pending")).len(), 1);
}

// Moved to Task 3 (tests/migrate.rs): "a hub database from before rejected and source_session opens and keeps its items" and
// "knowledge migration is whitespace tolerant" (Bun files are opened by the migration; the new schema has both columns from the start).
// Moved to the CLI task: "admin candidate CLI" (list, accept and reject name the reviewer; --as and --project are required).

#[test]
fn accept_or_reject_on_a_candidate_that_is_not_pending_is_a_409() {
    let h = setup();
    put(
        &h,
        vec![
            rec(json!({ "text": "rollback" })),
            rec(json!({ "text": "bỏ cách này" })),
        ],
    );
    let cs = list(&h, None);
    let (a, b) = (cs[0].id, cs[1].id);
    reject_candidate(&h.store, &h.dev, "syn", a).unwrap();
    assert_eq!(
        status_of(&reject_candidate(&h.store, &h.dev, "syn", a)),
        409
    );
    assert_eq!(status_of(&accept(&h, &h.dev, "syn", a, "fact", "x")), 409);
    accept(&h, &h.dev, "syn", b, "fact", "Hai").unwrap();
    assert_eq!(
        status_of(&reject_candidate(&h.store, &h.dev, "syn", b)),
        409
    );
    assert_eq!(status_of(&accept(&h, &h.dev, "syn", b, "fact", "Ba")), 409);
}

#[test]
fn a_candidate_of_another_project_cannot_be_accepted_or_rejected_through_this_project() {
    let h = setup();
    h.store
        .write(|c| {
            Ok(c.execute(
                "INSERT INTO projects(slug, name, default_branch) VALUES ('other', 'O', 'main')",
                [],
            )
            .map(|_| ())?)
        })
        .unwrap();
    put(&h, vec![rec(json!({ "text": "rollback" }))]);
    let c = list(&h, None).remove(0);
    assert_eq!(
        status_of(&accept(&h, &h.dev, "other", c.id, "fact", "x")),
        404
    );
    assert_eq!(
        status_of(&reject_candidate(&h.store, &h.dev, "other", c.id)),
        404
    );
    assert_eq!(list(&h, Some("pending")).len(), 1);
    assert_eq!(common::count(&h.store, "SELECT count(*) FROM knowledge"), 0);
}

#[test]
fn a_refused_knowledge_write_leaves_the_candidate_pending() {
    let h = setup();
    put(&h, vec![rec(json!({ "text": "rollback" }))]);
    let c = list(&h, None).remove(0);
    assert_eq!(
        status_of(&accept(&h, &h.dev, "syn", c.id, "fact", &"x".repeat(300))),
        422
    );
    assert_eq!(list(&h, Some("pending")).len(), 1);
    assert_eq!(
        accept(&h, &h.dev, "syn", c.id, "fact", "Ngắn").unwrap(),
        "ngan"
    );
    assert!(common::payload_dirs(h.dir.path()).len() == 1); // the refused write left no payload directory
}

#[test]
fn an_empty_key_from_the_reviewer_is_ignored_like_an_absent_one() {
    let h = setup();
    put(&h, vec![rec(json!({ "text": "rollback" }))]);
    let c = list(&h, None).remove(0);
    let extra = AcceptExtra {
        key: Some(String::new()),
        ..AcceptExtra::default()
    };
    let key = accept_candidate(
        &h.store,
        h.dir.path(),
        &h.dev,
        "syn",
        c.id,
        "fact",
        "Ngắn",
        &extra,
    )
    .unwrap();
    assert_eq!(key, "ngan");
}
