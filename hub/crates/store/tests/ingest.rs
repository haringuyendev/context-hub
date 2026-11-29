//! Port of tests/server-ingest.test.ts: the cases that read the data an ingest leaves (ancestry, payload files, pruning, secret and
//! engine-version rejection belong to the submit wrapper of the server crate), plus the incremental and Bun-payload cases of Task 11.
mod common;

use common::{
    count, gz_bytes, http_error, ingest, make_index, new_user, store_with_projects, strings,
    submission, submit,
};
use ctxhub_core::format::{IndexJson, Symbol};
use ctxhub_store::auth::Role;
use ctxhub_store::ingest::{ingest_index, ingest_index_with, IngestOptions};
use ctxhub_store::migrate::{migrate_from_bun, IngestReingest, Reingest};
use ctxhub_store::Store;
use rusqlite::Connection;
use std::io::Write;

fn store() -> Store {
    store_with_projects(&[(1, "his")])
}

fn routes(s: &Store) -> Vec<String> {
    strings(
        s,
        "SELECT name FROM node WHERE kind = 'endpoint' ORDER BY name",
    )
}

fn kind_count(s: &Store, kind: &str) -> i64 {
    count(
        s,
        &format!("SELECT count(*) FROM node WHERE kind = '{kind}'"),
    )
}

#[test]
fn first_submission_stores_rows_and_fts() {
    let s = store();
    let (_, report) = ingest(&s, 1, &make_index("a1"));
    assert_eq!(routes(&s), ["GET /api/a1"]);
    let rsk = strings(&s, "SELECT DISTINCT rsk FROM node").join(",");
    assert_eq!(rsk, "1|his-server|main");
    for kind in [
        "feature",
        "endpoint",
        "handler",
        "service",
        "entity",
        "migration",
        "report",
        "test",
        "symbol",
        "commit",
    ] {
        assert_eq!(kind_count(&s, kind), 1, "{kind}");
    }
    assert_eq!(report.nodes, 10);
    assert_eq!(report.deduped, 0);
    // The call targets s.cs#KhamService.Get, which no list of the index defines: the edge is dropped and counted.
    assert_eq!((report.edges, report.skipped_edges), (0, 1));
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'Get_a1'"
        ),
        1
    );
    assert_eq!(count(&s, "SELECT count(*) FROM node_fts f JOIN node n ON n.id = f.rowid WHERE node_fts MATCH 'kham' AND n.kind = 'feature'"), 1);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM commit_fts WHERE commit_fts MATCH 'a1'"
        ),
        1
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_trigram WHERE node_trigram MATCH 'get_a1'"
        ),
        1
    );
    // Fields without a column of their own are kept in attrs.
    let attrs = strings(&s, "SELECT attrs FROM node WHERE kind = 'handler'").remove(0);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&attrs).unwrap(),
        serde_json::json!({ "kind": "query", "body": "return 1;" })
    );
}

#[test]
fn descendant_replaces_data() {
    let s = store();
    ingest(&s, 1, &make_index("a1"));
    let mut b = make_index("b1");
    b.ancestors = vec!["a1".into()];
    ingest(&s, 1, &b);
    assert_eq!(routes(&s), ["GET /api/b1"]);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'Get_a1'"
        ),
        0
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'Get_b1'"
        ),
        1
    );
    assert_eq!(count(&s, "SELECT count(*) FROM commit_fts"), 1);
    assert_eq!(kind_count(&s, "symbol"), 1);
}

#[test]
fn same_commit_resubmitted_replaces() {
    let s = store();
    ingest(&s, 1, &make_index("a1"));
    let mut again = make_index("a1");
    again.endpoints.clear();
    ingest(&s, 1, &again);
    assert!(routes(&s).is_empty());
    assert_eq!(count(&s, "SELECT count(*) FROM node_fts f WHERE NOT EXISTS (SELECT 1 FROM node n WHERE n.id = f.rowid)"), 0);
}

#[test]
fn another_branch_keeps_its_own_data() {
    let s = store();
    ingest(&s, 1, &make_index("a1"));
    let mut dev = make_index("d1");
    dev.branch = "dev".into();
    ingest(&s, 1, &dev);
    assert_eq!(routes(&s), ["GET /api/a1", "GET /api/d1"]);
    assert_eq!(
        strings(&s, "SELECT DISTINCT rsk FROM node ORDER BY 1"),
        ["1|his-server|dev", "1|his-server|main"]
    );
}

#[test]
fn repo_docs_are_replaced_and_the_summary_chunk_follows_the_latest_summary() {
    let s = store();
    let a = make_index("a1");
    let id = submission(&s, 1, &a);
    ingest_index_with(
        &s,
        1,
        id,
        &a,
        IngestOptions {
            summary: Some("tóm tắt một"),
            ..IngestOptions::default()
        },
    )
    .unwrap();
    let mut b = make_index("b1");
    b.ancestors = vec!["a1".into()];
    ingest_index_with(
        &s,
        1,
        id,
        &b,
        IngestOptions {
            summary: Some("tóm tắt hai"),
            ..IngestOptions::default()
        },
    )
    .unwrap();
    assert_eq!(
        strings(&s, "SELECT origin || '|' || file || '|' || heading || '|' || line || '|' || text FROM chunk ORDER BY id"),
        ["repo-doc|docs/kham.md|Khám|1|tài liệu b1", "summary|summary.md||1|tóm tắt hai"]
    );
    assert_eq!(
        strings(&s, "SELECT features FROM chunk WHERE origin = 'repo-doc'"),
        ["[\"KB01\"]"]
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM chunk_fts WHERE chunk_fts MATCH 'a1'"
        ),
        0
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM chunk_fts WHERE chunk_fts MATCH 'b1'"
        ),
        1
    );
    assert_eq!(count(&s, "SELECT count(*) FROM chunk_fts"), 2);
    // Without a summary the summary chunk is left as it is.
    ingest_index(&s, 1, id, &b).unwrap();
    assert_eq!(
        count(&s, "SELECT count(*) FROM chunk WHERE origin = 'summary'"),
        1
    );
}

