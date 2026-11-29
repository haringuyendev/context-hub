//! Port of tests/server-db.test.ts (`chunks` is `chunk` here, keyed by rsk instead of project_id).
use ctxhub_store::schema::SCHEMA_VERSION;
use ctxhub_store::Store;
use rusqlite::Connection;

fn names(store: &Store) -> Vec<String> {
    store
        .read(|c| {
            let mut st = c.prepare("SELECT name FROM sqlite_master WHERE type='table'")?;
            let v = st
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(v)
        })
        .unwrap()
}

fn cols(store: &Store, table: &str) -> Vec<String> {
    store
        .read(|c| {
            let mut st = c.prepare(&format!("PRAGMA table_info({table})"))?;
            let v = st
                .query_map([], |r| r.get::<_, String>(1))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(v)
        })
        .unwrap()
}

#[test]
fn all_tables_exist() {
    let t = names(&Store::open_memory().unwrap());
    for n in [
        "users",
        "projects",
        "submissions",
        "repo_state",
        "knowledge",
        "work_notes",
        "note_refs",
        "session",
        "session_record",
        "session_record_fts",
        "usage",
        "tool_log",
        "candidate",
        "repos",
        "node",
        "edge",
        "community",
        "summary",
        "node_fts",
        "node_trigram",
        "chunk",
        "chunk_fts",
        "commit_fts",
        "symbol_fts",
        "feature_fts",
        "path_trigram",
    ] {
        assert!(t.iter().any(|x| x == n), "missing table {n}");
    }
}

