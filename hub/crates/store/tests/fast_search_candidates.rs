//! The batched candidate queries of fast_search keep, for each repo state, exactly the rows the old per-repo
//! `... MATCH ?2 LIMIT N` statements returned (FTS scan order, i.e. the lowest node ids), not the best-ranked ones.
mod common;

use common::{ingest, mini_ts, store_with_projects};
use ctxhub_core::format::DiscoveryNode;
use ctxhub_store::queries::fast_search::{discovery_candidates, symbol_candidates};
use rusqlite::{params, Connection};

/// Project "p": repo "big" has mini-ts plus 150 extra discovery nodes matching "order" with text of varied length (so
/// bm25 order differs from id order); repo "plain" has no discovery graph.
fn store() -> ctxhub_store::Store {
    let s = store_with_projects(&[(1, "p")]);
    let mut big = mini_ts();
    big.repo = "big".into();
    big.branch = "main".into();
    big.commit = "c1".into();
    let graph = big
        .discovery_graph
        .as_mut()
        .expect("mini-ts has a discovery graph");
    let community = graph.nodes[0].community;
    for i in 0..150 {
        graph.nodes.push(DiscoveryNode {
            id: format!("extra{i}"),
            label: format!("order {}", "padding ".repeat((150 - i) % 13)),
            file: None,
            line: None,
            kind: Some("code".into()),
            community,
            degree: None,
        });
    }
    ingest(&s, 1, &big);
    let mut plain = mini_ts();
    plain.repo = "plain".into();
    plain.branch = "main".into();
    plain.commit = "c2".into();
    plain.discovery_graph = None;
    ingest(&s, 1, &plain);
    s
}

fn rsk_of(c: &Connection, discovery: bool) -> String {
    let has = if discovery { "IN" } else { "NOT IN" };
    let mut rsks: Vec<String> = c
        .prepare(&format!(
            "SELECT DISTINCT rsk FROM node
             WHERE rsk {has} (SELECT rsk FROM node WHERE substr(key, 1, 10) = 'discovery:')"
        ))
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(rsks.len(), 1, "one rsk expected: {rsks:?}");
    rsks.pop().unwrap()
}

