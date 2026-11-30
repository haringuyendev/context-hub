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
