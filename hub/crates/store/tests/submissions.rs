//! Port of tests/server-submissions.test.ts (deleteSubmission; the unknown-id case is in usage_submissions.rs, the admin CLI case
//! belongs to the admin task).
mod common;

use common::{count, ingest, make_index, new_user, store_with_projects, strings, submission};
use ctxhub_store::auth::Role;
use ctxhub_store::submissions::delete_submission;
use ctxhub_store::submit::{
    ingest_document, ingest_session_note, DocumentSubmission, SessionNoteSubmission,
};

fn rows_of(s: &ctxhub_store::Store, rsk: &str) -> i64 {
    count(s, &format!("SELECT count(*) FROM node WHERE rsk = '{rsk}'"))
}

#[test]
fn current_code_index_clears_its_repo_branch_keeps_others_and_next_submission_is_first() {
    let dir = tempfile::tempdir().unwrap();
    let s = store_with_projects(&[(1, "his")]);
    ingest(&s, 1, &make_index("a1"));
    let mut b = make_index("b1");
    b.ancestors = vec!["a1".into()];
    let (b_id, _) = ingest(&s, 1, &b);
    let mut other = make_index("z1");
    other.branch = "dev".into();
    let (other_id, _) = ingest(&s, 1, &other);
    s.write(|c| {
        Ok(c.execute(
            "INSERT INTO chunk(rsk, text, origin) VALUES ('1|his-server|main', 'ghi chú', 'note')",
            [],
        )
        .map(|_| ())?)
    })
    .unwrap();

    let r = delete_submission(&s, dir.path(), b_id).unwrap();
    assert_eq!(
        (r.kind.as_str(), r.project.as_str(), r.cleared_repo_state),
        ("code-index", "his", true)
    );
    assert_eq!(rows_of(&s, "1|his-server|main"), 0);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'Get_b1'"
        ),
        0
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM commit_fts WHERE commit_fts MATCH 'b1'"
        ),
        0
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM chunk WHERE rsk = '1|his-server|main'"
        ),
        0
    );
    assert_eq!(
        count(&s, "SELECT count(*) FROM repo_state WHERE branch = 'main'"),
        0
    );
    assert_eq!(
        count(
            &s,
            &format!("SELECT count(*) FROM submissions WHERE id = {b_id}")
        ),
        0
    );
    // The other branch is untouched.
    assert_eq!(
        strings(
            &s,
            "SELECT name FROM node WHERE rsk = '1|his-server|dev' AND kind = 'endpoint'"
        ),
        ["GET /api/z1"]
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'Get_z1'"
        ),
        1
    );
    assert_eq!(
        count(
            &s,
            "SELECT submission_id FROM repo_state WHERE branch = 'dev'"
        ),
        other_id
    );
    // An older commit is accepted as the first submission again.
    ingest(&s, 1, &make_index("a1"));
    assert_eq!(
        strings(
            &s,
            "SELECT name FROM node WHERE rsk = '1|his-server|main' AND kind = 'endpoint'"
        ),
        ["GET /api/a1"]
    );
}

#[test]
fn non_current_code_index_removes_only_its_own_rows() {
    let dir = tempfile::tempdir().unwrap();
    let s = store_with_projects(&[(1, "his")]);
    let (a_id, _) = ingest(&s, 1, &make_index("a1"));
    let mut b = make_index("b1");
    b.ancestors = vec!["a1".into()];
    let (b_id, _) = ingest(&s, 1, &b);
    let stale_id = submission(&s, 1, &make_index("a1")); // a stale resubmission stores only its submission row
    assert!(
        !delete_submission(&s, dir.path(), stale_id)
            .unwrap()
            .cleared_repo_state
    );
    assert!(
        !delete_submission(&s, dir.path(), a_id)
            .unwrap()
            .cleared_repo_state
    );
    assert_eq!(
        strings(&s, "SELECT name FROM node WHERE kind = 'endpoint'"),
        ["GET /api/b1"]
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'Get_b1'"
        ),
        1
    );
    assert_eq!(count(&s, "SELECT submission_id FROM repo_state"), b_id);
    assert_eq!(count(&s, "SELECT count(*) FROM submissions"), 1);
}

