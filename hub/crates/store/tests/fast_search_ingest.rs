//! Port of tests/server-fast-search-ingest.test.ts: the discovery graph inside a code index and standalone. The HTTP and MCP cases
//! (submit-discovery, hub_submit logging) belong to the server crate.
mod common;

use common::{
    count, http_error, ingest, mini_his, new_user, store_with_projects, strings, submission,
};
use ctxhub_core::format::{DiscoveryEdge, DiscoveryNode};
use ctxhub_index::discovery::normalize_graphify_json;
use ctxhub_store::auth::HttpError;
use ctxhub_store::auth::Role;
use ctxhub_store::ingest::ingest_index;
use ctxhub_store::ingest_discovery::{
    ingest_discovery, ingest_standalone_discovery, DiscoveryStatus, StandaloneDiscoveryInput,
};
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
fn stores_discovery_nodes_excludes_external_nodes_from_fts_replaces_cleanly_and_cleans_up_on_delete(
) {
    let dir = tempfile::tempdir().unwrap();
    let s = store();
    let mut index = mini_his();
    index.repo = "mini-his".into();
    index.branch = "main".into();
    index.commit = "c1".into();
    let dg = index.discovery_graph.as_mut().unwrap();
    dg.nodes.push(DiscoveryNode {
        id: "ext:lib".into(),
        label: "SomeExternalLib".into(),
        file: None,
        line: None,
        kind: Some("external".into()),
        community: 0,
        degree: Some(1),
    });
    let first = dg.nodes[0].id.clone();
    dg.edges.push(DiscoveryEdge {
        src: first,
        dst: "ext:lib".into(),
        relation: "imports".into(),
        confidence: Some("EXTRACTED".into()),
        weight: None,
    });
    let (n_nodes, n_communities) = (dg.nodes.len() as i64, dg.communities.len() as i64);

    let (_, _) = ingest(&s, 1, &index);
    assert_eq!(discovery_nodes(&s), n_nodes);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM summary WHERE scope_kind = 'discovery'"
        ),
        1
    );
    assert_eq!(count(&s, "SELECT count(*) FROM community"), n_communities);
    // The external node is a node but is not searchable.
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node WHERE kind = 'external' AND name = 'SomeExternalLib'"
        ),
        1
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'SomeExternalLib'"
        ),
        0
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_trigram WHERE node_trigram MATCH 'someexternallib'"
        ),
        0
    );
    assert_eq!(
        count(&s, "SELECT count(*) FROM edge WHERE kind = 'imports'"),
        1
    );

    // Commit c2 replaces the discovery rows of c1.
    index.commit = "c2".into();
    index.ancestors = vec!["c1".into()];
    let (r2, _) = ingest(&s, 1, &index);
    assert_eq!(discovery_nodes(&s), n_nodes);
    assert_eq!(count(&s, "SELECT count(*) FROM community"), n_communities);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM summary WHERE scope_kind = 'discovery'"
        ),
        1
    );

    delete_submission(&s, dir.path(), r2).unwrap();
    for t in [
        "node",
        "edge",
        "node_fts",
        "node_trigram",
        "community",
        "summary",
    ] {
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
    assert_eq!(
        count(&s, "SELECT count(*) FROM node"),
        0,
        "the whole ingest is rolled back"
    );
    assert!(
        !format!("{:?}", ingest_index(&s, 1, id, &index).unwrap_err()).contains(&fake_aws_key())
    );
}

#[test]
fn a_secret_in_a_standalone_graph_is_rejected_and_an_invalid_one_too() {
    let s = store();
    let graph = json!({ "version": 1, "producer": "graphify-v1", "hub_threshold": 1,
        "nodes": [{ "id": "x", "label": fake_aws_key(), "community": 0 }], "edges": [], "communities": [] });
    assert_eq!(
        http(ingest_discovery(&s, 1, "go-gw", "main", &graph).unwrap_err()),
        (422, "secret_found".to_string())
    );
    let mut bad = graph.clone();
    bad["producer"] = json!("someone-else");
    assert_eq!(
        http(ingest_discovery(&s, 1, "go-gw", "main", &bad).unwrap_err()),
        (422, "invalid_discovery_graph".to_string())
    );
    assert_eq!(
        http(ingest_discovery(&s, 1, "go-gw", "main", &json!({ "nodes": [] })).unwrap_err()),
        (422, "invalid_discovery_graph".to_string())
    );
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
    assert_eq!(
        ingest_discovery(&s, 1, "py-ml", &index.branch, &dg).unwrap(),
        2
    );
    assert_eq!(discovery_nodes(&s), 2);
    assert_eq!(count(&s, "SELECT count(*) FROM node"), index_nodes + 2);
    assert_eq!(strings(&s, "SELECT a.name || '>' || b.name FROM edge e JOIN node a ON a.id = e.src JOIN node b ON b.id = e.dst WHERE e.kind = 'calls' AND a.key LIKE 'discovery:%'"), ["train_model>evaluate_auc"]);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_fts WHERE node_fts MATCH 'train'"
        ),
        1
    );

    // Again: replaced, not added.
    assert_eq!(
        ingest_discovery(&s, 1, "py-ml", &index.branch, &dg).unwrap(),
        2
    );
    assert_eq!(discovery_nodes(&s), 2);
    assert_eq!(
        count(&s, "SELECT count(*) FROM community"),
        dg["communities"].as_array().unwrap().len() as i64
    );
    // A new index without a discovery graph leaves the standalone graph in place.
    ingest(&s, 1, &index);
    assert_eq!(discovery_nodes(&s), 2);
}

