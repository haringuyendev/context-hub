//! Cases of the Bun-to-unified migration (migrate.rs) on a hub built from the Bun DDL (tests/fixtures/bun-schema.sql).
use anyhow::Result;
use ctxhub_store::migrate::{migrate_from_bun, MigrateReport, Reingest};
use ctxhub_store::Store;
use rusqlite::types::Value;
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const BUN_SCHEMA: &str = include_str!("fixtures/bun-schema.sql");

/// Records the calls instead of ingesting anything.
#[derive(Default)]
struct FakeReingest {
    calls: Mutex<Vec<(i64, PathBuf, bool)>>,
}

impl Reingest for FakeReingest {
    fn reingest(
        &self,
        _store: &Store,
        submission_id: i64,
        payload: &Path,
        skip_discovery: bool,
    ) -> Result<()> {
        self.calls
            .lock()
            .unwrap()
            .push((submission_id, payload.to_path_buf(), skip_discovery));
        Ok(())
    }
}

/// A data dir with a Bun-shaped hub.sqlite holding one project and the given submissions.
fn bun_hub() -> (tempfile::TempDir, Connection) {
    let dir = tempfile::tempdir().unwrap();
    let c = Connection::open(dir.path().join("hub.sqlite")).unwrap();
    c.execute_batch(BUN_SCHEMA).unwrap();
    c.execute(
        "INSERT INTO projects(id, slug, name, default_branch) VALUES (1, 'his', 'HIS', 'main')",
        [],
    )
    .unwrap();
    (dir, c)
}

fn add_submission(c: &Connection, id: i64, kind: &str, repo: &str, payload: Option<&str>) {
    c.execute(
        "INSERT INTO submissions(id, project_id, kind, repo, branch, \"commit\", payload_path) VALUES (?1, 1, ?2, ?3, 'main', 'c', ?4)",
        rusqlite::params![id, kind, repo, payload],
    )
    .unwrap();
}

fn count(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn table_exists(c: &Connection, name: &str) -> bool {
    count(
        c,
        &format!("SELECT count(*) FROM sqlite_master WHERE name = '{name}'"),
    ) == 1
}

/// Every row of a table as text, ordered by the first column.
fn dump(c: &Connection, table: &str) -> Vec<String> {
    let mut q = c
        .prepare(&format!("SELECT * FROM {table} ORDER BY 1, 2"))
        .unwrap();
    let n = q.column_count();
    let rows = q
        .query_map([], |r| {
            Ok((0..n)
                .map(|i| format!("{:?}", r.get::<_, Value>(i).unwrap()))
                .collect::<Vec<_>>()
                .join("|"))
        })
        .unwrap();
    rows.map(|r| r.unwrap()).collect()
}

fn reopen(dir: &Path) -> Connection {
    Connection::open(dir.join("hub.sqlite")).unwrap()
}

#[test]
fn refuses_while_bun_server_holds_db() {
    let (dir, _c) = bun_hub();
    let holder = reopen(dir.path());
    holder.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let err = migrate_from_bun(dir.path(), &FakeReingest::default()).unwrap_err();
    assert!(err.to_string().contains("dừng server"), "{err}");
    let backups = std::fs::read_dir(dir.path())
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("backup-")
        })
        .count();
    assert_eq!(backups, 0, "nothing is written when the hub is in use");
}

#[test]
fn backs_up_before_changing() {
    let (dir, c) = bun_hub();
    add_submission(&c, 1, "code-index", "api", Some("submissions/1"));
    c.execute(
        "INSERT INTO features(repo_state_key, code) VALUES ('1|api|main', 'F1')",
        [],
    )
    .unwrap();
    // VACUUM INTO is what the backup uses and is deterministic, so a copy made now must match the backup byte for byte.
    let reference = dir.path().join("reference.sqlite");
    c.execute("VACUUM INTO ?1", [reference.to_string_lossy().as_ref()])
        .unwrap();
    drop(c);

    let report = migrate_from_bun(dir.path(), &FakeReingest::default()).unwrap();
    assert!(report
        .backup
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("backup-"));
    assert_eq!(report.backup.parent().unwrap(), dir.path());
    let saved = std::fs::read(report.backup.join("hub.sqlite")).unwrap();
    assert_eq!(saved, std::fs::read(&reference).unwrap());
    assert_eq!(
        count(
            &Connection::open(report.backup.join("hub.sqlite")).unwrap(),
            "SELECT count(*) FROM features"
        ),
        1
    );
}

