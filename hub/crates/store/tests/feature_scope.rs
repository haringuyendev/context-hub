//! Feature codes follow the repo or project a call is about (R7b): there is no hub-wide default regex.
mod common;

use common::{new_user, store_with_projects};
use ctxhub_core::config::HIS_SERVER_FEATURE_REGEX;
use ctxhub_store::auth::Role;
use ctxhub_store::feature_scope::feature_patterns;
use ctxhub_store::notes::ingest_work_note;
use ctxhub_store::queries::common::Answer;
use ctxhub_store::queries::search::{search, SearchKind, SearchOptions};
use ctxhub_store::submit::{ingest_document, DocumentSubmission};
use ctxhub_store::Store;
use serde_json::json;

const TK: &str = "(?<![A-Z])TK-[0-9]+";

/// Project p (id 1): repo a with the his-server regex, repo b with none; project q (id 2): repo c with the TK regex.
fn hub() -> Store {
    let s = store_with_projects(&[(1, "p"), (2, "q")]);
    s.write(|c| {
        for (pid, name, regex) in [(1, "a", HIS_SERVER_FEATURE_REGEX), (1, "b", ""), (2, "c", TK)] {
            c.execute(
                "INSERT INTO repos(project_id, name, origin, conventions, default_branch, feature_regex) VALUES (?1, ?2, ?3, 'generic', 'main', ?4)",
                rusqlite::params![pid, name, format!("example.com/org/{name}"), regex],
            )?;
        }
        Ok(())
    })
    .unwrap();
    s
}

fn patterns(s: &Store, project: Option<i64>, repo: Option<&str>) -> Vec<String> {
    s.read(|c| feature_patterns(c, project, repo)).unwrap()
}

#[test]
fn patterns_follow_the_scope() {
    let s = hub();
    let his = HIS_SERVER_FEATURE_REGEX.to_string();
    assert_eq!(patterns(&s, Some(1), Some("b")), Vec::<String>::new());
    assert_eq!(patterns(&s, Some(1), Some("a")), vec![his.clone()]);
    assert_eq!(patterns(&s, Some(1), None), vec![his.clone()]);
    assert_eq!(patterns(&s, None, None), vec![his, TK.to_string()]);
}

fn note_features(s: &Store, dir: &std::path::Path, repo: &str) -> Vec<String> {
    let dev = new_user(s, &format!("dev-{repo}"), Role::Dev);
    let input = json!({
        "project": "p", "repo": repo, "branch": "main", "commit": "abc123", "session_id": format!("s-{repo}"), "auto": false, "dirty": false,
        "refs": { "files": [], "symbols": [], "features": [], "tickets": [] },
        "sections": { "doing": "sửa M02F00720", "done": "", "decisions": "", "abandoned": "", "pointers": "", "next": "" },
    });
    let id = ingest_work_note(s, dir, &dev, &input).unwrap().id;
    let features: String = s
        .read(|c| {
            Ok(c.query_row("SELECT features FROM chunk WHERE submission_id = ?1", [id], |r| r.get(0))?)
        })
        .unwrap();
    serde_json::from_str(&features).unwrap()
}

#[test]
fn a_note_on_a_repo_without_regex_stores_no_feature_codes() {
    let s = hub();
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(note_features(&s, dir.path(), "b"), Vec::<String>::new());
    assert_eq!(note_features(&s, dir.path(), "a"), vec!["M02F00720".to_string()]);
}

fn submit_doc(s: &Store, dir: &std::path::Path, project: &str, user_id: i64) {
    let text = "# Phiếu TK-12\n\nLập phiếu kho TK-12 cho khoa dược.\n";
    ingest_document(
        s,
        dir,
        &DocumentSubmission { user_id, project, filename: "spec.md", bytes: text.as_bytes(), note: None },
    )
    .unwrap();
}

/// Score of the one doc hit for "TK-12" in `project`.
fn doc_score(s: &Store, project: &str) -> f64 {
    let opts = SearchOptions { project: Some(project), kinds: vec![SearchKind::Doc], ..Default::default() };
    match s.read(|c| search(c, "TK-12", &opts)).unwrap() {
        Answer::Found(hits) => {
            assert_eq!(hits.len(), 1, "{hits:?}");
            hits[0].score
        }
        Answer::Empty(e) => panic!("no hit in {project}: {e:?}"),
    }
}

#[test]
fn search_codes_use_the_project_patterns() {
    // The same document in both projects ranks the same by words; only project q, whose repo declares TK codes,
    // takes TK-12 for a feature code and adds the code bonus (+10).
    let s = hub();
    let dir = tempfile::tempdir().unwrap();
    let admin = new_user(&s, "admin", Role::Admin);
    submit_doc(&s, dir.path(), "p", admin.id);
    submit_doc(&s, dir.path(), "q", admin.id);
    let (in_p, in_q) = (doc_score(&s, "p"), doc_score(&s, "q"));
    assert!((in_q - in_p - 10.0).abs() < 1e-6, "q {in_q} vs p {in_p}");
}