#[test]
fn note_and_document_chunks_of_the_same_repo_branch_survive() {
    let s = store();
    s.write(|c| {
        c.execute_batch(
            "INSERT INTO chunk(id, rsk, file, text, origin) VALUES (1, '1|his-server|main', 'note.md', 'ghi chú', 'note'), (2, '1|his-server|main', 'spec.md', 'đặc tả', 'document');
             INSERT INTO chunk_fts(rowid, text, heading) VALUES (1, 'ghi chu', ''), (2, 'dac ta', '');",
        )?;
        Ok(())
    })
    .unwrap();
    ingest(&s, 1, &make_index("a1"));
    ingest(&s, 1, &make_index("a1"));
    assert_eq!(
        strings(&s, "SELECT origin FROM chunk ORDER BY origin"),
        ["document", "note", "repo-doc"]
    );
    assert_eq!(count(&s, "SELECT count(*) FROM chunk_fts"), 3);
}

#[test]
fn resubmit_replaces_only_changed_files() {
    let s = store();
    let mut a = make_index("a1");
    a.files = vec!["a.cs".into(), "h.cs".into(), "s.cs".into()];
    let (_, first) = ingest(&s, 1, &a);
    assert_eq!(first.files_changed, 7); // a.cs h.cs s.cs e.cs m.sql t.cs r.frx
    let ids = |s: &Store| {
        strings(s, "SELECT file || '=' || group_concat(id) FROM node WHERE file IS NOT NULL GROUP BY file ORDER BY file")
    };
    let before = ids(&s);

    let mut a2 = a.clone();
    a2.handlers[0].body = Some("return 2;".into()); // h.cs changes, nothing else
    let (_, report) = ingest(&s, 1, &a2);
    assert_eq!(report.files_changed, 1);
    let after = ids(&s);
    let (b, f): (Vec<_>, Vec<_>) = (
        before.iter().filter(|r| !r.starts_with("h.cs=")).collect(),
        after.iter().filter(|r| !r.starts_with("h.cs=")).collect(),
    );
    assert_eq!(b, f, "nodes of the other files keep their id");
    assert_eq!(
        before.iter().find(|r| r.starts_with("h.cs=")),
        after.iter().find(|r| r.starts_with("h.cs=")),
        "a changed node keeps its id too"
    );
    let body = strings(
        &s,
        "SELECT json_extract(attrs, '$.body') FROM node WHERE kind = 'handler'",
    );
    assert_eq!(body, ["return 2;"]);

    // Nothing changed: no file counts.
    assert_eq!(ingest(&s, 1, &a2).1.files_changed, 0);
    // A file that disappears counts as changed and its rows are gone.
    a2.handlers.clear();
    let (_, gone) = ingest(&s, 1, &a2);
    assert_eq!(gone.files_changed, 1);
    assert_eq!(kind_count(&s, "handler"), 0);
}

#[test]
fn accepts_v1_submission_from_bun() {
    // A payload written by the Bun engine: no graph, no discovery_graph, no files, and only the fields of engine/types.ts.
    let v1 = r#"{
        "engine_version": "0.9.0", "repo": "his-server", "branch": "main", "commit": "a1", "ancestors": [],
        "features": [{"code": "KB01", "module": "KB", "files": ["a.cs"]}],
        "endpoints": [{"verb": "GET", "route": "/api/a1", "controller": "K", "method": "Get", "feature": "KB01", "loc": {"file": "a.cs", "line": 3}}],
        "symbols": [{"id": "a.cs#K.Get", "kind": "method", "name": "Get", "signature": "int Get()", "loc": {"file": "a.cs", "line": 3, "end_line": 5}}],
        "calls": [{"from": "a.cs#K.Get", "to": "a.cs#K.Get", "resolution": "by-name"}],
        "commits": [{"hash": "a1", "date": "2026-10-27", "author": "dev", "message": "m"}]
    }"#;
    let idx: IndexJson = serde_json::from_str(v1).unwrap();
    let s = store();
    let (_, report) = ingest(&s, 1, &idx);
    assert_eq!((report.nodes, report.edges), (4, 1));
    assert_eq!(routes(&s), ["GET /api/a1"]);
    assert_eq!(kind_count(&s, "file"), 0);
}

#[test]
fn duplicate_keys_are_dropped_and_counted() {
    let s = store();
    let mut a = make_index("a1");
    let overload = Symbol {
        signature: "int Get(int x)".into(),
        ..a.symbols[0].clone()
    };
    a.symbols.push(overload); // same id twice: the first is kept
    a.endpoints.push(a.endpoints[0].clone());
    let (_, report) = ingest(&s, 1, &a);
    assert_eq!(report.deduped, 2);
    assert_eq!(kind_count(&s, "symbol"), 1);
    assert_eq!(
        strings(
            &s,
            "SELECT json_extract(attrs, '$.signature') FROM node WHERE kind = 'symbol'"
        ),
        ["int Get()"]
    );
}