#[test]
fn keeps_user_tables() {
    let (dir, c) = bun_hub();
    c.execute_batch(
        "INSERT INTO users(id, name, role, token_hash) VALUES (1, 'an', 'ba', 'h1'), (2, 'binh', 'dev', 'h2');
         INSERT INTO submissions(id, project_id, kind, repo, branch, \"commit\") VALUES
           (1, 1, 'knowledge', '', 'main', 'c'), (2, 1, 'knowledge', '', 'main', 'c'), (3, 1, 'knowledge', '', 'main', 'c'),
           (4, 1, 'work-note', 'api', 'main', 'c'), (5, 1, 'work-note', 'api', 'main', 'c');
         INSERT INTO knowledge(submission_id, project_id, repo, key, version, kind, title, body, status, refs_json) VALUES
           (1, 1, '', 'k1', 1, 'decision', 'T1', 'B1', 'superseded', '[]'),
           (2, 1, '', 'k1', 2, 'decision', 'T1b', 'B1b', 'active', '[]'),
           (3, 1, 'api', 'k2', 1, 'fact', 'T2', 'B2', 'active', '[{\"kind\":\"file\"}]');
         INSERT INTO work_notes(submission_id, session_id, auto, dirty, refs_json) VALUES (4, 's1', 0, 0, '[]'), (5, 's2', 1, 1, '[]');
         INSERT INTO session(id, agent_session, agent, project_id, repo, branch, head, started_at, last_at)
           VALUES (1, 'sess', 'claude-code', 1, 'api', 'main', 'h', 't0', 't1');
         INSERT INTO session_record(id, session_id, seq, kind, label, text, at, received_at) VALUES
           (1, 1, 1, 'prompt', 'p', 'xin chao', 't0', 't0'), (2, 1, 2, 'note', 'n', NULL, 't1', 't1');",
    )
    .unwrap();
    let tables = [
        "users",
        "projects",
        "knowledge",
        "work_notes",
        "session",
        "session_record",
        "submissions",
    ];
    let before: Vec<Vec<String>> = tables.iter().map(|t| dump(&c, t)).collect();
    drop(c);

    let report = migrate_from_bun(dir.path(), &FakeReingest::default()).unwrap();

    let c = reopen(dir.path());
    for (t, rows) in tables.iter().zip(before) {
        assert_eq!(dump(&c, t), rows, "{t}");
    }
    assert_eq!(count(&c, "SELECT count(*) FROM users"), 2);
    assert_eq!(count(&c, "SELECT count(*) FROM knowledge"), 3);
    assert_eq!(count(&c, "PRAGMA user_version"), 2);
    for t in [
        "users",
        "projects",
        "submissions",
        "knowledge",
        "work_notes",
        "session",
        "session_record",
        "candidate",
    ] {
        assert!(
            report.kept_tables.contains(&t.to_string()),
            "{t} in {:?}",
            report.kept_tables
        );
    }
}

#[test]
fn drops_derived_tables() {
    let (dir, _c) = bun_hub();
    migrate_from_bun(dir.path(), &FakeReingest::default()).unwrap();
    let c = reopen(dir.path());
    for t in [
        "features",
        "endpoints",
        "symbols",
        "commits",
        "files",
        "chunks",
        "chunks_fts",
        "feature_search",
        "g_file",
        "g_edge",
        "g_symbol_fts",
        "fs_meta",
        "fs_node",
        "fs_node_trigram",
    ] {
        assert!(!table_exists(&c, t), "{t} should be gone");
    }
    for t in ["node", "edge", "community", "chunk", "node_fts"] {
        assert!(table_exists(&c, t), "{t} should exist");
    }
}

#[test]
fn converts_fs_rows_directly() {
    let (dir, c) = bun_hub();
    // Bun files a discovery graph under kind 'discovery-graph' and always points a repo_state at it.
    add_submission(&c, 10, "discovery-graph", "api", None);
    c.execute("INSERT INTO repo_state(project_id, repo, branch, submission_id, \"commit\") VALUES (1, 'api', 'main', 10, 'c')", []).unwrap();
    c.execute_batch(
        "INSERT INTO fs_community(submission_id, project_id, community_id, label, cohesion, node_count, top_nodes_json) VALUES
           (10, 1, 0, 'Billing', 0.5, 3, '[\"n1\",\"n2\"]'), (10, 1, 1, 'Auth', 0.7, 2, '[]');
         INSERT INTO fs_node(submission_id, project_id, node_id, label, file, line, kind, community_id, degree, search_text) VALUES
           (10, 1, 'n1', 'InvoiceService', 'src/Invoice.cs', 12, 'class', 0, 2, 'invoice service'),
           (10, 1, 'n2', 'PayInvoice', 'src/Invoice.cs', 30, 'method', 0, 2, 'pay invoice'),
           (10, 1, 'n3', 'Receipt', 'src/Receipt.cs', 1, 'class', 0, 1, 'receipt'),
           (10, 1, 'n4', 'LoginController', 'src/Login.cs', 5, 'class', 1, 1, 'login controller'),
           (10, 1, 'n5', 'TokenStore', 'src/Token.cs', 9, 'class', 1, 1, 'token store');
         INSERT INTO fs_edge(submission_id, project_id, src, dst, relation, confidence, weight) VALUES
           (10, 1, 'n1', 'n2', 'contains', 'EXTRACTED', 1.0), (10, 1, 'n2', 'n3', 'calls', 'INFERRED', 0.5),
           (10, 1, 'n1', 'n3', 'references', 'EXTRACTED', 1.0), (10, 1, 'n4', 'n5', 'calls', 'EXTRACTED', 1.0);",
    )
    .unwrap();
    drop(c);

    let fake = FakeReingest::default();
    let report = migrate_from_bun(dir.path(), &fake).unwrap();

    assert_eq!(report.discovery_nodes, 5);
    assert!(
        fake.calls.lock().unwrap().is_empty(),
        "discovery rows are not re-ingested"
    );
    let c = reopen(dir.path());
    assert_eq!(count(&c, "SELECT count(*) FROM node"), 5);
    assert_eq!(count(&c, "SELECT count(*) FROM edge"), 4);
    assert_eq!(count(&c, "SELECT count(*) FROM community"), 2);
    assert_eq!(count(&c, "SELECT count(*) FROM node_fts"), 5);
    assert_eq!(count(&c, "SELECT count(*) FROM node_trigram"), 5);
    // label kept as name, community kept as the id of the community row with the same label
    let (name, file, line, rsk): (String, String, i64, String) = c
        .query_row(
            "SELECT name, file, line, rsk FROM node WHERE key = 'discovery:n4'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        (name.as_str(), file.as_str(), line, rsk.as_str()),
        ("LoginController", "src/Login.cs", 5, "1|api|main")
    );
    let label: String = c
        .query_row("SELECT c.label FROM node n JOIN community c ON c.id = json_extract(n.attrs, '$.community') WHERE n.key = 'discovery:n4'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(label, "Auth");
    assert_eq!(
        count(&c, "SELECT size FROM community WHERE label = 'Billing'"),
        3
    );
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM node WHERE key NOT LIKE 'discovery:%'"
        ),
        0
    );
    assert_eq!(ctxhub_store::migrate::DISCOVERY_KEY_PREFIX, "discovery:");
    let (cohesion, top): (f64, String) = c
        .query_row(
            "SELECT json_extract(attrs, '$.cohesion'), json_extract(attrs, '$.top_nodes') FROM community WHERE label = 'Billing'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((cohesion, top.as_str()), (0.5, "[\"n1\",\"n2\"]"));
    let calls: String = c
        .query_row("SELECT a.name || '>' || b.name FROM edge e JOIN node a ON a.id = e.src JOIN node b ON b.id = e.dst WHERE e.kind = 'calls' AND e.weight = 0.5", [], |r| r.get(0))
        .unwrap();
    assert_eq!(calls, "PayInvoice>Receipt");
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'invoice'"
        ),
        2
    );
}

