//! Feature codes follow the repo or project a call is about (R7b): a code is a feature code where an index of a repo in
//! scope has that feature. No pattern is configured anywhere.
mod common;

use common::{new_user, store_with_projects};
use ctxhub_store::auth::Role;
use ctxhub_store::feature_scope::feature_vocab;
use ctxhub_store::notes::ingest_work_note;
use ctxhub_store::queries::common::Answer;
use ctxhub_store::queries::search::{search, SearchKind, SearchOptions};
use ctxhub_store::submit::{ingest_document, DocumentSubmission};
use ctxhub_store::Store;
use serde_json::json;

/// Project p (id 1): repo a whose index has the features `M02F00720` (a code an older index carried) and `orders`, the
/// file `src/orders/api.ts` in `orders`; repo b with no feature. Project q (id 2): repo c with the feature `TK-12`.
fn hub() -> Store {
    let s = store_with_projects(&[(1, "p"), (2, "q")]);
    s.write(|c| {
        for (pid, name) in [(1, "a"), (1, "b"), (2, "c")] {
            c.execute(
                "INSERT INTO repos(project_id, name, origin, conventions, default_branch, feature_regex) VALUES (?1, ?2, ?3, 'generic', 'main', '')",
                rusqlite::params![pid, name, format!("example.com/org/{name}")],
            )?;
        }
        for (pid, repo, code) in [(1, "a", "M02F00720"), (1, "a", "orders"), (2, "c", "TK-12")] {
            c.execute(
                "INSERT INTO node(rsk, kind, key, name, feature) VALUES (?1, 'feature', ?2, ?2, ?2)",
                rusqlite::params![format!("{pid}|{repo}|main"), code],
            )?;
            c.execute(
                "INSERT INTO feature_text(project_id, code, text) VALUES (?1, ?2, ?2)",
                rusqlite::params![pid, code],
            )?;
        }
        c.execute(
            "INSERT INTO node(rsk, kind, key, name, file, feature) VALUES ('1|a|main', 'file', 'src/orders/api.ts', 'api.ts', 'src/orders/api.ts', 'orders')",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    s
}

/// The codes in scope (each code is also a word that names itself in the fixture).
fn vocab(s: &Store, project: Option<i64>, repo: Option<&str>) -> Vec<String> {
    let words = s.read(|c| feature_vocab(c, project, repo)).unwrap();
    assert!(words.iter().all(|(w, c)| w == c), "{words:?}");
    words.into_iter().map(|(w, _)| w).collect()
}

#[test]
fn a_feature_name_that_reads_as_a_code_names_the_feature() {
    // a cluster in folder M02 whose files share the name M02F00720: notes written with the older code still find it
    let s = hub();
    s.write(|c| {
        c.execute(
            "INSERT INTO node(rsk, kind, key, name) VALUES ('1|b|main', 'feature', 'm02-m02f00720', 'M02F00720'), ('1|b|main', 'feature', 'orders-api', 'Orders')",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    let words = s.read(|c| feature_vocab(c, Some(1), Some("b"))).unwrap();
    let pair = |w: &str, c: &str| (w.to_string(), c.to_string());
    assert_eq!(
        words,
        vec![
            pair("M02F00720", "m02-m02f00720"),
            pair("m02-m02f00720", "m02-m02f00720"),
            pair("orders-api", "orders-api")
        ]
    );
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        note_features(&s, dir.path(), "b", &[]),
        vec!["m02-m02f00720".to_string()]
    );
}

#[test]
fn vocab_follows_the_scope() {
    let s = hub();
    let strs = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(vocab(&s, Some(1), Some("b")), Vec::<String>::new());
    assert_eq!(
        vocab(&s, Some(1), Some("a")),
        strs(&["M02F00720", "orders"])
    );
    assert_eq!(vocab(&s, Some(1), None), strs(&["M02F00720", "orders"]));
    assert_eq!(vocab(&s, Some(2), None), strs(&["TK-12"]));
    assert_eq!(
        vocab(&s, None, None),
        strs(&["M02F00720", "TK-12", "orders"])
    );
}

fn note_features(s: &Store, dir: &std::path::Path, repo: &str, files: &[&str]) -> Vec<String> {
    let dev = new_user(s, &format!("dev-{repo}-{}", files.len()), Role::Dev);
    let input = json!({
        "project": "p", "repo": repo, "branch": "main", "commit": "abc123", "session_id": format!("s-{repo}-{}", files.len()), "auto": false, "dirty": false,
        "refs": { "files": files, "symbols": [], "features": [], "tickets": [] },
        "sections": { "doing": "sửa M02F00720", "done": "", "decisions": "", "abandoned": "", "pointers": "", "next": "" },
    });
    let id = ingest_work_note(s, dir, &dev, &input).unwrap().id;
    let features: String = s
        .read(|c| {
            Ok(c.query_row(
                "SELECT features FROM chunk WHERE submission_id = ?1",
                [id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    serde_json::from_str(&features).unwrap()
}

#[test]
fn a_note_takes_the_codes_its_repo_knows_and_the_features_of_its_files() {
    let s = hub();
    let dir = tempfile::tempdir().unwrap();
    // repo b has no feature: the same text names none
    assert_eq!(
        note_features(&s, dir.path(), "b", &["x"]),
        Vec::<String>::new()
    );
    assert_eq!(
        note_features(&s, dir.path(), "a", &[]),
        vec!["M02F00720".to_string()]
    );
    // a file the index put in `orders` gives the note that feature, ahead of the codes in its text
    assert_eq!(
        note_features(&s, dir.path(), "a", &["src/orders/api.ts"]),
        vec!["orders".to_string(), "M02F00720".to_string()]
    );
}

fn submit_doc(s: &Store, dir: &std::path::Path, project: &str, user_id: i64) {
    let text = "# Phiếu TK-12\n\nLập phiếu kho TK-12 cho khoa dược.\n";
    ingest_document(
        s,
        dir,
        &DocumentSubmission {
            user_id,
            project,
            filename: "spec.md",
            bytes: text.as_bytes(),
            note: None,
        },
    )
    .unwrap();
}

/// Score of the one doc hit for "TK-12" in `project`.
fn doc_score(s: &Store, project: &str) -> f64 {
    let opts = SearchOptions {
        project: Some(project),
        kinds: vec![SearchKind::Doc],
        ..Default::default()
    };
    match s.read(|c| search(c, "TK-12", &opts)).unwrap() {
        Answer::Found(hits) => {
            assert_eq!(hits.len(), 1, "{hits:?}");
            hits[0].score
        }
        Answer::Empty(e) => panic!("no hit in {project}: {e:?}"),
    }
}

#[test]
fn search_codes_use_the_project_vocab() {
    // The same document in both projects ranks the same by words; only project q, whose index has the feature TK-12,
    // takes TK-12 for a feature code and adds the code bonus (+10).
    let s = hub();
    let dir = tempfile::tempdir().unwrap();
    let admin = new_user(&s, "admin", Role::Admin);
    submit_doc(&s, dir.path(), "p", admin.id);
    submit_doc(&s, dir.path(), "q", admin.id);
    let (in_p, in_q) = (doc_score(&s, "p"), doc_score(&s, "q"));
    assert!((in_q - in_p - 10.0).abs() < 1e-6, "q {in_q} vs p {in_p}");
}

/// The codes the hub holds for repo his-server on main.
fn held_codes(s: &Store) -> Vec<String> {
    common::strings(
        s,
        "SELECT key FROM node WHERE rsk = '1|his-server|main' AND kind = 'feature' ORDER BY key",
    )
}

#[test]
fn a_new_index_keeps_the_feature_codes_the_hub_already_holds_for_the_repo() {
    let dir = tempfile::tempdir().unwrap();
    let s = store_with_projects(&[(1, "his")]);
    let user = new_user(&s, "dev", Role::Dev);
    let mut first = common::make_index("a1");
    first.features[0].code = "core".into();
    first.features[0].files = vec!["a.cs".into(), "b.cs".into()];
    first
        .endpoints
        .iter_mut()
        .for_each(|e| e.feature = "core".into());
    common::submit(&s, dir.path(), &user, "his", &first, "").unwrap();
    assert_eq!(held_codes(&s), ["core"]);

    // the next index clusters the same files under another name
    let mut next = common::make_index("b1");
    next.ancestors = vec!["a1".into()];
    next.features[0].code = "index".into();
    next.features[0].files = vec!["a.cs".into(), "b.cs".into(), "c.cs".into()];
    next.endpoints
        .iter_mut()
        .for_each(|e| e.feature = "index".into());
    common::submit(&s, dir.path(), &user, "his", &next, "").unwrap();
    assert_eq!(held_codes(&s), ["core"]);
    // records follow the kept code
    assert!(common::strings(
        &s,
        "SELECT DISTINCT coalesce(feature, '') FROM node WHERE kind = 'endpoint'"
    )
    .iter()
    .all(|f| f == "core"));
}

#[test]
fn the_vocabulary_of_a_large_project_reads_features_without_visiting_every_node() {
    let s = store_with_projects(&[(1, "big")]);
    s.write(|c| {
        let mut q =
            c.prepare("INSERT INTO node(rsk, kind, key, name, file) VALUES (?1, ?2, ?3, ?3, ?4)")?;
        for r in 0..35 {
            let rsk = format!("1|repo{r}|main");
            q.execute(rusqlite::params![
                rsk,
                "feature",
                format!("feat{r}"),
                "f.rs"
            ])?;
            for n in 0..6000 {
                q.execute(rusqlite::params![
                    rsk,
                    "symbol",
                    format!("s{n}"),
                    format!("src/f{n}.rs")
                ])?;
            }
        }
        Ok(())
    })
    .unwrap();
    let t = std::time::Instant::now();
    let vocab = s.read(|c| feature_vocab(c, Some(1), None)).unwrap();
    let ms = t.elapsed().as_millis();
    assert_eq!(vocab.len(), 35);
    let one = s
        .read(|c| feature_vocab(c, Some(1), Some("repo7")))
        .unwrap();
    assert_eq!(one, [("feat7".to_string(), "feat7".to_string())]);
    eprintln!("vocab of 35 repos, 210k nodes: {ms} ms");
    // 210k nodes: a scan takes tens of milliseconds; the index steps take well under one
    assert!(ms < 50, "{ms} ms");
}

#[test]
fn a_repo_or_branch_name_with_a_bar_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let s = store_with_projects(&[(1, "his")]);
    let user = new_user(&s, "dev", Role::Dev);
    for (repo, branch) in [("a|b", "main"), ("a", "x|y")] {
        let mut idx = common::make_index("a1");
        idx.repo = repo.into();
        idx.branch = branch.into();
        let e = common::submit(&s, dir.path(), &user, "his", &idx, "").unwrap_err();
        assert_eq!(
            common::http_error(&e),
            (422, "invalid_repo_or_branch".to_string())
        );
    }
}

#[test]
fn a_code_two_repos_have_lists_both_repos_and_the_files_of_both() {
    let dir = tempfile::tempdir().unwrap();
    let s = store_with_projects(&[(1, "multi")]);
    let user = new_user(&s, "dev", Role::Dev);
    for (repo, file) in [("pyrepo", "src/auth/a.py"), ("tsrepo", "src/auth/a.ts")] {
        let mut idx = common::make_index("a1");
        idx.repo = repo.into();
        idx.features[0].code = "auth".into();
        idx.features[0].files = vec![file.into(), format!("{file}.2")];
        common::submit(&s, dir.path(), &user, "multi", &idx, "").unwrap();
    }
    let rows = s
        .read(|c| ctxhub_store::queries::code::list_features(c, "multi", None, None, None))
        .unwrap();
    let Answer::Found(rows) = rows else {
        panic!("{rows:?}")
    };
    let auth = rows.iter().find(|r| r.code == "auth").unwrap();
    assert_eq!(auth.repos, ["pyrepo", "tsrepo"]);
    assert_eq!(auth.counts.files, 4);
}

#[test]
fn the_submit_result_names_the_codes_the_hub_kept() {
    let dir = tempfile::tempdir().unwrap();
    let s = store_with_projects(&[(1, "his")]);
    let user = new_user(&s, "dev", Role::Dev);
    let mut first = common::make_index("a1");
    first.features[0].code = "core".into();
    first.features[0].files = vec!["a.cs".into(), "b.cs".into()];
    let r = common::submit(&s, dir.path(), &user, "his", &first, "").unwrap();
    assert!(r.kept_codes.is_empty(), "{:?}", r.kept_codes);
    let mut next = common::make_index("b1");
    next.ancestors = vec!["a1".into()];
    next.features[0].code = "index".into();
    next.features[0].files = vec!["a.cs".into(), "b.cs".into(), "c.cs".into()];
    let r = common::submit(&s, dir.path(), &user, "his", &next, "").unwrap();
    assert_eq!(r.kept_codes.get("index").map(String::as_str), Some("core"));
}

#[test]
fn the_timeline_finds_the_commits_of_a_lower_case_feature() {
    use ctxhub_store::queries::history::{timeline, TimelineFilter};
    let dir = tempfile::tempdir().unwrap();
    let s = store_with_projects(&[(1, "his")]);
    let user = new_user(&s, "dev", Role::Dev);
    let mut idx = common::make_index("a1");
    idx.features[0].code = "orders".into();
    idx.commits = vec![ctxhub_core::format::Commit {
        hash: "a1".into(),
        date: "2026-12-01T00:00:00Z".into(),
        author: "dev".into(),
        message: "fix order totals".into(),
        features: vec!["orders".into()],
        jira: vec![],
        files: vec![],
    }];
    common::submit(&s, dir.path(), &user, "his", &idx, "").unwrap();
    for asked in ["orders", "ORDERS"] {
        let f = TimelineFilter {
            feature: Some(asked.into()),
            ..Default::default()
        };
        let t = match s.read(|c| timeline(c, "his", &f)).unwrap() {
            Answer::Found(t) => t,
            Answer::Empty(e) => panic!("{e:?}"),
        };
        assert_eq!(t.commits.len(), 1, "{asked}");
    }
}

#[test]
fn a_note_takes_the_feature_of_a_file_its_text_names_and_reports_codes_no_index_has() {
    let s = hub();
    let dir = tempfile::tempdir().unwrap();
    let dev = new_user(&s, "dev-paths", Role::Dev);
    let input = json!({
        "project": "p", "repo": "a", "branch": "main", "commit": "abc123", "session_id": "s-paths", "auto": false, "dirty": false,
        "refs": { "files": [], "symbols": [], "features": ["nope-feature", "ORDERS"], "tickets": [] },
        "sections": { "doing": "", "done": "Fixed `src/orders/api.ts:12` path handling.", "decisions": "", "abandoned": "", "pointers": "", "next": "" },
    });
    let note = ingest_work_note(&s, dir.path(), &dev, &input).unwrap();
    assert_eq!(note.unknown_features, vec!["nope-feature".to_string()]);
    let features: String = s
        .read(|c| {
            Ok(c.query_row(
                "SELECT features FROM chunk WHERE submission_id = ?1",
                [note.id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    let features: Vec<String> = serde_json::from_str(&features).unwrap();
    assert!(features.contains(&"orders".to_string()), "{features:?}");
}