#[test]
fn calls_between_known_symbols_become_edges() {
    let s = store();
    let mut a = make_index("a1");
    let mut callee = a.symbols[0].clone();
    callee.id = "a.cs#Kham.Other".into();
    callee.name = "Other".into();
    a.calls[0].to = callee.id.clone();
    a.symbols.push(callee);
    a.files = vec!["a.cs".into()];
    let (_, report) = ingest(&s, 1, &a);
    assert_eq!(report.skipped_edges, 0);
    assert_eq!(
        strings(&s, "SELECT x.name || ' ' || e.kind || ' ' || e.confidence || ' ' || y.name FROM edge e JOIN node x ON x.id = e.src JOIN node y ON y.id = e.dst ORDER BY 1"),
        ["Get_a1 calls by-name Other", "a.cs contains high Get_a1", "a.cs contains high Other"]
    );
}

#[test]
fn submission_of_another_project_is_refused_and_nothing_is_stored() {
    let s = store_with_projects(&[(1, "his"), (2, "other")]);
    let a = make_index("a1");
    let id = submission(&s, 1, &a);
    assert!(ingest_index(&s, 2, id, &a)
        .unwrap_err()
        .to_string()
        .contains("not in project 2"));
    assert!(ingest_index(&s, 1, 999, &a).is_err());
    assert_eq!(count(&s, "SELECT count(*) FROM node"), 0);
}

#[test]
fn a_failure_midway_rolls_everything_back() {
    let s = store();
    ingest(&s, 1, &make_index("a1"));
    s.write(|c| {
        Ok(c.execute_batch(
            "CREATE TRIGGER boom BEFORE INSERT ON chunk BEGIN SELECT RAISE(ABORT, 'boom'); END",
        )?)
    })
    .unwrap();
    let mut b = make_index("b1");
    b.ancestors = vec!["a1".into()];
    let id = submission(&s, 1, &b);
    let err = ingest_index(&s, 1, id, &b).unwrap_err();
    assert!(err.to_string().contains("boom"), "{err}");
    assert_eq!(routes(&s), ["GET /api/a1"]);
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
            "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'Get_a1'"
        ),
        1
    );
}

/// The TS bound (5 s) in a release build; an unoptimised build gets room (and a loaded machine fails it, see the report).
fn budget_ms() -> u128 {
    if cfg!(debug_assertions) {
        30_000
    } else {
        5_000
    }
}

#[test]
fn twenty_thousand_symbols_and_calls_ingest_under_5000_ms() {
    let s = store();
    let mut idx = make_index("a1");
    let template = idx.symbols[0].clone();
    idx.symbols = (0..20000)
        .map(|i| Symbol {
            id: format!("f{}.cs#C.M{i}", i % 690),
            kind: "method".into(),
            name: format!("M{i}"),
            container: Some("C".into()),
            signature: format!("int M{i}(int a)"),
            body: Some(format!("{{ return a + {i}; }}")),
            attributes: vec!["HttpGet".into()],
            feature: Some("KB01".into()),
            module: Some("KB".into()),
            loc: ctxhub_core::format::Loc {
                file: format!("f{}.cs", i % 690),
                line: i,
                end_line: Some(i + 2),
            },
            ..template.clone()
        })
        .collect();
    idx.calls = (0..20000)
        .map(|i| ctxhub_core::format::Call {
            from: idx.symbols[i].id.clone(),
            to: idx.symbols[(i + 1) % 20000].id.clone(),
            resolution: "by-name".into(),
        })
        .collect();
    let t0 = std::time::Instant::now();
    ingest(&s, 1, &idx);
    let mut b = idx.clone();
    b.commit = "b1".into();
    b.ancestors = vec!["a1".into()];
    ingest(&s, 1, &b);
    let ms = t0.elapsed().as_millis();
    eprintln!("perf: two ingests of 20k symbols + 20k calls took {ms} ms");
    assert!(ms < budget_ms(), "{ms} ms");
    assert_eq!(kind_count(&s, "symbol"), 20000);
    assert_eq!(
        count(&s, "SELECT count(*) FROM edge WHERE kind = 'calls'"),
        20000
    );
}

const BUN_SCHEMA: &str = include_str!("fixtures/bun-schema.sql");

fn discovery_payload(ids: &[&str]) -> serde_json::Value {
    serde_json::json!({
        "version": 1, "producer": "ctxhub-louvain", "hub_threshold": 1,
        "nodes": ids.iter().map(|id| serde_json::json!({ "id": id, "label": id, "community": 0 })).collect::<Vec<_>>(),
        "edges": [], "communities": [{ "id": 0, "label": "all", "cohesion": 0.5, "node_count": ids.len(), "top_nodes": [] }],
    })
}

