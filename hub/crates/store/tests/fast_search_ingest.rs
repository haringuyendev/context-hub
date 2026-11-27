//! Port of tests/server-fast-search-ingest.test.ts: the discovery graph inside a code index and standalone. The HTTP and MCP cases
//! (submit-discovery, hub_submit logging) belong to the server crate.
mod common;

use common::{count, ingest, mini_his, store_with_projects, strings, submission};
use ctxhub_core::format::{DiscoveryEdge, DiscoveryNode};
use ctxhub_index::discovery::normalize_graphify_json;
use ctxhub_store::auth::HttpError;
use ctxhub_store::ingest::ingest_index;
use ctxhub_store::ingest_discovery::ingest_discovery;
use ctxhub_store::submissions::delete_submission;
use ctxhub_store::Store;
use serde_json::json;

fn fake_aws_key() -> String {
    format!("AKIA{}", "1234567890ABCDEF")
}

fn store() -> Store {
    store_with_projects(&[(1, "his")])
}

fn http(e: anyhow::Error) -> (u16, String) {
    let h = e.downcast_ref::<HttpError>().expect("HttpError");
    (h.status, h.message.clone())
}

fn discovery_nodes(s: &Store) -> i64 {
    count(s, "SELECT count(*) FROM node WHERE key LIKE 'discovery:%'")
}

#[test]
fn stores_discovery_nodes_excludes_external_nodes_from_fts_replaces_cleanly_and_cleans_up_on_delete() {
    let dir = tempfile::tempdir().unwrap();
    let s = store();
    let mut index = mini_his();
    index.repo = "mini-his".into();
    index.branch = "main".into();
    index.commit = "c1".into();
    let dg = index.discovery_graph.as_mut().unwrap();
    dg.nodes.push(DiscoveryNode { id: "ext:lib".into(), label: "SomeExternalLib".into(), file: None, line: None, kind: Some("external".into()), community: 0, degree: Some(1) });
    let first = dg.nodes[0].id.clone();
    dg.edges.push(DiscoveryEdge { src: first, dst: "ext:lib".into(), relation: "imports".into(), confidence: Some("EXTRACTED".into()), weight: None });
    let (n_nodes, n_communities) = (dg.nodes.len() as i64, dg.communities.len() as i64);

    let (_, _) = ingest(&s, 1, &index);
    assert_eq!(discovery_nodes(&s), n_nodes);
    assert_eq!(count(&s, "SELECT count(*) FROM summary WHERE scope_kind = 'discovery'"), 1);
    assert_eq!(count(&s, "SELECT count(*) FROM community"), n_communities);
    // The external node is a node but is not searchable.
    assert_eq!(count(&s, "SELECT count(*) FROM node WHERE kind = 'external' AND name = 'SomeExternalLib'"), 1);
    assert_eq!(count(&s, "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'SomeExternalLib'"), 0);
    assert_eq!(count(&s, "SELECT count(*) FROM node_trigram WHERE node_trigram MATCH 'someexternallib'"), 0);
    assert_eq!(count(&s, "SELECT count(*) FROM edge WHERE kind = 'imports'"), 1);

    // Commit c2 replaces the discovery rows of c1.
    index.commit = "c2".into();
    index.ancestors = vec!["c1".into()];
    let (r2, _) = ingest(&s, 1, &index);
    assert_eq!(discovery_nodes(&s), n_nodes);
    assert_eq!(count(&s, "SELECT count(*) FROM community"), n_communities);
    assert_eq!(count(&s, "SELECT count(*) FROM summary WHERE scope_kind = 'discovery'"), 1);

    delete_submission(&s, dir.path(), r2).unwrap();
    for t in ["node", "edge", "node_fts", "node_trigram", "community", "summary"] {
        assert_eq!(count(&s, &format!("SELECT count(*) FROM {t}")), 0, "{t}");
    }
}

#[test]
fn rejects_secrets_inside_discovery_graph() {
    let s = store();
    let mut index = mini_his();
    index.discovery_graph.as_mut().unwrap().nodes[0].label = fake_aws_key();
    let id = submission(&s, 1, &index);
    let err = ingest_index(&s, 1, id, &index).unwrap_err();
    assert_eq!(http(err), (422, "secret_found".to_string()));
    assert_eq!(count(&s, "SELECT count(*) FROM node"), 0, "the whole ingest is rolled back");
    assert!(!format!("{:?}", ingest_index(&s, 1, id, &index).unwrap_err()).contains(&fake_aws_key()));
}

#[test]
fn a_secret_in_a_standalone_graph_is_rejected_and_an_invalid_one_too() {
    let s = store();
    let graph = json!({ "version": 1, "producer": "graphify-v1", "hub_threshold": 1,
        "nodes": [{ "id": "x", "label": fake_aws_key(), "community": 0 }], "edges": [], "communities": [] });
    assert_eq!(http(ingest_discovery(&s, 1, "go-gw", "main", &graph).unwrap_err()), (422, "secret_found".to_string()));
    let mut bad = graph.clone();
    bad["producer"] = json!("someone-else");
    assert_eq!(http(ingest_discovery(&s, 1, "go-gw", "main", &bad).unwrap_err()), (422, "invalid_discovery_graph".to_string()));
    assert_eq!(http(ingest_discovery(&s, 1, "go-gw", "main", &json!({ "nodes": [] })).unwrap_err()), (422, "invalid_discovery_graph".to_string()));
    assert_eq!(count(&s, "SELECT count(*) FROM node"), 0);
}

#[test]
fn a_graphify_graph_json_is_ingested_replaced_and_leaves_the_index_alone() {
    let s = store();
    let mut index = mini_his();
    index.repo = "py-ml".into();
    index.discovery_graph = None;
    ingest(&s, 1, &index);
    let index_nodes = count(&s, "SELECT count(*) FROM node");

    let raw = json!({
        "directed": true,
        "nodes": [
            { "id": "py:train", "label": "train_model", "source_file": "ml/train.py", "source_location": "L10", "file_type": "code" },
            { "id": "py:eval", "label": "evaluate_auc", "source_file": "ml/eval.py", "source_location": "L25", "file_type": "code" },
        ],
        "links": [{ "source": "py:train", "target": "py:eval", "relation": "calls", "confidence": "EXTRACTED" }],
    });
    let dg = serde_json::to_value(normalize_graphify_json(&raw).unwrap()).unwrap();
    assert_eq!(ingest_discovery(&s, 1, "py-ml", &index.branch, &dg).unwrap(), 2);
    assert_eq!(discovery_nodes(&s), 2);
    assert_eq!(count(&s, "SELECT count(*) FROM node"), index_nodes + 2);
    assert_eq!(strings(&s, "SELECT a.name || '>' || b.name FROM edge e JOIN node a ON a.id = e.src JOIN node b ON b.id = e.dst WHERE e.kind = 'calls' AND a.key LIKE 'discovery:%'"), ["train_model>evaluate_auc"]);
    assert_eq!(count(&s, "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'train'"), 1);

    // Again: replaced, not added.
    assert_eq!(ingest_discovery(&s, 1, "py-ml", &index.branch, &dg).unwrap(), 2);
    assert_eq!(discovery_nodes(&s), 2);
    assert_eq!(count(&s, "SELECT count(*) FROM community"), dg["communities"].as_array().unwrap().len() as i64);
    // A new index without a discovery graph leaves the standalone graph in place.
    ingest(&s, 1, &index);
    assert_eq!(discovery_nodes(&s), 2);
}