#[test]
fn keeps_knowledge_and_note_chunks() {
    let (dir, c) = bun_hub();
    // the Bun hub (bun:sqlite) does not enforce foreign keys, which is how chunks outlive their submission
    c.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    add_submission(&c, 1, "code-index", "api", Some("submissions/1"));
    add_submission(&c, 2, "knowledge", "", None);
    add_submission(&c, 3, "work-note", "api", None);
    add_submission(&c, 4, "document", "api", None);
    add_submission(&c, 5, "knowledge", "", None);
    c.execute_batch(
        "INSERT INTO knowledge(submission_id, project_id, repo, key, version, kind, title, body, status, refs_json) VALUES
           (2, 1, '', 'k1', 1, 'decision', 'Quy tac', 'dung SQL Server cu', 'superseded', '[]'),
           (5, 1, '', 'k1', 2, 'decision', 'Quy tac', 'dung SQL Server', 'active', '[]');
         INSERT INTO chunks(submission_id, project_id, file, heading, text, features_json, line, origin) VALUES
           (1, 1, 'README.md', 'Intro', 'from the index', '[]', 1, 'repo-doc'),
           (1, 1, 'summary', '', 'index summary', '[]', NULL, 'summary'),
           (2, 1, 'k1', 'Quy tac', 'dung SQL Server cu', '[\"F1\"]', 1, 'knowledge'),
           (5, 1, 'k1', 'Quy tac', 'dung SQL Server', '[\"F1\"]', 1, 'knowledge'),
           (3, 1, 'note.md', '', 'lam do dang', '[]', 1, 'note'),
           (4, 1, 'spec.docx', 'Dac ta', 'tai lieu dac ta', '[]', 7, 'document'),
           (99, 1, 'note.md', '', 'note cua submission da xoa', '[]', 1, 'note'),
           (NULL, 1, 'spec.docx', '', 'doan khong co submission', '[]', 1, 'document');",
    )
    .unwrap();
    drop(c);

    let report = migrate_from_bun(dir.path(), &FakeReingest::default()).unwrap();
    // chunks whose submission is gone are dropped and counted
    assert_eq!(report.orphans_dropped, 2);

    let c = reopen(dir.path());
    let mut q = c.prepare("SELECT rsk, file, heading, text, features, line, origin, submission_id FROM chunk ORDER BY id").unwrap();
    let rows: Vec<String> = q
        .query_map([], |r| {
            Ok((0..8)
                .map(|i| format!("{:?}", r.get::<_, Value>(i).unwrap()))
                .collect::<Vec<_>>()
                .join("|"))
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(
        rows,
        [
            "Text(\"1|api|main\")|Text(\"note.md\")|Text(\"\")|Text(\"lam do dang\")|Text(\"[]\")|Integer(1)|Text(\"note\")|Integer(3)",
            "Text(\"1|api|main\")|Text(\"spec.docx\")|Text(\"Dac ta\")|Text(\"tai lieu dac ta\")|Text(\"[]\")|Integer(7)|Text(\"document\")|Integer(4)",
            // the chunk of the newest version, keyed as the write path keys it: "<project>|<scope>|" and the item's key
            "Text(\"1||\")|Text(\"k1\")|Text(\"Quy tac\")|Text(\"dung SQL Server\")|Text(\"[\\\"F1\\\"]\")|Integer(1)|Text(\"knowledge\")|Integer(5)",
        ]
    );
    // every migrated chunk keeps the submission that brought it
    assert_eq!(
        count(&c, "SELECT count(*) FROM chunk WHERE submission_id IS NULL"),
        0
    );
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM chunk_fts WHERE chunk_fts MATCH 'sql'"
        ),
        1
    );
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM chunk c JOIN chunk_fts f ON f.rowid = c.id"
        ),
        3
    );
    // no item has two chunks, and the gap query of the write path finds nothing to add
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM chunk WHERE origin = 'knowledge' AND file = 'k1'"
        ),
        1
    );
}