/// A Bun hub with one code-index submission (payload on disk, discovery graph in fs_*), one note chunk and one repo-doc/summary chunk.
fn bun_hub_with_payload() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let mut idx = make_index("a1");
    idx.repo = "api".into();
    idx.discovery_graph = Some(serde_json::from_value(discovery_payload(&["p1", "p2"])).unwrap());
    let payload = dir.path().join("submissions/1");
    std::fs::create_dir_all(&payload).unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&serde_json::to_vec(&idx).unwrap()).unwrap();
    std::fs::write(payload.join("index.json.gz"), gz.finish().unwrap()).unwrap();
    std::fs::write(payload.join("summary.md"), "tóm tắt repo").unwrap();

    let c = Connection::open(dir.path().join("hub.sqlite")).unwrap();
    c.execute_batch(BUN_SCHEMA).unwrap();
    c.execute_batch(
        "INSERT INTO projects(id, slug, name, default_branch) VALUES (1, 'his', 'HIS', 'main');
         INSERT INTO submissions(id, project_id, kind, repo, branch, \"commit\", payload_path) VALUES
           (1, 1, 'code-index', 'api', 'main', 'a1', 'submissions/1'), (2, 1, 'session-note', 'api', 'main', 'a1', NULL);
         INSERT INTO repo_state(project_id, repo, branch, submission_id, \"commit\") VALUES (1, 'api', 'main', 1, 'a1');
         INSERT INTO chunks(submission_id, project_id, file, heading, text, features_json, line, origin) VALUES
           (1, 1, 'docs/old.md', 'Cũ', 'old repo doc', '[]', 1, 'repo-doc'), (1, 1, 'summary.md', '', 'old summary', '[]', 1, 'summary'),
           (2, 1, 'note.md', '', 'lam do dang', '[]', 1, 'note');
         INSERT INTO fs_community(submission_id, project_id, community_id, label, cohesion, node_count, top_nodes_json) VALUES (1, 1, 0, 'Billing', 0.5, 3, '[]');
         INSERT INTO fs_node(submission_id, project_id, node_id, label, file, line, kind, community_id, degree, search_text) VALUES
           (1, 1, 'n1', 'InvoiceService', 'a.cs', 1, 'code', 0, 1, 'invoice service'), (1, 1, 'n2', 'PayInvoice', 'a.cs', 2, 'code', 0, 1, 'pay invoice'),
           (1, 1, 'n3', 'Receipt', 'b.cs', 1, 'code', 0, 1, 'receipt');",
    )
    .unwrap();
    dir
}

fn dump(s: &Store) -> Vec<String> {
    strings(
        s,
        "SELECT 'node ' || kind || ' ' || key FROM node UNION ALL SELECT 'chunk ' || origin || ' ' || file || ' ' || text FROM chunk
         UNION ALL SELECT 'edge ' || kind || ' ' || count(*) FROM edge GROUP BY kind ORDER BY 1",
    )
}

#[test]
fn migrate_brings_back_repo_doc_and_summary_chunks_and_keeps_the_converted_discovery_graph() {
    let dir = bun_hub_with_payload();
    let report = migrate_from_bun(dir.path(), &IngestReingest).unwrap();
    assert_eq!((report.discovery_nodes, report.reingested), (3, 1));
    let s = Store::open(&dir.path().join("hub.sqlite")).unwrap();
    // The index came back from the payload: its repo-doc chunk and the summary from summary.md, not the stale Bun rows.
    assert_eq!(
        strings(
            &s,
            "SELECT origin || '|' || file || '|' || text FROM chunk ORDER BY origin"
        ),
        [
            "note|note.md|lam do dang",
            "repo-doc|docs/kham.md|tài liệu a1",
            "summary|summary.md|tóm tắt repo"
        ]
    );
    assert_eq!(kind_count(&s, "endpoint"), 1);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'Get_a1'"
        ),
        1
    );
    // The discovery graph is the converted fs_* one, not the payload's (p1, p2).
    assert_eq!(
        strings(
            &s,
            "SELECT key FROM node WHERE key LIKE 'discovery:%' ORDER BY key"
        ),
        ["discovery:n1", "discovery:n2", "discovery:n3"]
    );
    assert_eq!(count(&s, "SELECT count(*) FROM community"), 1);
    assert_eq!(count(&s, "SELECT user_version FROM pragma_user_version"), 2);

    // Reingesting again (a migration that failed half way is run again) changes nothing.
    let before = dump(&s);
    IngestReingest
        .reingest(&s, 1, &dir.path().join("submissions/1"), true)
        .unwrap();
    assert_eq!(dump(&s), before);
    // Without skip_discovery the payload's own graph replaces the converted one.
    IngestReingest
        .reingest(&s, 1, &dir.path().join("submissions/1"), false)
        .unwrap();
    assert_eq!(
        strings(
            &s,
            "SELECT key FROM node WHERE key LIKE 'discovery:%' ORDER BY key"
        ),
        ["discovery:p1", "discovery:p2"]
    );
    assert_eq!(count(&s, "SELECT count(*) FROM chunk"), 3);
}

/// Fails the re-ingest of one submission the first time it is asked, then re-ingests for real.
struct FailOnce {
    id: i64,
    failed: std::sync::atomic::AtomicBool,
}

impl Reingest for FailOnce {
    fn reingest(
        &self,
        store: &Store,
        submission_id: i64,
        payload: &std::path::Path,
        skip_discovery: bool,
    ) -> anyhow::Result<()> {
        if submission_id == self.id && !self.failed.swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            anyhow::bail!("re-ingest of {submission_id} failed (test)");
        }
        IngestReingest.reingest(store, submission_id, payload, skip_discovery)
    }
}

