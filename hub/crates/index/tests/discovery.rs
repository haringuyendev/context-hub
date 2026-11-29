//! Port of tests/engine-discovery.test.ts
mod common;

use common::{copy_dir, fixtures};
use ctxhub_index::build::{build_index, BuildOptions};
use ctxhub_index::discovery::{
    build_discovery, cluster_louvain, discovery_from_graph, normalize_graphify_json, WeightedEdge,
};
use serde_json::json;
use std::collections::BTreeSet;

fn edge(a: &str, b: &str, weight: Option<f64>) -> WeightedEdge {
    WeightedEdge {
        src: a.into(),
        dst: b.into(),
        weight,
    }
}

#[test]
fn cluster_louvain_separates_dense_communities_deterministically_regardless_of_input_order() {
    let nodes_a = ["a1", "a2", "a3", "a4"];
    let nodes_b = ["b1", "b2", "b3", "b4"];
    let edges = vec![
        // Clique A
        edge("a1", "a2", None),
        edge("a1", "a3", None),
        edge("a1", "a4", None),
        edge("a2", "a3", None),
        edge("a2", "a4", None),
        edge("a3", "a4", None),
        // Clique B
        edge("b1", "b2", None),
        edge("b1", "b3", None),
        edge("b1", "b4", None),
        edge("b2", "b3", None),
        edge("b2", "b4", None),
        edge("b3", "b4", None),
        // Weak single bridge
        edge("a4", "b1", Some(0.5)),
    ];
    let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let c1 = cluster_louvain(&[ids(&nodes_a), ids(&nodes_b)].concat(), &edges);
    let mut rev_nodes = ids(&nodes_b);
    rev_nodes.reverse();
    let mut rev_a = ids(&nodes_a);
    rev_a.reverse();
    let mut rev_edges = edges.clone();
    rev_edges.reverse();
    let c2 = cluster_louvain(&[rev_nodes, rev_a].concat(), &rev_edges);

    assert_eq!(c1, c2);
    let comm_a: BTreeSet<u32> = nodes_a.iter().map(|id| c1[*id]).collect();
    let comm_b: BTreeSet<u32> = nodes_b.iter().map(|id| c1[*id]).collect();
    assert_eq!(comm_a.len(), 1);
    assert_eq!(comm_b.len(), 1);
    assert_ne!(comm_a.iter().next(), comm_b.iter().next());
}

fn opts(repo: &std::path::Path, graph_json: Option<std::path::PathBuf>) -> BuildOptions {
    common::clear_workdir();
    BuildOptions {
        repo: repo.to_path_buf(),
        full: true,
        graph_json,
    }
}

#[test]
fn produces_ctxhub_louvain_discovery_graph_with_code_markdown_docs_and_links_on_mini_his() {
    let repo = tempfile::tempdir().unwrap();
    copy_dir(&fixtures().join("mini-his"), repo.path());
    std::fs::create_dir_all(repo.path().join("docs")).unwrap();
    std::fs::write(
        repo.path().join("docs/overview.md"),
        "# Overview\n\nSee [Prescription](prescription.md) and `CUPrescription`.\n\n## Flow\nCalls service.\n",
    )
    .unwrap();
    std::fs::write(
        repo.path().join("docs/prescription.md"),
        "# Prescription\n\nDetails of prescription module.\n",
    )
    .unwrap();

    let index = build_index(&opts(repo.path(), None)).unwrap();
    let dg = index.discovery_graph.expect("discovery_graph");
    assert_eq!(dg.version, 1);
    assert_eq!(dg.producer, "ctxhub-louvain");
    assert!(dg.hub_threshold.as_f64().unwrap() >= 50.0);
    assert!(dg.nodes.iter().any(|n| n.kind.as_deref() == Some("code")));
    assert!(dg
        .nodes
        .iter()
        .any(|n| n.kind.as_deref() == Some("document")
            && n.file.as_deref() == Some("docs/overview.md")));
    assert!(dg
        .nodes
        .iter()
        .any(|n| n.kind.as_deref() == Some("section") && n.label == "Flow"));
    assert!(dg.edges.iter().any(|e| e.relation == "links_to"
        && e.src == "doc:docs/overview.md"
        && e.dst == "doc:docs/prescription.md"));
    assert!(dg
        .edges
        .iter()
        .any(|e| e.relation == "defines" && e.src == "doc:docs/overview.md"));
    assert!(!dg.communities.is_empty());
    for c in &dg.communities {
        let cohesion = c.cohesion.as_f64().unwrap();
        assert!((0.0..=1.0).contains(&cohesion));
        assert!(c.node_count >= 1);
    }
}