fn ids(c: &Connection, sql: &str, rsk: &str, expr: &str, limit: i64) -> Vec<i64> {
    c.prepare(sql)
        .unwrap()
        .query_map(params![rsk, expr, limit], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn batched_candidates_equal_the_old_per_repo_queries() {
    let s = store();
    s.read(|c| {
        let big = rsk_of(c, true);
        let plain = rsk_of(c, false);

        let old_fts = "SELECT n.id FROM node_fts JOIN node n ON n.id = node_fts.rowid
             WHERE n.rsk = ?1 AND substr(n.key, 1, 10) = 'discovery:' AND node_fts MATCH ?2 LIMIT ?3";
        let all = ids(c, old_fts, &big, "order", 10_000);
        assert!(all.len() > 80, "precondition: more than 80 FTS matches, got {}", all.len());
        let want = ids(c, old_fts, &big, "order", 80);
        let got = discovery_candidates(c, std::slice::from_ref(&big), Some("order"), None, &[], 12)?;
        assert_eq!(got[&big].iter().map(|n| n.id).collect::<Vec<_>>(), want, "FTS");

        let old_trigram = "SELECT n.id FROM node_trigram JOIN node n ON n.id = node_trigram.rowid LEFT JOIN node_fts f ON f.rowid = n.id
             WHERE n.rsk = ?1 AND substr(n.key, 1, 10) = 'discovery:' AND node_trigram MATCH ?2 LIMIT ?3";
        assert!(ids(c, old_trigram, &big, "order", 10_000).len() > 60);
        let want = ids(c, old_trigram, &big, "order", 60);
        let got = discovery_candidates(c, std::slice::from_ref(&big), None, Some("order"), &[], 12)?;
        assert_eq!(got[&big].iter().map(|n| n.id).collect::<Vec<_>>(), want, "trigram");

        let old_symbol = "SELECT n.id FROM node_fts JOIN node n ON n.id = node_fts.rowid
             WHERE n.rsk = ?1 AND n.kind = 'symbol' AND substr(n.key, 1, 10) <> 'discovery:' AND node_fts MATCH ?2 LIMIT ?3";
        let all = ids(c, old_symbol, &plain, "order", 10_000);
        assert!(all.len() > 2, "precondition: more than 2 symbol matches, got {}", all.len());
        let want = ids(c, old_symbol, &plain, "order", 2);
        let got = symbol_candidates(c, std::slice::from_ref(&plain), "order", 2)?;
        assert_eq!(got[&plain].iter().map(|n| n.id).collect::<Vec<_>>(), want, "symbol");
        Ok(())
    })
    .unwrap();
}

/// mini-ts as repo `repo` of project 1, its discovery graph replaced by `count` nodes labelled by `label(i)` (no edges).
fn custom_repo(s: &ctxhub_store::Store, repo: &str, count: usize, label: impl Fn(usize) -> String) {
    let mut idx = mini_ts();
    idx.repo = repo.into();
    idx.branch = "main".into();
    idx.commit = format!("c-{repo}");
    let graph = idx
        .discovery_graph
        .as_mut()
        .expect("mini-ts has a discovery graph");
    let community = graph.nodes[0].community;
    graph.edges.clear();
    graph.nodes = (0..count)
        .map(|i| DiscoveryNode {
            id: format!("{repo}{i}"),
            label: label(i),
            file: None,
            line: None,
            kind: Some("code".into()),
            community,
            degree: None,
        })
        .collect();
    ingest(s, 1, &idx);
}

const OLD_LIKE: &str = "SELECT n.id FROM node n JOIN node_fts f ON f.rowid = n.id
     WHERE n.rsk = ?1 AND substr(n.key, 1, 10) = 'discovery:' AND (f.text LIKE ?2 OR f.text LIKE ?3) LIMIT 60";

fn old_like(c: &Connection, rsk: &str, terms: [&str; 2]) -> Vec<i64> {
    let mut ids: Vec<i64> = c
        .prepare(OLD_LIKE)
        .unwrap()
        .query_map(
            params![rsk, format!("%{}%", terms[0]), format!("%{}%", terms[1])],
            |r| r.get(0),
        )
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    ids.sort_unstable();
    ids
}

#[test]
fn like_fallback_runs_for_each_repo_without_text_hits() {
    let s = store_with_projects(&[(1, "p")]);
    // "a": FTS and trigram hits for "order". "b": "ui" only inside words, no "order".
    custom_repo(&s, "a", 10, |i| format!("order step {i}"));
    custom_repo(&s, "b", 12, |i| format!("build guide {i}"));
    let (a, b) = ("1|a|main".to_string(), "1|b|main".to_string());
    let terms = ["ui".to_string(), "order".to_string()];
    s.read(|c| {
        let rsks = [a.clone(), b.clone()];
        let got = discovery_candidates(c, &rsks, Some("order"), Some("order"), &terms, 12)?;
        let fts_a = ids(
            c,
            "SELECT n.id FROM node_fts JOIN node n ON n.id = node_fts.rowid
             WHERE n.rsk = ?1 AND substr(n.key, 1, 10) = 'discovery:' AND node_fts MATCH ?2 LIMIT ?3",
            &a,
            "order",
            80,
        );
        assert_eq!(fts_a.len(), 10);
        assert_eq!(got[&a].iter().map(|n| n.id).collect::<Vec<_>>(), fts_a, "repo a keeps its FTS list");
        let want_b = old_like(c, &b, ["ui", "order"]);
        assert_eq!(want_b.len(), 12, "precondition: every node of b contains \"ui\"");
        let mut got_b: Vec<i64> = got.get(&b).map_or(vec![], |l| l.iter().map(|n| n.id).collect());
        got_b.sort_unstable();
        assert_eq!(got_b, want_b, "repo b gets its own LIKE seeds");
        Ok(())
    })
    .unwrap();
}

#[test]
fn like_fallback_caps_each_repo_at_60() {
    let s = store_with_projects(&[(1, "p")]);
    custom_repo(&s, "c", 80, |i| format!("build {i}"));
    custom_repo(&s, "d", 80, |i| format!("guide {i}"));
    let rsks = ["1|c|main".to_string(), "1|d|main".to_string()];
    s.read(|c| {
        let got = discovery_candidates(c, &rsks, None, None, &["ui".to_string()], 12)?;
        for rsk in &rsks {
            assert_eq!(got.get(rsk).map_or(0, Vec::len), 60, "{rsk}");
        }
        Ok(())
    })
    .unwrap();
}