#[test]
fn migrated_note_knowledge_and_document_are_found_opened_and_survive_deleting_the_index() {
    use ctxhub_store::knowledge::KNOWLEDGE_GAP_SQL;
    use ctxhub_store::queries::common::Answer;
    use ctxhub_store::queries::memory::{recall, RecallQuery};
    use ctxhub_store::queries::search::{search, SearchKind, SearchOptions};
    use ctxhub_store::queries::source::get_source;
    use ctxhub_store::submissions::delete_submission;

    let (dir, c) = bun_hub();
    add_submission(&c, 1, "code-index", "api", Some("submissions/1"));
    add_submission(&c, 2, "knowledge", "", None);
    add_submission(&c, 3, "work-note", "api", None);
    add_submission(&c, 4, "document", "api", None);
    c.execute_batch(
        "INSERT INTO repo_state(project_id, repo, branch, submission_id, \"commit\") VALUES (1, 'api', 'main', 1, 'c');
         INSERT INTO knowledge(submission_id, project_id, repo, key, version, kind, title, body, status, refs_json) VALUES
           (2, 1, '', 'quy-tac-sql', 1, 'decision', 'Quy tac co so du lieu', 'bat buoc dung SQL Server cho moi dich vu', 'active', '[]');
         INSERT INTO work_notes(submission_id, session_id, auto, dirty, refs_json, sections_json) VALUES
           (3, 's1', 0, 0, '[]', '{\"doing\":\"lam do dang phan thanh toan\",\"done\":\"-\",\"decisions\":\"-\",\"abandoned\":\"-\",\"pointers\":\"-\",\"next\":\"-\"}');
         INSERT INTO chunks(submission_id, project_id, file, heading, text, features_json, line, origin) VALUES
           (2, 1, 'quy-tac-sql', 'Quy tac co so du lieu', 'bat buoc dung SQL Server cho moi dich vu', '[]', 1, 'knowledge'),
           (3, 1, 'note.md', '', 'lam do dang phan thanh toan', '[]', 1, 'note'),
           (4, 1, 'spec.docx', 'Dac ta', 'tai lieu dac ta thanh toan chuyen khoan', '[]', 7, 'document');",
    )
    .unwrap();
    drop(c);
    migrate_from_bun(dir.path(), &FakeReingest::default()).unwrap();
    let store = Store::open(&dir.path().join("hub.sqlite")).unwrap();

    let found = |query: &str, kind: SearchKind| -> Vec<ctxhub_store::queries::search::SearchHit> {
        store
            .read(|c| {
                match search(
                    c,
                    query,
                    &SearchOptions {
                        project: Some("his"),
                        kinds: vec![kind],
                        limit: None,
                        branch: None,
                    },
                )? {
                    Answer::Found(hits) => Ok(hits),
                    _ => Ok(Vec::new()),
                }
            })
            .unwrap()
    };
    let check = |when: &str| {
        for (query, kind) in [
            ("do dang", SearchKind::Note),
            ("SQL Server", SearchKind::Knowledge),
            ("chuyen khoan", SearchKind::Doc),
        ] {
            let hits = found(query, kind);
            assert!(!hits.is_empty(), "{when}: {query} finds nothing");
            // hub_get: the hit's source opens
            let text = store
                .read(|c| get_source(c, dir.path(), &hits[0].source))
                .unwrap();
            assert!(
                matches!(text, Answer::Found(_)),
                "{when}: {query} does not open: {text:?}"
            );
        }
        // recall by words (what the prompt hook does): the note and the knowledge item
        let items = store
            .read(|c| {
                recall(
                    c,
                    &RecallQuery {
                        project: "his",
                        repo: "api",
                        prompt: "tiep tuc phan thanh toan lam do dang",
                        exclude: &[],
                    },
                )
            })
            .unwrap();
        assert!(
            items.iter().any(|i| i.title.contains("note")
                || i.snippet.contains("do dang")
                || format!("{i:?}").contains("do dang")),
            "{when}: recall finds no note: {items:?}"
        );
    };
    check("after the migration");
    // the write path finds no gap: the migrated knowledge chunk is the item's chunk
    assert_eq!(
        store
            .read(|c| Ok(c
                .prepare(KNOWLEDGE_GAP_SQL)?
                .query_map(
                    rusqlite::params![None::<i64>, None::<String>, None::<String>],
                    |_| Ok(())
                )?
                .count()))
            .unwrap(),
        0
    );

    // deleting the index of the repo-branch clears its graph, not the notes and documents it was shown with
    delete_submission(&store, dir.path(), 1).unwrap();
    check("after deleting the index submission");
}

