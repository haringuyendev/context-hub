//! Port of tests/server-graph-ingest.test.ts. The g_* tables are gone: symbols, routes, entities, flows and contracts are nodes,
//! graph edges, flow steps and contract links are edges (see ingest.rs for the table).
mod common;

use common::{count, ingest, mini_his, mini_ts, store_with_projects, strings, submission};
use ctxhub_core::format::{GContract, IndexJson};
use ctxhub_store::ingest::ingest_index;
use ctxhub_store::submissions::delete_submission;
use ctxhub_store::Store;
use std::collections::BTreeSet;

fn store() -> Store {
    store_with_projects(&[(1, "his"), (2, "other")])
}

fn kind_n(s: &Store, kind: &str) -> i64 {
    count(
        s,
        &format!("SELECT count(*) FROM node WHERE kind = '{kind}'"),
    )
}

fn links(s: &Store) -> Vec<String> {
    strings(
        s,
        "SELECT reason || '/' || confidence FROM edge WHERE kind = 'contract_link' ORDER BY 1",
    )
}

#[test]
fn ingesting_an_index_with_a_graph_fills_every_kind() {
    let s = store();
    let his = mini_his();
    let g = his.graph.as_ref().unwrap();
    assert!(!g.symbols.is_empty() && !g.routes.is_empty());
    let (_, report) = ingest(&s, 1, &his);
    let ids: BTreeSet<_> = g
        .symbols
        .iter()
        .map(|x| &x.id)
        .chain(his.symbols.iter().map(|x| &x.id))
        .collect();
    assert_eq!(report.deduped, 0);
    assert_eq!(
        report.skipped_edges, 0,
        "every graph edge and call of the fixture ends at a node"
    );
    assert_eq!(kind_n(&s, "symbol") as usize, ids.len());
    let paths: BTreeSet<_> = his
        .files
        .iter()
        .chain(g.files.iter().map(|f| &f.path))
        .collect();
    assert_eq!(kind_n(&s, "file") as usize, paths.len());
    let routes: BTreeSet<_> = g
        .routes
        .iter()
        .map(|r| (&r.verb, &r.path, &r.handler))
        .collect();
    assert_eq!(kind_n(&s, "route") as usize, routes.len());
    assert_eq!(
        kind_n(&s, "flow") as usize,
        g.flows.iter().map(|f| &f.id).collect::<BTreeSet<_>>().len()
    );
    let contracts: BTreeSet<_> = g
        .contracts
        .iter()
        .map(|c| (&c.role, &c.verb, &c.path, &c.symbol))
        .collect();
    assert_eq!(kind_n(&s, "contract") as usize, contracts.len());
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node WHERE kind = 'entity' AND key NOT LIKE 'table:%'"
        ) as usize,
        g.entities
            .iter()
            .map(|e| &e.id)
            .collect::<BTreeSet<_>>()
            .len()
    );
    // Every graph edge whose ends are nodes of the index is an edge row; the rest are counted, not lost silently.
    for e in &g.edges {
        let n = count(
            &s,
            &format!(
                "SELECT count(*) FROM edge e JOIN node a ON a.id = e.src JOIN node b ON b.id = e.dst
                 WHERE e.kind = '{}' AND a.key = '{}' AND (b.key = '{}' OR (b.kind = 'route' AND b.name = '{}'))",
                e.kind, e.src.replace('\'', "''"), e.dst.replace('\'', "''"), e.dst.replace('\'', "''")
            ),
        );
        assert!(n == 1 || report.skipped_edges > 0, "{e:?}");
    }
    let steps: usize = g.flows.iter().map(|f| f.steps.len()).sum();
    assert!(count(&s, "SELECT count(*) FROM edge WHERE kind = 'step'") as usize <= steps);
    assert!(count(&s, "SELECT count(*) FROM edge WHERE kind = 'step'") > 0);
    // Words inside route paths are searchable.
    let word = g.routes[0]
        .path
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|w| !w.is_empty())
        .unwrap()
        .to_lowercase();
    let hits = count(&s, &format!("SELECT count(*) FROM node_fts f JOIN node n ON n.id = f.rowid WHERE node_fts MATCH '\"{word}\"' AND n.kind IN ('route', 'symbol')"));
    assert!(hits > 0, "no hit for {word}");
}

#[test]
fn an_index_without_a_graph_still_ingests() {
    let s = store();
    let mut plain = mini_his();
    plain.graph = None;
    ingest(&s, 1, &plain);
    assert_eq!(kind_n(&s, "symbol") as usize, plain.symbols.len());
    for kind in ["route", "flow", "contract"] {
        assert_eq!(kind_n(&s, kind), 0, "{kind}");
    }
    assert_eq!(
        count(&s, "SELECT count(*) FROM edge WHERE kind = 'step'"),
        0
    );
}

#[test]
fn replacing_a_submission_removes_its_old_graph_rows() {
    let s = store();
    let his = mini_his();
    ingest(&s, 1, &his);
    let (nodes, edges, fts) = (
        count(&s, "SELECT count(*) FROM node"),
        count(&s, "SELECT count(*) FROM edge"),
        count(&s, "SELECT count(*) FROM node_fts"),
    );
    let ids = strings(&s, "SELECT group_concat(id) FROM node ORDER BY id");
    ingest(&s, 1, &his);
    assert_eq!(
        (
            count(&s, "SELECT count(*) FROM node"),
            count(&s, "SELECT count(*) FROM edge"),
            count(&s, "SELECT count(*) FROM node_fts")
        ),
        (nodes, edges, fts)
    );
    assert_eq!(
        strings(&s, "SELECT group_concat(id) FROM node ORDER BY id"),
        ids
    );
    // An index that dropped its graph drops the graph nodes.
    let mut plain = his.clone();
    plain.graph = None;
    ingest(&s, 1, &plain);
    assert_eq!(kind_n(&s, "route"), 0);
    assert_eq!(count(&s, "SELECT count(*) FROM node_fts f WHERE NOT EXISTS (SELECT 1 FROM node n WHERE n.id = f.rowid)"), 0);
}