#[test]
fn migrate_run_again_after_a_failed_reingest_keeps_the_converted_discovery_graph() {
    let dir = bun_hub_with_payload();
    // A second repo whose re-ingest fails on the first run; it sorts after api, so api's converted graph is already in place.
    let mut web = make_index("b1");
    web.repo = "web".into();
    let payload = dir.path().join("submissions/3");
    std::fs::create_dir_all(&payload).unwrap();
    std::fs::write(payload.join("index.json.gz"), common::gz(&web)).unwrap();
    let c = Connection::open(dir.path().join("hub.sqlite")).unwrap();
    c.execute_batch(
        "INSERT INTO submissions(id, project_id, kind, repo, branch, \"commit\", payload_path) VALUES (3, 1, 'code-index', 'web', 'main', 'b1', 'submissions/3');
         INSERT INTO repo_state(project_id, repo, branch, submission_id, \"commit\") VALUES (1, 'web', 'main', 3, 'b1');
         INSERT INTO fs_edge(submission_id, project_id, src, dst, relation, confidence, weight) VALUES (1, 1, 'n1', 'n2', 'calls', 'EXTRACTED', 1.0);",
    )
    .unwrap();
    drop(c);
    let graph = |s: &Store| {
        strings(
            s,
            "SELECT 'node ' || key || ' ' || name FROM node WHERE substr(key, 1, 10) = 'discovery:'
             UNION ALL SELECT 'community ' || label || ' ' || size FROM community
             UNION ALL SELECT 'edge ' || a.key || '>' || b.key FROM edge e JOIN node a ON a.id = e.src JOIN node b ON b.id = e.dst
               WHERE substr(a.key, 1, 10) = 'discovery:' ORDER BY 1",
        )
    };

    let reingest = FailOnce {
        id: 3,
        failed: Default::default(),
    };
    let err = migrate_from_bun(dir.path(), &reingest).unwrap_err();
    assert!(
        format!("{err:#}").contains("re-ingest submission 3"),
        "{err:#}"
    );
    let s = Store::open(&dir.path().join("hub.sqlite")).unwrap();
    let converted = graph(&s);
    assert!(
        converted.contains(&"node discovery:n1 InvoiceService".to_string()),
        "{converted:?}"
    );
    drop(s);

    let report = migrate_from_bun(dir.path(), &reingest).unwrap();
    assert_eq!(report.reingested, 2);
    let s = Store::open(&dir.path().join("hub.sqlite")).unwrap();
    assert_eq!(
        graph(&s),
        converted,
        "the run again keeps the converted graph, not the payload's p1, p2"
    );
    assert_eq!(count(&s, "SELECT user_version FROM pragma_user_version"), 2);
}

// ---- the submit wrapper: ancestry, payload files, rejections, pruning (ingestCodeIndex of tests/server-ingest.test.ts) ----

fn hub() -> (Store, tempfile::TempDir, ctxhub_store::auth::User) {
    let s = store();
    let u = new_user(&s, "hai", Role::Dev);
    (s, tempfile::tempdir().unwrap(), u)
}

fn with_ancestors(commit: &str, ancestors: &[&str]) -> IndexJson {
    let mut i = make_index(commit);
    i.ancestors = ancestors.iter().map(|a| a.to_string()).collect();
    i
}

fn expect_nothing_stored(s: &Store, dir: &std::path::Path) {
    for t in ["submissions", "repo_state", "chunk", "node"] {
        assert_eq!(count(s, &format!("SELECT count(*) FROM {t}")), 0, "{t}");
    }
    assert!(!dir.join("submissions").exists());
}

#[test]
fn first_submission_is_replaced_stores_rows_files_and_meta() {
    use ctxhub_store::submit::IngestStatus;
    let (s, dir, user) = hub();
    let r = submit(&s, dir.path(), &user, "his", &make_index("a1"), "Tóm tắt").unwrap();
    assert_eq!(r.status, IngestStatus::Replaced);
    assert_eq!(r.warnings, ["x.cs: parse_error"]);
    assert_eq!(routes(&s), ["GET /api/a1"]);
    let (kind, submitter, commit, divergent, summary, meta, engine): (String, i64, String, i64, String, String, String) = s
        .read(|c| {
            Ok(c.query_row(
                "SELECT kind, submitter_id, \"commit\", divergent, summary, meta_json, engine_version FROM submissions WHERE id = ?1",
                [r.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
            )?)
        })
        .unwrap();
    assert_eq!(
        (
            kind.as_str(),
            submitter,
            commit.as_str(),
            divergent,
            summary.as_str(),
            engine.as_str()
        ),
        (
            "code-index",
            user.id,
            "a1",
            0,
            "Tóm tắt",
            concat!("rust-", env!("CARGO_PKG_VERSION"))
        )
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&meta).unwrap(),
        serde_json::json!({ "warnings": 1, "conventions": "Dùng MediatR", "indexed_at": "2026-10-27T00:00:00Z" })
    );
    let payload = dir.path().join("submissions").join(r.id.to_string());
    assert!(payload.join("index.json.gz").exists());
    assert_eq!(
        std::fs::read_to_string(payload.join("summary.md")).unwrap(),
        "Tóm tắt"
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM repo_state WHERE \"commit\" = 'a1'"
        ),
        1
    );
    assert_eq!(
        count(
            &s,
            &format!(
                "SELECT count(*) FROM repo_state WHERE submission_id = {}",
                r.id
            )
        ),
        1
    );
    assert_eq!(
        strings(&s, "SELECT DISTINCT rsk FROM node").join(","),
        "1|his-server|main"
    );
    for kind in [
        "feature",
        "handler",
        "service",
        "entity",
        "migration",
        "report",
        "test",
        "symbol",
        "commit",
    ] {
        assert_eq!(kind_count(&s, kind), 1, "{kind}");
    }
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'Get_a1'"
        ),
        1
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM commit_fts WHERE commit_fts MATCH 'a1'"
        ),
        1
    );
}