#[test]
fn deleting_a_provider_links_the_consumer_to_the_remaining_provider() {
    let dir = tempfile::tempdir().unwrap();
    let s = store_with_projects(&[(1, "his")]);
    let base = common::mini_ts();
    let with = |repo: &str, role: &str, path: &str| {
        let mut idx = base.clone();
        idx.repo = repo.into();
        idx.branch = "main".into();
        idx.commit = "c1".into();
        let g = idx.graph.as_mut().unwrap();
        g.contracts = vec![ctxhub_core::format::GContract {
            role: role.into(),
            verb: "GET".into(),
            path: path.into(),
            symbol: "x.ts".into(),
        }];
        idx
    };
    ingest(&s, 1, &with("consumer", "consumer", "/api/k/{}"));
    ingest(&s, 1, &with("exact", "provider", "/api/k/{}"));
    let (param_id, _) = ingest(&s, 1, &with("param", "provider", "/api/k/5"));
    let links = |s: &ctxhub_store::Store| {
        strings(
            s,
            "SELECT reason || '/' || confidence FROM edge WHERE kind = 'contract_link'",
        )
    };
    assert_eq!(links(&s), ["exact/high"]);
    let exact_id = count(
        &s,
        "SELECT submission_id FROM repo_state WHERE repo = 'exact'",
    );
    delete_submission(&s, dir.path(), exact_id).unwrap();
    assert_eq!(links(&s), ["param/low"]);
    delete_submission(&s, dir.path(), param_id).unwrap();
    assert!(links(&s).is_empty());
}

#[test]
fn document_chunks_fts_and_payload_are_gone_tool_log_stays() {
    let s = store_with_projects(&[(1, "his")]);
    let dir = tempfile::tempdir().unwrap();
    let u = new_user(&s, "hai", Role::Dev);
    let bytes = "# Tiêu đề\n\nxylophonezeta nội dung".as_bytes();
    let d = ingest_document(
        &s,
        dir.path(),
        &DocumentSubmission {
            user_id: u.id,
            project: "his",
            filename: "spec.md",
            bytes,
            note: None,
        },
    )
    .unwrap();
    let payload = dir.path().join(
        strings(
            &s,
            &format!("SELECT payload_path FROM submissions WHERE id = {}", d.id),
        )
        .remove(0),
    );
    assert!(payload.exists());
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM chunk_fts WHERE chunk_fts MATCH 'xylophonezeta'"
        ),
        1
    );
    s.write(|c| {
        Ok(c.execute(
            "INSERT INTO tool_log(user_id, tool) VALUES (?1, 'x')",
            [u.id],
        )
        .map(|_| ())?)
    })
    .unwrap();
    let r = delete_submission(&s, dir.path(), d.id).unwrap();
    assert_eq!(
        (r.kind.as_str(), r.project.as_str(), r.cleared_repo_state),
        ("document", "his", false)
    );
    assert_eq!(count(&s, "SELECT count(*) FROM submissions"), 0);
    assert_eq!(
        count(
            &s,
            &format!("SELECT count(*) FROM chunk WHERE submission_id = {}", d.id)
        ),
        0
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM chunk_fts WHERE chunk_fts MATCH 'xylophonezeta'"
        ),
        0
    );
    assert!(!payload.exists());
    assert_eq!(count(&s, "SELECT count(*) FROM tool_log"), 1);
}

#[test]
fn session_note_same_checks() {
    let s = store_with_projects(&[(1, "his")]);
    let dir = tempfile::tempdir().unwrap();
    let u = new_user(&s, "hai", Role::Dev);
    let id = ingest_session_note(
        &s,
        dir.path(),
        &SessionNoteSubmission {
            user_id: u.id,
            project: "his",
            repo: "r",
            branch: "main",
            commit: "c1",
            text: "ghi chú quuxplugh",
        },
    )
    .unwrap();
    let payload = dir.path().join(
        strings(
            &s,
            &format!("SELECT payload_path FROM submissions WHERE id = {id}"),
        )
        .remove(0),
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM chunk_fts WHERE chunk_fts MATCH 'quuxplugh'"
        ),
        1
    );
    assert_eq!(
        delete_submission(&s, dir.path(), id).unwrap().kind,
        "session-note"
    );
    assert_eq!(
        count(
            &s,
            &format!("SELECT count(*) FROM chunk WHERE submission_id = {id}")
        ),
        0
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM chunk_fts WHERE chunk_fts MATCH 'quuxplugh'"
        ),
        0
    );
    assert!(!payload.exists());
}

#[test]
fn deleting_the_current_index_keeps_the_notes_and_documents_of_the_same_repo_branch() {
    let s = store_with_projects(&[(1, "his")]);
    let dir = tempfile::tempdir().unwrap();
    let u = new_user(&s, "hai", Role::Dev);
    let (idx_id, _) = ingest(&s, 1, &make_index("a1"));
    let note = ingest_session_note(
        &s,
        dir.path(),
        &SessionNoteSubmission {
            user_id: u.id,
            project: "his",
            repo: "his-server",
            branch: "main",
            commit: "a1",
            text: "ghi chú giữ lại",
        },
    )
    .unwrap();
    delete_submission(&s, dir.path(), idx_id).unwrap();
    assert_eq!(
        count(
            &s,
            &format!("SELECT count(*) FROM chunk WHERE submission_id = {note}")
        ),
        1
    );
    assert_eq!(count(&s, "SELECT count(*) FROM node"), 0);
}
