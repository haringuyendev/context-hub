//! A code-index ingest holds the single writer. On a hub with many repo-branches (measured: 221 branches, 1.9M nodes, 208k chunks) every
//! statement that walked a whole big table cost tens of seconds inside that write, and notes, enrolls and session writes queued behind it
//! until the tools timed out. No statement an ingest runs may scan node, chunk or edge: each reaches its rows through an index.
mod common;

use common::{ingest, mini_his, mini_ts, store_with_projects};
use ctxhub_core::format::IndexJson;
use ctxhub_store::Store;
use std::sync::Mutex;

static STATEMENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

const BIG: [&str; 3] = ["node", "chunk", "edge"];

fn on(idx: IndexJson, repo: &str, branch: &str, commit: &str) -> IndexJson {
    IndexJson {
        repo: repo.into(),
        branch: branch.into(),
        commit: commit.into(),
        ..idx
    }
}

/// Names under which a big table appears in `sql`: the table itself and each alias it is given (`node n`, `chunk AS ch`).
fn big_names(sql: &str) -> Vec<String> {
    let words: Vec<String> = sql
        .split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_'))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    let mut out: Vec<String> = BIG.iter().map(|t| t.to_string()).collect();
    for (i, w) in words.iter().enumerate() {
        if !BIG.contains(&w.as_str()) {
            continue;
        }
        let mut next = words.get(i + 1);
        if next.is_some_and(|n| n.eq_ignore_ascii_case("as")) {
            next = words.get(i + 2);
        }
        if let Some(alias) = next.filter(|a| {
            ![
                "WHERE", "JOIN", "ON", "SET", "ORDER", "GROUP", "LIMIT", "VALUES", "USING",
            ]
            .iter()
            .any(|k| a.eq_ignore_ascii_case(k))
        }) {
            out.push(alias.clone());
        }
    }
    out
}

/// Every plan line of the statements the ingest ran that scans a big table (an index scan of every row counts as a scan too).
fn scans(s: &Store, statements: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    s.read(|c| {
        for sql in statements {
            let names = big_names(sql);
            let mut q = match c.prepare(&format!("EXPLAIN QUERY PLAN {sql}")) {
                Ok(q) => q,
                Err(_) => continue, // PRAGMA, BEGIN, COMMIT and the like
            };
            let mut rows = q.raw_query();
            while let Some(r) = rows.next()? {
                let detail: String = r.get(3)?;
                let scanned = detail
                    .strip_prefix("SCAN ")
                    .and_then(|rest| rest.split_whitespace().next())
                    .is_some_and(|t| names.iter().any(|n| n == t));
                if scanned {
                    found.push(format!(
                        "{detail}  <-  {}",
                        sql.split_whitespace().collect::<Vec<_>>().join(" ")
                    ));
                }
            }
        }
        Ok(())
    })
    .unwrap();
    found.sort();
    found.dedup();
    found
}

#[test]
fn a_code_index_ingest_scans_no_big_table() {
    let s = store_with_projects(&[(1, "his"), (2, "other")]);
    // Several repo-branches in both projects, so the project-wide steps (contract links, feature search) have rows to read.
    ingest(&s, 1, &on(mini_his(), "his-server", "main", "c1"));
    ingest(&s, 1, &on(mini_his(), "his-server", "feat/a", "c2"));
    ingest(&s, 1, &on(mini_ts(), "turbo-web", "main", "c3"));
    ingest(&s, 2, &on(mini_ts(), "turbo-web", "main", "c4"));

    s.write(|c| {
        c.trace_v2(
            rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT,
            Some(|e: rusqlite::trace::TraceEvent| {
                if let rusqlite::trace::TraceEvent::Stmt(_, sql) = e {
                    STATEMENTS.lock().unwrap().push(sql.to_string());
                }
            }),
        );
        Ok(())
    })
    .unwrap();
    STATEMENTS.lock().unwrap().clear();
    ingest(&s, 1, &on(mini_his(), "his-server", "main", "c5"));
    s.write(|c| {
        c.trace_v2(rusqlite::trace::TraceEventCodes::empty(), None);
        Ok(())
    })
    .unwrap();

    let mut statements = STATEMENTS.lock().unwrap().clone();
    statements.sort();
    statements.dedup();
    assert!(
        statements.iter().any(|q| q.contains("contract")),
        "the ingest relinks contracts"
    );
    let found = scans(&s, &statements);
    assert!(
        found.is_empty(),
        "full scans in one ingest:\n{}",
        found.join("\n")
    );
}