#[test]
fn schema_version_is_2_and_graph_tables_have_the_planned_columns() {
    assert_eq!(SCHEMA_VERSION, 2);
    let s = Store::open_memory().unwrap();
    let v: i64 = s
        .write(|c| Ok(c.query_row("PRAGMA user_version", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(v, 2);
    let want: [(&str, &[&str]); 5] = [
        (
            "node",
            &[
                "id",
                "rsk",
                "kind",
                "key",
                "name",
                "qualified",
                "file",
                "line",
                "end_line",
                "lang",
                "feature",
                "module",
                "attrs",
                "file_hash",
            ],
        ),
        (
            "edge",
            &["src", "dst", "kind", "confidence", "reason", "weight"],
        ),
        (
            "community",
            &["id", "rsk", "level", "label", "size", "attrs"],
        ),
        ("summary", &["rsk", "scope_kind", "scope_key", "body"]),
        (
            "chunk",
            &[
                "id",
                "rsk",
                "file",
                "heading",
                "text",
                "features",
                "line",
                "origin",
                "submission_id",
            ],
        ),
    ];
    for (table, expected) in want {
        assert_eq!(cols(&s, table), expected, "{table}");
    }
}

#[test]
fn foreign_keys_on_and_unique_node_key() {
    let s = Store::open_memory().unwrap();
    let fk: i64 = s
        .write(|c| Ok(c.query_row("PRAGMA foreign_keys", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(fk, 1);
    s.write(|c| {
        c.execute("INSERT INTO node(rsk, kind, key, name) VALUES ('1|r|main','file','a','a')", [])?;
        assert!(c.execute("INSERT INTO node(rsk, kind, key, name) VALUES ('1|r|main','file','a','b')", []).is_err());
        assert!(c.execute("INSERT INTO repo_state(project_id, repo, branch, submission_id, \"commit\") VALUES (9,'r','b',9,'c')", []).is_err());
        Ok(())
    })
    .unwrap();
}

#[test]
fn fts_matches_vietnamese_with_and_without_diacritics() {
    let s = Store::open_memory().unwrap();
    s.write(|c| {
        c.execute("INSERT INTO chunk_fts(rowid, text, heading) VALUES (1, 'chỉ định thuốc tương tác', 'h')", [])?;
        let q = |m: &str| -> rusqlite::Result<usize> {
            let mut st = c.prepare("SELECT rowid FROM chunk_fts WHERE chunk_fts MATCH ?1")?;
            let n = st.query_map([m], |r| r.get::<_, i64>(0))?.count();
            Ok(n)
        };
        assert_eq!(q("thuoc")?, 1);
        assert_eq!(q("thuốc")?, 1);
        assert_eq!(q("tuong")?, 1);
        assert_eq!(q("xyz")?, 0);
        Ok(())
    })
    .unwrap();
}

#[test]
fn trigram_finds_partial_names() {
    let s = Store::open_memory().unwrap();
    s.write(|c| {
        c.execute("INSERT INTO node_trigram(rowid, name, file) VALUES (1, 'PrescriptionService', 'Svc/Prescription.cs')", [])?;
        let n: i64 = c.query_row("SELECT count(*) FROM node_trigram WHERE node_trigram MATCH 'riptionSer'", [], |r| r.get(0))?;
        assert_eq!(n, 1);
        Ok(())
    })
    .unwrap();
}

#[test]
fn reopening_an_existing_file_db_is_idempotent_keeps_data_uses_wal_creates_parent_dir() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("nested").join("deeper").join("hub.sqlite");
    let a = Store::open(&p).unwrap();
    a.write(|c| {
        Ok(c.execute(
            "INSERT INTO projects(slug,name,default_branch) VALUES ('s','S','main')",
            [],
        )
        .map(|_| ())?)
    })
    .unwrap();
    let mode: String = a
        .write(|c| Ok(c.query_row("PRAGMA journal_mode", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(mode, "wal");
    drop(a);
    let b = Store::open(&p).unwrap();
    // the read pool sees the row written through the writer connection
    let n: i64 = b
        .read(|c| Ok(c.query_row("SELECT count(*) FROM projects", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(n, 1);
    drop(b);
    let raw = Connection::open(&p).unwrap();
    let v: i64 = raw
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v, 2);
}

// describe("chunks.origin")

#[test]
fn new_db_has_chunks_origin_defaulting_to_document() {
    let s = Store::open_memory().unwrap();
    s.write(|c| {
        c.execute(
            "INSERT INTO projects(slug,name,default_branch) VALUES ('s','S','main')",
            [],
        )?;
        c.execute("INSERT INTO chunk(rsk, text) VALUES ('1|r|main', 't')", [])?;
        let origin: String = c.query_row("SELECT origin FROM chunk", [], |r| r.get(0))?;
        assert_eq!(origin, "document");
        Ok(())
    })
    .unwrap();
}

#[test]
fn db_created_before_origin_existed_gains_the_column_on_open_keeping_rows() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("hub.sqlite");
    {
        let old = Connection::open(&p).unwrap();
        old.execute_batch(
            "CREATE TABLE chunk (id INTEGER PRIMARY KEY, rsk TEXT, file TEXT, heading TEXT, text TEXT, features TEXT, line INTEGER);
             INSERT INTO chunk(rsk, text) VALUES ('1|r|main', 'old');",
        )
        .unwrap();
    }
    let read = |s: &Store| -> Vec<(String, String)> {
        s.write(|c| {
            let mut st = c.prepare("SELECT text, origin FROM chunk")?;
            let v = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(v)
        })
        .unwrap()
    };
    let db = Store::open(&p).unwrap();
    assert_eq!(read(&db), [("old".to_string(), "document".to_string())]);
    drop(db);
    Store::open(&p).unwrap(); // second open: the guard skips the ALTER
}

#[test]
fn db_created_before_community_attrs_existed_gains_the_column_on_open_keeping_rows() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("hub.sqlite");
    {
        let old = Connection::open(&p).unwrap();
        old.execute_batch(
            "CREATE TABLE community (id INTEGER PRIMARY KEY, rsk TEXT, level INTEGER, label TEXT, size INTEGER);
             INSERT INTO community(rsk, level, label, size) VALUES ('1|r|main', 0, 'old', 3);",
        )
        .unwrap();
    }
    let db = Store::open(&p).unwrap();
    let row: (String, Option<String>) = db
        .write(|c| {
            Ok(c.query_row("SELECT label, attrs FROM community", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?)
        })
        .unwrap();
    assert_eq!(row, ("old".to_string(), None));
    drop(db);
    Store::open(&p).unwrap();
}
/// A file made before the kind-scoped search tables existed gets them filled from node_fts and node_trigram when it is opened.
#[test]
fn opening_an_older_file_backfills_the_kind_scoped_search_tables() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hub.sqlite");
    {
        let s = Store::open(&path).unwrap();
        s.write(|c| {
            c.execute_batch(
                "INSERT INTO node(id, rsk, kind, key, name, qualified, file, attrs) VALUES
                   (1,'1|r|main','symbol','a.cs#K.Run','Run','K.Run','a.cs','{\"signature\":\"void Run()\"}'),
                   (2,'1|r|main','symbol','g1','GraphOnly','GraphOnly','a.cs','{}'),
                   (3,'1|r|main','feature','F01','Khám','F01',NULL,'{}'),
                   (4,'1|r|main','file','a.cs','a.cs',NULL,'a.cs','{}');
                 INSERT INTO node_fts(rowid, name, qualified, text) VALUES (1,'run','k run','x'),(2,'graphonly','graphonly',''),(3,'kham','f01','');
                 INSERT INTO node_trigram(rowid, name, file) VALUES (1,'run','a.cs'),(2,'graphonly','a.cs'),(4,'a.cs','a.cs');
                 DROP TABLE symbol_fts; DROP TABLE feature_fts; DROP TABLE path_trigram;",
            )?;
            Ok(())
        })
        .unwrap();
    }
    let s = Store::open(&path).unwrap();
    let n = |sql: &str| {
        s.read(|c| Ok(c.query_row(sql, [], |r| r.get::<_, i64>(0))?))
            .unwrap()
    };
    assert_eq!(n("SELECT count(*) FROM symbol_fts"), 1);
    assert_eq!(n("SELECT count(*) FROM feature_fts"), 1);
    assert_eq!(n("SELECT count(*) FROM path_trigram"), 2);
}
