//! Cases of tests/server-usage.test.ts (record and stats) and tests/server-submissions.test.ts (delete) for the store.
use ctxhub_store::auth::HttpError;
use ctxhub_store::submissions::delete_submission;
use ctxhub_store::usage::{record_usage, usage_stats, UsageRecord};
use ctxhub_store::Store;

fn rec<'a>(user: i64, tool: &'a str, served: i64, source: i64) -> UsageRecord<'a> {
    UsageRecord {
        user,
        session: None,
        tool,
        mode: None,
        served,
        source,
    }
}

#[test]
fn usage_stats_sum_ratio_by_tool_and_reuse() {
    let s = Store::open_memory().unwrap();
    s.write(|c| Ok(c.execute("INSERT INTO usage(at, user_id, tool, served_bytes, source_bytes) VALUES ('2000-01-01T00:00:00.000Z', NULL, 'old', 1, 1)", []).map(|_| ())?)).unwrap();
    assert_eq!(usage_stats(&s, 30.0).unwrap().calls, 0);
    s.write(|c| Ok(c.execute_batch("INSERT INTO users(id,name,role,token_hash) VALUES (1,'a','dev','h1'),(2,'b','dev','h2')")?)).unwrap();
    record_usage(&s, &rec(1, "hub", 100, 400));
    record_usage(&s, &rec(1, "hub", 100, 400));
    record_usage(&s, &rec(2, "fast_search", 50, 200));
    let st = usage_stats(&s, 30.0).unwrap();
    assert_eq!(
        (st.calls, st.served, st.source, st.reuse),
        (3, 250, 1000, 1)
    );
    assert!((st.saved_ratio - 0.75).abs() < 1e-9);
    assert_eq!(
        st.by_tool.keys().collect::<Vec<_>>(),
        ["hub", "fast_search"]
    );
}

#[test]
fn record_usage_never_fails_the_caller() {
    let s = Store::open_memory().unwrap();
    s.write(|c| Ok(c.execute_batch("DROP TABLE usage")?))
        .unwrap();
    record_usage(&s, &rec(1, "hub", 1, 1));
}

#[test]
fn delete_submission_clears_the_current_index_and_unknown_id_is_404() {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open_memory().unwrap();
    std::fs::create_dir_all(dir.path().join("payloads/1")).unwrap();
    s.write(|c| {
        c.execute_batch(
            "INSERT INTO projects(id, slug, name, default_branch) VALUES (1,'his','His','main');
             INSERT INTO submissions(id, project_id, kind, repo, branch, \"commit\", payload_path) VALUES (1,1,'index','r','main','c1','payloads/1');
             INSERT INTO repo_state(project_id, repo, branch, submission_id, \"commit\") VALUES (1,'r','main',1,'c1');
             INSERT INTO node(id, rsk, kind, key, name) VALUES (1,'1|r|main','file','a','a'),(2,'1|r|main','symbol','b','b'),(3,'2|r|main','file','a','a');
             INSERT INTO edge(src, dst, kind) VALUES (1,2,'contains'),(3,3,'x');
             INSERT INTO node_fts(rowid, name) VALUES (1,'a'),(3,'a');
             INSERT INTO chunk(id, rsk, text) VALUES (1,'1|r|main','t');
             INSERT INTO chunk_fts(rowid, text) VALUES (1,'t');",
        )?;
        Ok(())
    })
    .unwrap();
    let d = delete_submission(&s, dir.path(), 1).unwrap();
    assert_eq!(
        (d.kind.as_str(), d.project.as_str(), d.cleared_repo_state),
        ("index", "his", true)
    );
    let counts: Vec<i64> = s
        .read(|c| {
            [
                "submissions",
                "repo_state",
                "node",
                "edge",
                "node_fts",
                "chunk",
                "chunk_fts",
            ]
            .iter()
            .map(|t| Ok(c.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0))?))
            .collect()
        })
        .unwrap();
    assert_eq!(counts, [0, 0, 1, 1, 1, 0, 0]); // the other repo's rows stay
    assert!(!dir.path().join("payloads/1").exists());
    let e = delete_submission(&s, dir.path(), 1).unwrap_err();
    assert_eq!(
        e.downcast_ref::<HttpError>().unwrap().message,
        "submission_not_found"
    );
}