#[test]
fn reingests_latest_submission_per_repo_state() {
    let (dir, c) = bun_hub();
    for (id, repo) in [(1, "api"), (2, "api"), (3, "web"), (4, "web")] {
        add_submission(
            &c,
            id,
            "code-index",
            repo,
            Some(&format!("submissions/{id}")),
        );
    }
    c.execute_batch(
        "INSERT INTO repo_state(project_id, repo, branch, submission_id, \"commit\") VALUES (1, 'api', 'main', 2, 'c'), (1, 'web', 'main', 4, 'c');",
    )
    .unwrap();
    drop(c);

    let fake = FakeReingest::default();
    let report = migrate_from_bun(dir.path(), &fake).unwrap();

    assert_eq!(report.reingested, 2);
    let calls = fake.calls.lock().unwrap().clone();
    assert_eq!(
        calls,
        vec![
            (2, dir.path().join("submissions/2"), false),
            (4, dir.path().join("submissions/4"), false)
        ]
    );
}

#[test]
fn skips_discovery_only_for_repo_states_whose_graph_was_converted() {
    let (dir, c) = bun_hub();
    add_submission(&c, 1, "code-index", "api", Some("submissions/1"));
    add_submission(&c, 2, "code-index", "web", Some("submissions/2"));
    c.execute_batch(
        "INSERT INTO repo_state(project_id, repo, branch, submission_id, \"commit\") VALUES (1, 'api', 'main', 1, 'c'), (1, 'web', 'main', 2, 'c');
         INSERT INTO fs_community(submission_id, project_id, community_id, label, cohesion, node_count, top_nodes_json) VALUES (1, 1, 0, 'Billing', 0.5, 1, '[]');
         INSERT INTO fs_node(submission_id, project_id, node_id, label, file, line, kind, community_id, degree, search_text)
           VALUES (1, 1, 'n1', 'Invoice', 'a.cs', 1, 'class', 0, 0, 'invoice');",
    )
    .unwrap();
    drop(c);

    let fake = FakeReingest::default();
    let report = migrate_from_bun(dir.path(), &fake).unwrap();

    assert_eq!(report.discovery_nodes, 1);
    assert_eq!(
        fake.calls.lock().unwrap().clone(),
        vec![
            (1, dir.path().join("submissions/1"), true),
            (2, dir.path().join("submissions/2"), false)
        ]
    );
}

