//! fast_search must run its text MATCH statements once per project, not once per repo x branch state.
mod common;

use common::{ingest, mini_ts, store_with_projects};
use ctxhub_store::queries::fast_search::{fast_search, FastSearchArgs};
use std::sync::atomic::{AtomicUsize, Ordering};

static MATCHES: AtomicUsize = AtomicUsize::new(0);

/// Ingests `repos` copies of mini-ts into project "p" (even ones keep their discovery graph, odd ones drop it so both
/// branches run), then counts the statements with a MATCH clause that one project-wide fast_search prepares.
fn match_count(repos: usize) -> usize {
    let s = store_with_projects(&[(1, "p")]);
    for i in 0..repos {
        let mut idx = mini_ts();
        idx.repo = format!("r{i}");
        idx.branch = "main".into();
        idx.commit = format!("c{i}");
        if i % 2 == 1 {
            idx.discovery_graph = None;
        }
        ingest(&s, 1, &idx);
    }
    s.write(|c| {
        c.trace_v2(
            rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT,
            Some(|e: rusqlite::trace::TraceEvent| {
                if let rusqlite::trace::TraceEvent::Stmt(_, sql) = e {
                    if sql.contains("MATCH") {
                        MATCHES.fetch_add(1, Ordering::SeqCst);
                    }
                }
            }),
        );
        Ok(())
    })
    .unwrap();
    MATCHES.store(0, Ordering::SeqCst);
    s.read(|c| {
        fast_search(
            c,
            &FastSearchArgs {
                query: Some("order".into()),
                project: Some("p".into()),
                depth: Some(1),
                ..Default::default()
            },
        )
    })
    .unwrap();
    MATCHES.load(Ordering::SeqCst)
}

#[test]
#[ignore = "red until Task 2"]
fn match_statements_do_not_grow_with_repo_count() {
    let m10 = match_count(10);
    let m30 = match_count(30);
    assert!(m30 <= 6, "MATCH statements for 30 repos: {m30}");
    assert_eq!(m10, m30);
}