#[test]
fn standalone_discovery_refuses_ba_and_ingests_graphify_graph_json_for_a_polyglot_repo() {
    let s = store();
    let (dev, ba) = (
        new_user(&s, "dev1", Role::Dev),
        new_user(&s, "ba1", Role::Ba),
    );
    let graph = json!({
        "directed": true,
        "nodes": [
            { "id": "py:train", "label": "train_model", "source_file": "ml/train.py", "source_location": "L10", "file_type": "code" },
            { "id": "py:eval", "label": "evaluate_auc", "source_file": "ml/eval.py", "source_location": "L25", "file_type": "code" },
        ],
        "links": [{ "source": "py:train", "target": "py:eval", "relation": "calls", "confidence": "EXTRACTED" }],
    });
    let input = |commit: Option<&'static str>, ancestors: Vec<String>| StandaloneDiscoveryInput {
        project: "his",
        repo: "py-ml",
        branch: None,
        commit,
        ancestors,
        graph: &graph,
    };
    let denied = ingest_standalone_discovery(&s, &ba, &input(None, vec![])).unwrap_err();
    assert_eq!(http_error(&denied).0, 403);

    let ok = ingest_standalone_discovery(&s, &dev, &input(Some("py1"), vec![])).unwrap();
    assert_eq!(
        (ok.status, ok.producer.as_str(), ok.nodes),
        (DiscoveryStatus::Created, "graphify-v1", 2)
    );
    assert_eq!(
        strings(
            &s,
            "SELECT kind || '|' || \"commit\" || '|' || branch FROM submissions"
        ),
        ["discovery-graph|py1|main"]
    );
    assert_eq!(discovery_nodes(&s), 2);

    let replaced =
        ingest_standalone_discovery(&s, &dev, &input(Some("py2"), vec!["py1".into()])).unwrap();
    assert_eq!(
        (replaced.status, replaced.id),
        (DiscoveryStatus::Replaced, ok.id)
    );
    assert_eq!(strings(&s, "SELECT \"commit\" FROM repo_state"), ["py2"]);
    assert_eq!(discovery_nodes(&s), 2);

    // A commit that is an ancestor of the current one must not overwrite it.
    let stale = ingest_standalone_discovery(&s, &dev, &input(Some("py1"), vec![])).unwrap();
    assert_eq!(stale.status, DiscoveryStatus::Stale);
    assert_eq!(strings(&s, "SELECT \"commit\" FROM repo_state"), ["py2"]);
}

#[test]
fn standalone_discovery_rejects_secrets_and_unknown_projects_and_bad_graphs() {
    let s = store();
    let dev = new_user(&s, "dev1", Role::Dev);
    let go = |project: &'static str, graph: serde_json::Value| {
        ingest_standalone_discovery(
            &s,
            &dev,
            &StandaloneDiscoveryInput {
                project,
                repo: "go-gw",
                branch: None,
                commit: None,
                ancestors: vec![],
                graph: &graph,
            },
        )
        .unwrap_err()
    };
    let secret = json!({ "nodes": [{ "id": "x", "label": fake_aws_key() }], "links": [] });
    assert_eq!(
        http_error(&go("his", secret)),
        (422, "secret_found".to_string())
    );
    assert_eq!(
        http_error(&go("nope", json!({ "nodes": [], "links": [] }))),
        (404, "project_not_found".to_string())
    );
    assert_eq!(
        http_error(&go("his", json!("not an object"))),
        (422, "invalid_discovery_graph".to_string())
    );
    assert_eq!(count(&s, "SELECT count(*) FROM submissions"), 0);
}