#[test]
fn a_hub_file_from_before_the_indexes_gains_them_when_opened() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hub.sqlite");
    let names = |s: &Store| -> Vec<String> {
        s.read(|c| {
            let mut q = c.prepare(
                "SELECT name FROM sqlite_master WHERE type = 'index' AND name IN ('idx_chunk_rsk', 'idx_node_contract') ORDER BY name",
            )?;
            let rows = q.query_map([], |r| r.get(0))?;
            Ok(rows.collect::<rusqlite::Result<Vec<String>>>()?)
        })
        .unwrap()
    };
    {
        let s = Store::open(&path).unwrap();
        assert_eq!(
            names(&s),
            ["idx_chunk_rsk", "idx_node_contract"],
            "a new hub has them"
        );
        s.write(|c| {
            c.execute_batch("DROP INDEX idx_chunk_rsk; DROP INDEX idx_node_contract;")?;
            Ok(())
        })
        .unwrap();
    }
    let s = Store::open(&path).unwrap();
    assert_eq!(names(&s), ["idx_chunk_rsk", "idx_node_contract"]);
}

/// The pairwise rule `relink_contracts` documents, read straight off the contract nodes: a consumer links to the providers of other
/// repos of its project with the same verb, to the exact paths when any exists ("exact"/"high"), else to the paths that match with
/// `{}` segments ("param"/"low").
fn expected_links(s: &Store) -> std::collections::BTreeSet<(i64, i64, String, String)> {
    type Row = (i64, String, String, String, String, String); // id, project, repo, role, verb, path
    let rows: Vec<Row> = s
        .read(|c| {
            let mut q = c.prepare(
                "SELECT id, rsk, json_extract(attrs, '$.role'), json_extract(attrs, '$.verb'), json_extract(attrs, '$.path')
                 FROM node WHERE kind = 'contract'",
            )?;
            let rows = q.query_map([], |r| {
                let rsk: String = r.get(1)?;
                let mut parts = rsk.split('|');
                Ok((
                    r.get(0)?,
                    parts.next().unwrap_or("").to_string(),
                    parts.next().unwrap_or("").to_string(),
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                ))
            })?;
            Ok(rows.collect::<rusqlite::Result<Vec<Row>>>()?)
        })
        .unwrap();
    let segments = |a: &str, b: &str| {
        let (x, y): (Vec<_>, Vec<_>) = (a.split('/').collect(), b.split('/').collect());
        x.len() == y.len()
            && x.iter()
                .zip(&y)
                .all(|(s, t)| s == t || *s == "{}" || *t == "{}")
    };
    let mut out = std::collections::BTreeSet::new();
    for c in rows.iter().filter(|r| r.3 == "consumer") {
        let other: Vec<&Row> = rows
            .iter()
            .filter(|p| p.3 == "provider" && p.1 == c.1 && p.2 != c.2 && p.4 == c.4)
            .collect();
        let exact: Vec<&&Row> = other.iter().filter(|p| p.5 == c.5).collect();
        if exact.is_empty() {
            for p in other.iter().filter(|p| segments(&p.5, &c.5)) {
                out.insert((c.0, p.0, "param".to_string(), "low".to_string()));
            }
        } else {
            for p in exact {
                out.insert((c.0, p.0, "exact".to_string(), "high".to_string()));
            }
        }
    }
    out
}

#[test]
fn contract_links_follow_the_pairwise_rule_across_many_repos_branches_and_projects() {
    use ctxhub_core::format::GContract;
    // Project 10 shares the "1" prefix with project 1: its rows must stay outside project 1's rsk bounds.
    let s = store_with_projects(&[(1, "his"), (10, "ten")]);
    let paths = [
        "/a/b", "/a/{}", "/a/5", "/c", "/c/{}/d", "/c/7/d", "/x/{}", "/x/y/z",
    ];
    let mut seed: u64 = 7;
    let mut next = |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((seed >> 33) as usize) % n
    };
    for (n, (project, repo, branch)) in [
        (1, "api", "main"),
        (1, "api", "feat/x"),
        (1, "web", "main"),
        (1, "web", "feat/y"),
        (1, "mobile", "main"),
        (10, "api", "main"),
        (10, "web", "main"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut idx = on(mini_his(), repo, branch, &format!("c{n}"));
        idx.graph.as_mut().unwrap().contracts = (0..12)
            .map(|i| GContract {
                role: if next(2) == 0 { "provider" } else { "consumer" }.into(),
                verb: if next(3) == 0 { "POST" } else { "GET" }.into(),
                path: paths[next(paths.len())].into(),
                symbol: format!("{repo}#{i}"),
            })
            .collect();
        ingest(&s, project, &idx);
    }
    let actual: std::collections::BTreeSet<(i64, i64, String, String)> = s
        .read(|c| {
            let mut q = c.prepare(
                "SELECT src, dst, reason, confidence FROM edge WHERE kind = 'contract_link'",
            )?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .unwrap();
    let expected = expected_links(&s);
    assert!(expected.iter().any(|l| l.2 == "exact") && expected.iter().any(|l| l.2 == "param"));
    assert_eq!(actual, expected);
}