#[test]
fn second_run_is_noop() {
    let (dir, c) = bun_hub();
    add_submission(&c, 1, "code-index", "api", Some("submissions/1"));
    c.execute("INSERT INTO repo_state(project_id, repo, branch, submission_id, \"commit\") VALUES (1, 'api', 'main', 1, 'c')", []).unwrap();
    drop(c);

    let fake = FakeReingest::default();
    let first = migrate_from_bun(dir.path(), &fake).unwrap();
    assert_eq!(first.reingested, 1);
    let second = migrate_from_bun(dir.path(), &fake).unwrap();

    assert_eq!(second, MigrateReport::default());
    assert_eq!(fake.calls.lock().unwrap().len(), 1);
    let backups = std::fs::read_dir(dir.path())
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("backup-")
        })
        .count();
    assert_eq!(backups, 1);
}

#[test]
fn migrates_a_bun_hub_that_already_has_rust_written_chunks() {
    // A Rust server that opened the Bun file before the migration (review finding 1) created chunk/chunk_fts and wrote a note into them.
    let (dir, c) = bun_hub();
    add_submission(&c, 3, "work-note", "api", None);
    c.execute(
        "INSERT INTO chunks(submission_id, project_id, file, heading, text, features_json, line, origin) VALUES (3, 1, 'note.md', '', 'ghi chu cua bun', '[]', 1, 'note')",
        [],
    )
    .unwrap();
    drop(c);
    drop(Store::open(&dir.path().join("hub.sqlite")).unwrap());
    let c = reopen(dir.path());
    c.execute_batch(
        "INSERT INTO chunk(rsk, file, heading, text, features, line, origin, submission_id) VALUES ('1|api|main', 'rust.md', '', 'ghi chu cua rust', '[]', 1, 'note', 3);
         INSERT INTO chunk_fts(rowid, text, heading) SELECT id, text, heading FROM chunk;",
    )
    .unwrap();
    drop(c);

    migrate_from_bun(dir.path(), &FakeReingest::default()).unwrap();

    let c = reopen(dir.path());
    assert_eq!(count(&c, "SELECT count(*) FROM chunk"), 2);
    assert_eq!(count(&c, "SELECT count(*) FROM chunk_fts"), 2);
    for word in ["bun", "rust"] {
        assert_eq!(
            count(&c, &format!("SELECT count(*) FROM chunk_fts f JOIN chunk k ON k.id = f.rowid WHERE chunk_fts MATCH '{word}'")),
            1,
            "{word}"
        );
    }
}