#[test]
fn descendant_replaces_data_and_resubmitting_the_ancestor_is_stale_and_changes_nothing() {
    use ctxhub_store::submit::IngestStatus;
    let (s, dir, user) = hub();
    submit(&s, dir.path(), &user, "his", &make_index("a1"), "s").unwrap();
    let b = submit(
        &s,
        dir.path(),
        &user,
        "his",
        &with_ancestors("b1", &["a1"]),
        "s",
    )
    .unwrap();
    assert_eq!(b.status, IngestStatus::Replaced);
    assert_eq!(routes(&s), ["GET /api/b1"]);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'Get_a1'"
        ),
        0
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'Get_b1'"
        ),
        1
    );
    let chunks = count(&s, "SELECT count(*) FROM chunk");
    let a = submit(&s, dir.path(), &user, "his", &make_index("a1"), "s").unwrap();
    assert_eq!(a.status, IngestStatus::Stale);
    assert_eq!(routes(&s), ["GET /api/b1"]);
    assert_eq!(kind_count(&s, "symbol"), 1);
    assert_eq!(count(&s, "SELECT count(*) FROM chunk"), chunks);
    assert_eq!(
        strings(&s, "SELECT \"commit\" || submission_id FROM repo_state"),
        [format!("b1{}", b.id)]
    );
    assert_eq!(count(&s, "SELECT count(*) FROM submissions"), 3);
}

#[test]
fn unrelated_history_is_replaced_with_divergent_1() {
    use ctxhub_store::submit::IngestStatus;
    let (s, dir, user) = hub();
    submit(&s, dir.path(), &user, "his", &make_index("a1"), "s").unwrap();
    submit(
        &s,
        dir.path(),
        &user,
        "his",
        &with_ancestors("b1", &["a1"]),
        "s",
    )
    .unwrap();
    let c = submit(
        &s,
        dir.path(),
        &user,
        "his",
        &with_ancestors("c1", &["a1"]),
        "s",
    )
    .unwrap();
    assert_eq!(c.status, IngestStatus::Divergent);
    assert_eq!(routes(&s), ["GET /api/c1"]);
    assert_eq!(
        count(
            &s,
            &format!("SELECT divergent FROM submissions WHERE id = {}", c.id)
        ),
        1
    );
    assert_eq!(strings(&s, "SELECT \"commit\" FROM repo_state"), ["c1"]);
}

#[test]
fn same_commit_resubmitted_is_replaced_not_divergent() {
    use ctxhub_store::submit::IngestStatus;
    let (s, dir, user) = hub();
    submit(&s, dir.path(), &user, "his", &make_index("a1"), "s").unwrap();
    let mut again = make_index("a1");
    again.endpoints.clear();
    let r = submit(&s, dir.path(), &user, "his", &again, "s").unwrap();
    assert_eq!(r.status, IngestStatus::Replaced);
    assert!(routes(&s).is_empty());
    assert_eq!(
        count(
            &s,
            &format!("SELECT divergent FROM submissions WHERE id = {}", r.id)
        ),
        0
    );
}

#[test]
fn another_branch_keeps_its_own_data_through_the_wrapper() {
    let (s, dir, user) = hub();
    submit(&s, dir.path(), &user, "his", &make_index("a1"), "s").unwrap();
    let mut dev = make_index("d1");
    dev.branch = "dev".into();
    submit(&s, dir.path(), &user, "his", &dev, "s").unwrap();
    assert_eq!(routes(&s), ["GET /api/a1", "GET /api/d1"]);
}

#[test]
fn repo_docs_are_replaced_summaries_kept_stale_inserts_nothing() {
    let (s, dir, user) = hub();
    let a = submit(
        &s,
        dir.path(),
        &user,
        "his",
        &make_index("a1"),
        "tóm tắt một",
    )
    .unwrap();
    let b = submit(
        &s,
        dir.path(),
        &user,
        "his",
        &with_ancestors("b1", &["a1"]),
        "tóm tắt hai",
    )
    .unwrap();
    assert_eq!(
        strings(&s, "SELECT submission_id || '|' || origin || '|' || file || '|' || heading || '|' || line || '|' || text FROM chunk ORDER BY id"),
        [
            format!("{}|summary|summary.md||1|tóm tắt một", a.id),
            format!("{}|repo-doc|docs/kham.md|Khám|1|tài liệu b1", b.id),
            format!("{}|summary|summary.md||1|tóm tắt hai", b.id),
        ]
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM chunk_fts WHERE chunk_fts MATCH 'a1'"
        ),
        0
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM chunk_fts WHERE chunk_fts MATCH 'b1'"
        ),
        1
    );
    assert_eq!(count(&s, "SELECT count(*) FROM chunk_fts"), 3);
    submit(
        &s,
        dir.path(),
        &user,
        "his",
        &make_index("a1"),
        "tóm tắt cũ",
    )
    .unwrap();
    assert_eq!(count(&s, "SELECT count(*) FROM chunk"), 3);
}

const SECRET: &str = "supersecret123";

