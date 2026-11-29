//! New in the Rust port (no TS counterpart): while one long write holds the writer (an ingest holds it for seconds on a big hub), reads of the
//! session log and the usage and tool log lines do not wait for it. A session start asked `/api/handoff` through the writer connection and
//! stalled until the ingest ended (measured: 20 s on a 524 MB hub; the hook gave up at its 1.7 s budget).
mod common;

use ctxhub_store::auth::{Role, User};
use ctxhub_store::handoff::{latest_handoff, LatestQuery};
use ctxhub_store::sessions::now_ms;
use ctxhub_store::usage::{record_usage, UsageRecord};
use ctxhub_store::Store;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A file store (an in-memory one has no read connections) and a thread that holds the writer for `hold`.
fn holding(hold: Duration) -> (Arc<Store>, std::thread::JoinHandle<()>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&dir.path().join("hub.sqlite")).unwrap());
    store
        .write(|c| {
            Ok(c.execute(
                "INSERT INTO projects(slug, name, default_branch) VALUES ('medviet', 'M', 'main')",
                [],
            )
            .map(|_| ())?)
        })
        .unwrap();
    store
        .write(|c| {
            Ok(c.execute(
                "INSERT INTO users(name, role, token_hash) VALUES ('dev1', 'dev', 'h')",
                [],
            )
            .map(|_| ())?)
        })
        .unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let s = store.clone();
    let t = std::thread::spawn(move || {
        s.write(|_c| {
            tx.send(()).unwrap();
            std::thread::sleep(hold);
            Ok(())
        })
        .unwrap();
    });
    rx.recv().unwrap(); // the writer is held from here on
    (store, t, dir)
}

fn dev() -> User {
    User {
        id: 1,
        name: "dev1".into(),
        role: Role::Dev,
    }
}

#[test]
fn a_handoff_read_does_not_wait_for_a_long_write() {
    let (store, writer, _dir) = holding(Duration::from_millis(3000));
    let q = LatestQuery {
        project: "medviet",
        repo: "his",
        branch: "main",
        ..LatestQuery::default()
    };
    let started = Instant::now();
    let got = latest_handoff(&store, &dev(), &q, now_ms()).unwrap();
    let took = started.elapsed();
    assert!(got.is_none());
    assert!(
        took < Duration::from_millis(1500),
        "the read waited {took:?} for the writer"
    );
    writer.join().unwrap();
}

#[test]
fn a_usage_line_does_not_wait_for_a_long_write_and_is_stored_when_the_writer_is_free() {
    let (store, writer, _dir) = holding(Duration::from_millis(2000));
    let started = Instant::now();
    record_usage(
        &store,
        &UsageRecord {
            user: 1,
            session: None,
            tool: "hub",
            mode: Some("find"),
            served: 10,
            source: 20,
        },
    );
    let took = started.elapsed();
    assert!(
        took < Duration::from_millis(1000),
        "the call waited {took:?} for the writer"
    );
    let count = || {
        store
            .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM usage", [], |r| r.get::<_, i64>(0))?))
            .unwrap()
    };
    assert_eq!(count(), 0, "nothing is written while the writer is held");
    writer.join().unwrap(); // the end of the long write runs what waited
    assert_eq!(count(), 1);
}

#[test]
fn a_usage_line_with_a_free_writer_is_stored_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("hub.sqlite")).unwrap();
    store
        .write(|c| {
            Ok(c.execute(
                "INSERT INTO users(name, role, token_hash) VALUES ('dev1', 'dev', 'h')",
                [],
            )
            .map(|_| ())?)
        })
        .unwrap();
    record_usage(
        &store,
        &UsageRecord {
            user: 1,
            session: Some("s"),
            tool: "hub",
            mode: None,
            served: 1,
            source: 2,
        },
    );
    let n: i64 = store
        .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM usage", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn a_symbol_lookup_by_name_qualified_name_or_file_uses_an_index_not_a_scan_of_the_node_table() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("hub.sqlite")).unwrap();
    for (sql, index) in [
        (
            "SELECT id FROM node WHERE rsk = '1|r|b' AND kind = 'symbol' AND name = 'x'",
            "idx_node_name",
        ),
        (
            "SELECT id FROM node WHERE rsk = '1|r|b' AND kind = 'symbol' AND qualified = 'x'",
            "idx_node_qualified",
        ),
        (
            "SELECT id FROM node WHERE rsk = '1|r|b' AND file = 'a.cs'",
            "idx_node_file",
        ),
    ] {
        let plan: String = store
            .read(|c| {
                let mut q = c.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
                let rows = q.query_map([], |r| r.get::<_, String>(3))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?.join("; "))
            })
            .unwrap();
        assert!(plan.contains(index), "{sql}: {plan}");
    }
}

#[test]
fn a_line_parked_in_the_last_moment_of_a_hold_is_stored_without_any_further_write() {
    let (store, writer, _dir) = holding(Duration::from_millis(1500));
    // `first` runs while the holder drains the queue at the end of its hold; it parks `second` right then, after the drain took its batch
    let s = store.clone();
    store.write_or_defer(move |c| {
        c.execute("INSERT INTO usage(user_id, agent_session, tool, mode, served_bytes, source_bytes) VALUES (1, NULL, 'first', NULL, 1, 1)", [])?;
        let s2 = s.clone();
        s.write_or_defer(move |c| {
            let _keep = &s2;
            c.execute("INSERT INTO usage(user_id, agent_session, tool, mode, served_bytes, source_bytes) VALUES (1, NULL, 'second', NULL, 1, 1)", [])?;
            Ok(())
        });
        Ok(())
    });
    writer.join().unwrap(); // the holder's own write ends here; nothing else writes after it
    let n: i64 = store
        .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM usage", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(
        n, 2,
        "the line parked during the final drain was left waiting"
    );
}

#[test]
fn a_panic_in_a_parked_line_does_not_stop_the_others_or_poison_the_writer() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("hub.sqlite")).unwrap();
    store.write_or_defer(|_c| panic!("boom"));
    store.write_or_defer(|c| {
        c.execute(
            "INSERT INTO projects(slug, name, default_branch) VALUES ('p', 'P', 'main')",
            [],
        )?;
        Ok(())
    });
    store
        .write(|c| {
            Ok(c.execute(
                "INSERT INTO projects(slug, name, default_branch) VALUES ('q', 'Q', 'main')",
                [],
            )
            .map(|_| ())?)
        })
        .unwrap();
    let n: i64 = store
        .read(|c| Ok(c.query_row("SELECT COUNT(*) FROM projects", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(n, 2);
}

#[test]
fn what_is_parked_when_the_store_is_dropped_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hub.sqlite");
    let store = Arc::new(Store::open(&path).unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    let s = store.clone();
    let holder = std::thread::spawn(move || {
        s.write(|_c| {
            tx.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(500));
            Ok(())
        })
        .unwrap();
    });
    rx.recv().unwrap();
    store.write_or_defer(|c| {
        c.execute(
            "INSERT INTO projects(slug, name, default_branch) VALUES ('late', 'L', 'main')",
            [],
        )?;
        Ok(())
    });
    holder.join().unwrap();
    drop(store);
    let again = Store::open(&path).unwrap();
    let n: i64 = again
        .read(|c| {
            Ok(c.query_row(
                "SELECT COUNT(*) FROM projects WHERE slug = 'late'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(n, 1);
}