#[test]
fn accepts_graph_json_path_in_build_index_and_redacts_secrets_inside_discovery_graph() {
    let repo = tempfile::tempdir().unwrap();
    copy_dir(&fixtures().join("mini-his"), repo.path());
    let work = tempfile::tempdir().unwrap();
    let g_path = work.path().join("graph.json");
    std::fs::write(
        &g_path,
        json!({
            "directed": true,
            "nodes": [
                { "id": "py:auth.verify", "label": "verify_token", "source_file": "auth/verify.py", "source_location": "L42", "file_type": "code", "community": 0 },
                { "id": "ext:jwt", "label": "pyjwt", "file_type": "external", "community": 0 },
            ],
            "links": [{ "source": "py:auth.verify", "target": "ext:jwt", "relation": "imports", "confidence": "EXTRACTED" }],
        })
        .to_string(),
    )
    .unwrap();

    let index = build_index(&opts(repo.path(), Some(g_path))).unwrap();
    let dg = index.discovery_graph.unwrap();
    assert_eq!(dg.producer, "graphify-v1");
    assert_eq!(
        dg.nodes
            .iter()
            .find(|n| n.id == "py:auth.verify")
            .unwrap()
            .line,
        Some(42)
    );
    assert_eq!(
        dg.nodes
            .iter()
            .find(|n| n.id == "ext:jwt")
            .unwrap()
            .kind
            .as_deref(),
        Some("external")
    );

    // Secrets inside external graph.json are redacted by assemble and recorded in warnings
    let fake_aws_key = format!("AKIA{}", "1234567890ABCDEF");
    let secret_path = work.path().join("secret.json");
    std::fs::write(&secret_path, json!({ "nodes": [{ "id": "n1", "label": fake_aws_key, "source_file": "a.py" }], "links": [] }).to_string()).unwrap();
    let redacted = build_index(&opts(repo.path(), Some(secret_path))).unwrap();
    assert!(!serde_json::to_string(&redacted.discovery_graph)
        .unwrap()
        .contains(&fake_aws_key));
    assert!(redacted
        .warnings
        .iter()
        .any(|w| w.reason.starts_with("redacted:aws_key")));
}

#[test]
fn normalize_graphify_json_parses_node_link_json_source_location_src_tgt_and_assigns_louvain() {
    let dg = normalize_graphify_json(&json!({
        "directed": true,
        "nodes": [
            { "id": "go:router.New", "label": "NewRouter", "source_file": "internal/router.go", "source_location": "L15", "file_type": "code" },
            { "id": "go:auth.Login", "label": "Login", "source_file": "internal/auth.go", "source_location": "L88", "file_type": "code" },
            { "id": "doc:arch", "label": "Architecture", "source_file": "docs/arch.md", "file_type": "document" },
            { "id": "ext:stdlib", "label": "net/http", "file_type": "external" },
        ],
        "links": [
            { "_src": "go:router.New", "_tgt": "go:auth.Login", "relation": "calls", "confidence": "EXTRACTED" },
            { "source": "doc:arch", "target": "go:router.New", "relation": "documents", "confidence": "INFERRED" },
            { "source": "go:router.New", "target": "ext:stdlib", "relation": "imports", "confidence": "EXTRACTED" },
        ],
    }))
    .unwrap();

    assert_eq!(dg.version, 1);
    assert_eq!(dg.producer, "graphify-v1");
    let router = dg.nodes.iter().find(|n| n.id == "go:router.New").unwrap();
    assert_eq!(
        (
            router.file.as_deref(),
            router.line,
            router.kind.as_deref(),
            router.degree
        ),
        (Some("internal/router.go"), Some(15), Some("code"), Some(3))
    );
    assert_eq!(
        dg.nodes
            .iter()
            .find(|n| n.id == "doc:arch")
            .unwrap()
            .kind
            .as_deref(),
        Some("document")
    );
    assert_eq!(
        dg.nodes
            .iter()
            .find(|n| n.id == "ext:stdlib")
            .unwrap()
            .kind
            .as_deref(),
        Some("external")
    );
    assert_eq!(dg.edges.len(), 3);
    assert!(!dg.communities.is_empty());
    assert!(build_discovery(None, &[], &[]).is_none());
}

#[test]
fn normalize_graphify_json_rejects_non_objects_and_missing_nodes() {
    assert!(normalize_graphify_json(&json!([1]))
        .unwrap_err()
        .to_string()
        .starts_with("invalid_discovery_graph"));
    assert!(normalize_graphify_json(&json!({ "links": [] }))
        .unwrap_err()
        .to_string()
        .contains("missing nodes array"));
}

#[test]
fn discovery_from_graph_of_an_empty_graph_has_no_nodes() {
    let g = ctxhub_core::format::Graph {
        files: vec![],
        symbols: vec![],
        edges: vec![],
        routes: vec![],
        entities: vec![],
        flows: vec![],
        unresolved: vec![],
        contracts: vec![],
    };
    let dg = discovery_from_graph(&g, &[]);
    assert!(dg.nodes.is_empty() && dg.communities.is_empty());
    assert_eq!(dg.hub_threshold.as_u64(), Some(50));
}