#[test]
fn a_secret_anywhere_in_the_index_or_the_summary_is_422_secret_found_and_nothing_is_stored() {
    let base = make_index("a1");
    let cases: Vec<(&str, IndexJson, Option<String>)> = {
        let mut v = vec![];
        let mut i = base.clone();
        i.handlers[0].body = Some(format!("var password = \"{SECRET}\";"));
        v.push(("handler body", i, None));
        let mut i = base.clone();
        i.symbols[0].body = Some(format!("{{ password = \"{SECRET}\"; }}"));
        v.push(("symbol body", i, None));
        let mut i = base.clone();
        i.symbols[0].signature = format!("void Login(string password = \"{SECRET}\")");
        v.push(("signature default", i, None));
        let mut i = base.clone();
        i.endpoints[0].route = format!("/api/login?token={SECRET}");
        v.push(("route", i, None));
        let mut i = base.clone();
        i.commits[0].message = format!("set password={SECRET}");
        v.push(("commit message", i, None));
        let mut i = base.clone();
        i.migrations[0].statements = vec![format!("INSERT INTO cfg VALUES ('password={SECRET}')")];
        v.push(("migration statement", i, None));
        let mut i = base.clone();
        i.docs[0].text = format!("api_key: {SECRET}");
        v.push(("doc text", i, None));
        v.push((
            "summary",
            base.clone(),
            Some(format!("Mật khẩu: password={SECRET}")),
        ));
        v
    };
    for (field, idx, summary) in cases {
        let (s, dir, user) = hub();
        let err = submit(
            &s,
            dir.path(),
            &user,
            "his",
            &idx,
            summary.as_deref().unwrap_or("Tóm tắt"),
        )
        .unwrap_err();
        assert_eq!(
            http_error(&err),
            (422, "secret_found".to_string()),
            "{field}"
        );
        assert!(!format!("{err:?}").contains(SECRET), "{field}");
        expect_nothing_stored(&s, dir.path());
    }
}

#[test]
fn redaction_markers_are_not_secrets() {
    use ctxhub_store::submit::IngestStatus;
    let (s, dir, user) = hub();
    let mut i = make_index("a1");
    i.symbols[0].body = Some("{\n/* [ctxhub: redacted password_assign] */\n}".into());
    i.docs[0].text = "[ctxhub: redacted password_assign]".into();
    assert_eq!(
        submit(
            &s,
            dir.path(),
            &user,
            "his",
            &i,
            "[ctxhub: redacted bearer]"
        )
        .unwrap()
        .status,
        IngestStatus::Replaced
    );
}

#[test]
fn engine_major_mismatch_is_422_engine_version_mismatch() {
    let (s, dir, user) = hub();
    let mut i = make_index("a1");
    i.engine_version = "9.0.0".into();
    assert_eq!(
        http_error(&submit(&s, dir.path(), &user, "his", &i, "s").unwrap_err()),
        (422, "engine_version_mismatch".to_string())
    );
    expect_nothing_stored(&s, dir.path());
}

#[test]
fn unknown_project_is_404_project_not_found() {
    let (s, dir, user) = hub();
    assert_eq!(
        http_error(&submit(&s, dir.path(), &user, "nope", &make_index("a1"), "s").unwrap_err()),
        (404, "project_not_found".to_string())
    );
    expect_nothing_stored(&s, dir.path());
}

#[test]
fn malformed_gzip_json_or_header_is_422_invalid_index() {
    let (s, dir, user) = hub();
    let call = |gz: &[u8]| {
        ctxhub_store::submit::ingest_code_index(
            &s,
            dir.path(),
            &ctxhub_store::submit::CodeIndexSubmission {
                user_id: user.id,
                project: "his",
                index_gz: gz,
                summary: "",
            },
        )
    };
    let invalid = (422, "invalid_index".to_string());
    assert_eq!(http_error(&call(b"not gzip").unwrap_err()), invalid);
    assert_eq!(
        http_error(&call(&gz_bytes(b"{not json")).unwrap_err()),
        invalid
    );
    for k in ["engine_version", "repo", "branch", "commit", "ancestors"] {
        let mut v = serde_json::to_value(make_index("a1")).unwrap();
        v.as_object_mut().unwrap().remove(k);
        assert_eq!(
            http_error(&call(&gz_bytes(&serde_json::to_vec(&v).unwrap())).unwrap_err()),
            invalid,
            "{k}"
        );
    }
    let mut v = serde_json::to_value(make_index("a1")).unwrap();
    v["ancestors"] = serde_json::json!("a1");
    assert_eq!(
        http_error(&call(&gz_bytes(&serde_json::to_vec(&v).unwrap())).unwrap_err()),
        invalid
    );
    let mut v = serde_json::to_value(make_index("a1")).unwrap();
    v["symbols"] = serde_json::json!([{ "name": "x" }]);
    assert_eq!(
        http_error(&call(&gz_bytes(&serde_json::to_vec(&v).unwrap())).unwrap_err()),
        invalid
    );
    expect_nothing_stored(&s, dir.path());
}

#[test]
fn payload_write_failure_rolls_back_everything_earlier_data_and_ancestry_stay_intact() {
    use ctxhub_store::submit::IngestStatus;
    let (s, dir, user) = hub();
    submit(&s, dir.path(), &user, "his", &make_index("a1"), "s").unwrap();
    let b = submit(
        &s,
        dir.path(),
        &user,
        "his",
        &with_ancestors("b1", &["a1"]),
        "s",
    )
    .unwrap();
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, "a file, not a directory").unwrap();
    assert!(submit(
        &s,
        &blocker,
        &user,
        "his",
        &with_ancestors("c1", &["a1", "b1"]),
        "s"
    )
    .is_err());

    assert_eq!(count(&s, "SELECT count(*) FROM submissions"), 2);
    assert_eq!(routes(&s), ["GET /api/b1"]);
    assert_eq!(
        strings(&s, "SELECT name FROM node WHERE kind = 'symbol'"),
        ["Get_b1"]
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'Get_b1'"
        ),
        1
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'Get_c1'"
        ),
        0
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM commit_fts WHERE commit_fts MATCH 'b1'"
        ),
        1
    );
    assert_eq!(
        strings(
            &s,
            "SELECT submission_id || '|' || \"commit\" || '|' || ancestors_json FROM repo_state"
        ),
        [format!("{}|b1|[\"a1\"]", b.id)]
    );
    assert_eq!(
        strings(
            &s,
            "SELECT submission_id || '|' || text FROM chunk WHERE origin = 'repo-doc'"
        ),
        [format!("{}|tài liệu b1", b.id)]
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM chunk_fts WHERE chunk_fts MATCH 'b1'"
        ),
        1
    );
    assert_eq!(
        submit(&s, dir.path(), &user, "his", &make_index("a1"), "s")
            .unwrap()
            .status,
        IngestStatus::Stale
    );
}