#[test]
fn deleting_a_submission_removes_its_graph_rows_and_its_links() {
    let dir = tempfile::tempdir().unwrap();
    let s = store();
    let (provider, consumer) = (mini_his(), mini_ts());
    let (provider_id, _) = ingest(&s, 1, &provider);
    let (consumer_id, _) = ingest(&s, 1, &consumer);
    assert!(!links(&s).is_empty());
    delete_submission(&s, dir.path(), provider_id).unwrap();
    assert!(links(&s).is_empty());
    assert_eq!(
        count(
            &s,
            &format!(
                "SELECT count(*) FROM node WHERE rsk = '1|{}|{}'",
                provider.repo, provider.branch
            )
        ),
        0
    );
    assert!(kind_n(&s, "symbol") as usize >= consumer.graph.as_ref().unwrap().symbols.len());
    delete_submission(&s, dir.path(), consumer_id).unwrap();
    for t in ["node", "edge", "node_fts", "node_trigram", "commit_fts"] {
        assert_eq!(count(&s, &format!("SELECT count(*) FROM {t}")), 0, "{t}");
    }
}

#[test]
fn the_mini_ts_consumer_links_to_the_mini_his_provider_with_an_exact_match() {
    let s = store();
    let (his, ts) = (mini_his(), mini_ts());
    assert_ne!(ts.repo, his.repo);
    ingest(&s, 1, &his);
    ingest(&s, 1, &ts);
    let exact = strings(
        &s,
        "SELECT json_extract(p.attrs, '$.verb') || ' ' || json_extract(p.attrs, '$.path') FROM edge l
         JOIN node p ON p.id = l.dst WHERE l.kind = 'contract_link' AND l.reason = 'exact' AND l.confidence = 'high'",
    );
    assert!(!exact.is_empty());
    let consumers: BTreeSet<String> = ts
        .graph
        .as_ref()
        .unwrap()
        .contracts
        .iter()
        .filter(|c| c.role == "consumer")
        .map(|c| format!("{} {}", c.verb, c.path))
        .collect();
    for e in exact {
        assert!(consumers.contains(&e), "{e}");
    }
}

#[test]
fn a_provider_in_another_project_is_never_linked() {
    let s = store();
    let (his, ts) = (mini_his(), mini_ts());
    ingest(&s, 2, &his);
    ingest(&s, 1, &ts);
    assert!(links(&s).is_empty());
    ingest(&s, 1, &his);
    assert!(!links(&s).is_empty());
    assert_eq!(
        count(&s, "SELECT count(*) FROM edge l JOIN node p ON p.id = l.dst JOIN node c ON c.id = l.src WHERE l.kind = 'contract_link' AND p.rsk NOT LIKE '1|%'"),
        0
    );
}

#[test]
fn a_param_segment_links_with_match_param_when_no_exact_provider_exists() {
    let s = store();
    let (his, ts) = (mini_his(), mini_ts());
    let provider = |path: &str| -> IndexJson {
        let mut idx = his.clone();
        idx.repo = "prov".into();
        idx.graph.as_mut().unwrap().contracts = vec![GContract {
            role: "provider".into(),
            verb: "GET".into(),
            path: path.into(),
            symbol: "p#h".into(),
        }];
        idx
    };
    let mut consumer = ts.clone();
    consumer.graph.as_mut().unwrap().contracts = vec![GContract {
        role: "consumer".into(),
        verb: "GET".into(),
        path: "/api/kham/{}".into(),
        symbol: "c.ts".into(),
    }];
    ingest(&s, 1, &provider("/api/kham/5"));
    ingest(&s, 1, &consumer);
    assert_eq!(links(&s), ["param/low"]);
    ingest(&s, 1, &provider("/api/kham/{}"));
    assert_eq!(links(&s), ["exact/high"]);
}

#[test]
fn the_symbol_rows_do_not_depend_on_the_graph() {
    let his = mini_his();
    let mut plain = his.clone();
    plain.graph = None;
    let snapshot = |idx: &IndexJson| {
        let s = store();
        ingest(&s, 1, idx);
        let ids: BTreeSet<&str> = his.symbols.iter().map(|x| x.id.as_str()).collect();
        let rows = strings(&s, "SELECT key || '|' || name || '|' || coalesce(file, '') || '|' || coalesce(line, '') || '|' || json_extract(attrs, '$.signature') FROM node WHERE kind = 'symbol' ORDER BY key");
        rows.into_iter()
            .filter(|r| ids.contains(r.split('|').next().unwrap()))
            .collect::<Vec<_>>()
    };
    let (with, without) = (snapshot(&his), snapshot(&plain));
    assert!(with.len() > 10);
    assert_eq!(with, without);
    assert_eq!(with.len(), his.symbols.len());
}

#[test]
fn contracts_of_a_removed_graph_leave_no_links() {
    let s = store();
    let (his, ts) = (mini_his(), mini_ts());
    ingest(&s, 1, &his);
    ingest(&s, 1, &ts);
    assert!(!links(&s).is_empty());
    let mut bare = his.clone();
    bare.graph = None;
    let id = submission(&s, 1, &bare);
    ingest_index(&s, 1, id, &bare).unwrap();
    assert!(links(&s).is_empty());
}
