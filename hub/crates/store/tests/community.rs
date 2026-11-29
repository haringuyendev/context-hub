//! Leiden (store::community) and the code communities an ingest leaves.
mod common;

use common::{count, ingest, mini_his, store_with_projects, strings};
use ctxhub_store::community::{leiden, recompute, SEED};
use std::collections::BTreeSet;

fn clique(base: u32, n: u32) -> Vec<(u32, u32, f32)> {
    let mut e = Vec::new();
    for a in 0..n {
        for b in a + 1..n {
            e.push((base + a, base + b, 1.0));
        }
    }
    e
}

#[test]
fn two_cliques_split() {
    let mut edges = clique(0, 5);
    edges.extend(clique(5, 5));
    edges.push((4, 5, 1.0));
    let c = leiden(10, &edges, SEED);
    assert_eq!(c.len(), 10);
    assert_eq!(c.iter().collect::<BTreeSet<_>>().len(), 2);
    assert!(c[..5].iter().all(|&x| x == c[0]));
    assert!(c[5..].iter().all(|&x| x == c[5]));
    assert_ne!(c[0], c[5]);
}

fn random_graph(nodes: u32, edges: usize, seed: u64) -> Vec<(u32, u32, f32)> {
    let mut x = seed;
    let mut next = move || {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (x >> 33) as u32
    };
    (0..edges)
        .map(|_| (next() % nodes, next() % nodes, 1.0 + (next() % 3) as f32))
        .collect()
}

#[test]
fn same_seed_same_result() {
    let edges = random_graph(500, 1500, 42);
    let (a, b) = (leiden(500, &edges, SEED), leiden(500, &edges, SEED));
    assert_eq!(a, b);
    assert!(a.iter().collect::<BTreeSet<_>>().len() > 1);
}

#[test]
fn edgeless_graph_keeps_every_node_alone() {
    assert_eq!(leiden(3, &[], SEED), [0, 1, 2]);
    assert!(leiden(0, &[], SEED).is_empty());
}

#[test]
fn planted_partition_is_found() {
    // Four dense groups of 25 joined by a few random edges.
    let mut edges = Vec::new();
    for g in 0..4u32 {
        edges.extend(
            random_graph(25, 200, 100 + g as u64)
                .into_iter()
                .map(|(a, b, w)| (a + g * 25, b + g * 25, w)),
        );
    }
    edges.extend([(0, 25, 1.0), (30, 55, 1.0), (60, 80, 1.0)]);
    let c = leiden(100, &edges, SEED);
    for g in 0..4usize {
        let own: BTreeSet<_> = c[g * 25..g * 25 + 25].iter().collect();
        assert_eq!(own.len(), 1, "group {g} is one community");
    }
    assert_eq!(c.iter().collect::<BTreeSet<_>>().len(), 4);
}

#[test]
fn ingest_writes_code_communities_and_recompute_is_stable() {
    let s = store_with_projects(&[(1, "his")]);
    ingest(&s, 1, &mini_his());
    let rsk = strings(&s, "SELECT DISTINCT rsk FROM node").remove(0);
    let n = count(&s, "SELECT count(*) FROM node WHERE kind = 'community'");
    assert!(n > 0, "the fixture has edges, so it has clusters");
    let first = strings(
        &s,
        "SELECT attrs FROM node WHERE kind = 'community' ORDER BY key",
    );
    assert_eq!(recompute(&s, &rsk).unwrap() as i64, n);
    assert_eq!(
        strings(
            &s,
            "SELECT attrs FROM node WHERE kind = 'community' ORDER BY key"
        ),
        first,
        "same graph, same seed, same communities"
    );
    let discovery = mini_his().discovery_graph.unwrap().communities.len() as i64;
    assert_eq!(
        count(&s, "SELECT count(*) FROM community"),
        discovery,
        "code communities are nodes, the community table is the discovery graph's"
    );
    // Members are index nodes only.
    let bad = count(&s, "SELECT count(*) FROM node c, json_each(c.attrs, '$.members') m LEFT JOIN node ON node.id = m.value WHERE c.kind = 'community' AND node.id IS NULL");
    assert_eq!(bad, 0);
}

#[test]
fn discovery_communities_are_left_alone() {
    let s = store_with_projects(&[(1, "his")]);
    let mut idx = mini_his();
    idx.discovery_graph = Some(
        serde_json::from_value(serde_json::json!({
            "version": 1, "producer": "ctxhub-louvain", "hub_threshold": 10,
            "nodes": [{ "id": "a", "label": "A", "community": 0 }, { "id": "b", "label": "B", "community": 0 }],
            "edges": [{ "src": "a", "dst": "b", "relation": "calls" }],
            "communities": [{ "id": 0, "label": "Disc", "cohesion": 0.5, "node_count": 2, "top_nodes": ["A"] }]
        }))
        .unwrap(),
    );
    ingest(&s, 1, &idx);
    let rsk = strings(&s, "SELECT DISTINCT rsk FROM node").remove(0);
    assert_eq!(
        count(&s, "SELECT count(*) FROM community WHERE level = 0"),
        1
    );
    recompute(&s, &rsk).unwrap();
    recompute(&s, &rsk).unwrap();
    assert_eq!(
        strings(&s, "SELECT label FROM community WHERE level = 0"),
        ["Disc"]
    );
    assert_eq!(
        count(&s, "SELECT count(*) FROM node WHERE key LIKE 'discovery:%'"),
        2
    );
}