#[test]
fn a_transaction_failing_after_the_payload_was_written_removes_the_files() {
    let (s, dir, user) = hub();
    s.write(|c| Ok(c.execute_batch("CREATE TRIGGER boom BEFORE INSERT ON repo_state BEGIN SELECT RAISE(ABORT, 'boom'); END")?)).unwrap();
    let err = submit(&s, dir.path(), &user, "his", &make_index("a1"), "s").unwrap_err();
    assert!(format!("{err:?}").contains("boom"));
    assert_eq!(count(&s, "SELECT count(*) FROM submissions"), 0);
    assert_eq!(count(&s, "SELECT count(*) FROM node"), 0);
    assert!(!dir.path().join("submissions/1").exists());
}

fn submit_many(n: usize) -> (Store, tempfile::TempDir, Vec<i64>) {
    let (s, dir, user) = hub();
    let ids = (0..n)
        .map(|i| {
            let prev = if i > 0 {
                vec![format!("c{}", i - 1)]
            } else {
                vec![]
            };
            let mut idx = make_index(&format!("c{i}"));
            idx.ancestors = prev;
            submit(&s, dir.path(), &user, "his", &idx, "s").unwrap().id
        })
        .collect();
    (s, dir, ids)
}

#[test]
fn twenty_submissions_keep_every_payload() {
    let (s, _dir, _) = submit_many(20);
    assert_eq!(count(&s, "SELECT count(*) FROM submissions WHERE payload_pruned = 0 AND payload_path IS NOT NULL"), 20);
}

#[test]
fn the_21st_submission_prunes_the_oldest_payload_only() {
    let (s, dir, ids) = submit_many(21);
    assert_eq!(strings(&s, "SELECT payload_pruned || '|' || coalesce(payload_path, 'NULL') FROM submissions ORDER BY id LIMIT 1"), ["1|NULL"]);
    assert!(!dir
        .path()
        .join("submissions")
        .join(ids[0].to_string())
        .exists());
    for id in &ids[1..] {
        assert_eq!(
            count(
                &s,
                &format!("SELECT payload_pruned FROM submissions WHERE id = {id}")
            ),
            0
        );
        assert!(dir
            .path()
            .join("submissions")
            .join(id.to_string())
            .join("index.json.gz")
            .exists());
    }
    assert_eq!(count(&s, "SELECT count(*) FROM submissions"), 21);
}

#[test]
fn the_wrapper_payload_is_what_migrate_reingests() {
    // A submission written by the wrapper can be re-read by IngestReingest from its payload folder.
    let (s, dir, user) = hub();
    let r = submit(&s, dir.path(), &user, "his", &make_index("a1"), "tóm tắt").unwrap();
    let before = strings(&s, "SELECT kind || key FROM node ORDER BY 1");
    IngestReingest
        .reingest(
            &s,
            r.id,
            &dir.path().join("submissions").join(r.id.to_string()),
            false,
        )
        .unwrap();
    assert_eq!(
        strings(&s, "SELECT kind || key FROM node ORDER BY 1"),
        before
    );
    assert_eq!(
        count(&s, "SELECT count(*) FROM chunk WHERE origin = 'summary'"),
        1
    );
}

#[test]
fn a_sqlite_error_in_the_owner_check_surfaces_as_itself() {
    let s = store();
    let id = submission(&s, 1, &make_index("a1"));
    s.write(|c| Ok(c.execute_batch("DROP TABLE submissions")?))
        .unwrap();
    let e = ingest_index(&s, 1, id, &make_index("a1")).unwrap_err();
    assert!(!e.to_string().contains("is not in project"), "{e}");
    assert!(e.to_string().contains("submissions"), "{e}");
}

#[test]
fn a_prune_failure_after_commit_does_not_fail_the_stored_submission() {
    let s = store();
    let dir = tempfile::tempdir().unwrap();
    let user = new_user(&s, "dev1", Role::Dev);
    s.write(|c| Ok(c.execute_batch("CREATE TRIGGER no_prune BEFORE UPDATE OF payload_pruned ON submissions BEGIN SELECT RAISE(ABORT, 'boom'); END")?)).unwrap();
    let mut last = 0;
    for i in 0..=ctxhub_store::submit::KEEP_PAYLOADS {
        last = submit(
            &s,
            dir.path(),
            &user,
            "his",
            &make_index(&format!("c{i}")),
            "s",
        )
        .expect("stored, whatever the pruning does")
        .id;
    }
    assert_eq!(
        count(
            &s,
            &format!("SELECT count(*) FROM submissions WHERE id = {last}")
        ),
        1
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM submissions WHERE payload_pruned = 1"
        ),
        0,
        "the trigger blocked every prune"
    );
}
