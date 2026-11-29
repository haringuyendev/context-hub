//! Port of tests/server-fast-search.test.ts. The part of the first case that reads tools/list (readOnlyHint annotations) reads the tool table that /mcp
//! serves (`mcp::tools`, checked against the Bun answer in mcp_transport.rs).
mod common;

use common::{copy_dir, fixtures, index_dir, Hub};
use ctxhub_core::config::Conventions;
use ctxhub_store::ingest_discovery::{ingest_standalone_discovery, StandaloneDiscoveryInput};
use ctxhub_store::queries::fast_search::FAST_SEARCH_BYTES;
use ctxhub_store::repos::{enroll_repo, RepoConfig};
use serde_json::{json, Value};

fn create_fast_search_hub(drop_discovery: bool) -> Hub {
    let hub = Hub::new(&["his"]);
    enroll_repo(
        &hub.store,
        &hub.dev,
        &RepoConfig {
            project: "his".into(),
            repo: "mini-his".into(),
            origin: "git@example.com:org/mini-his.git".into(),
            local_path: None,
            conventions: Conventions::HisServer,
            default_branch: "main".into(),
            exclude: vec![],
            feature_regex: "M\\d{2}F\\d{5}".into(),
        },
        false,
    )
    .unwrap();
    let repo = tempfile::tempdir().unwrap();
    copy_dir(&fixtures().join("mini-his"), repo.path());
    std::fs::create_dir_all(repo.path().join("docs")).unwrap();
    std::fs::write(repo.path().join("docs/prescription-guide.md"), "# Prescription Architecture\n\n`CUPrescription` handles M02F00720 prescription verification.\n").unwrap();
    let mut index = index_dir(repo.path());
    index.repo = "mini-his".into();
    index.branch = "main".into();
    index.commit = "abc1234".into();
    if drop_discovery {
        index.discovery_graph = None;
    }
    hub.submit_index("his", &index);
    ctxhub_store::knowledge::put_knowledge(
        &hub.store,
        hub.data_dir(),
        &hub.dev,
        &json!({
            "project": "his", "repo": "mini-his", "kind": "decision", "title": "Quy tac kiem tra CUPrescription",
            "body": "Always verify patient insurance before saving CUPrescription.", "refs": { "features": ["M02F00720"] },
        }),
        None,
    )
    .unwrap();
    hub
}

fn discovery(hub: &Hub, repo: &str, commit: &str, graph: Value) {
    ingest_standalone_discovery(
        &hub.store,
        &hub.dev,
        &StandaloneDiscoveryInput {
            project: "his",
            repo,
            branch: None,
            commit: Some(commit),
            ancestors: vec![],
            graph: &graph,
        },
    )
    .unwrap();
}

fn ids(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x["id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn fast_search_redacts_query_in_tool_log_and_records_usage_mode() {
    let hub = create_fast_search_hub(false);
    assert!(ctxhub_server::mcp::instructions::INSTRUCTIONS.len() < 1280);
    assert!(ctxhub_server::mcp::instructions::INSTRUCTIONS.contains("fast_search"));
    let listed = ctxhub_server::mcp::tools::tool("fast_search")
        .unwrap()
        .listed();
    assert_eq!(
        listed["annotations"],
        json!({ "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false })
    );

    let r = hub.call(
        "fast_search",
        json!({ "query": "what calls CUPrescription" }),
    );
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.len() <= FAST_SEARCH_BYTES);
    assert!(!r.data["seeds"].as_array().unwrap().is_empty());
    assert!(!r.data["communities"].as_array().unwrap().is_empty());
    assert!(r.data["hits"]
        .as_array()
        .unwrap()
        .iter()
        .any(|h| h["kind"] == "knowledge" || h["kind"] == "doc"));
    let repo0 = &r.data["repos"][0];
    assert_eq!(
        (
            repo0["repo"].as_str(),
            repo0["commit"].as_str(),
            repo0["staleness"].as_str()
        ),
        (Some("mini-his"), Some("abc1234"), Some("unknown"))
    );

    // Privacy check: query string is redacted to { bytes } in tool_log
    let args_json: String = hub.store.read(|c| Ok(c.query_row("SELECT args_json FROM tool_log WHERE tool = 'fast_search' ORDER BY id DESC LIMIT 1", [], |r| r.get(0))?)).unwrap();
    assert!(!args_json.contains("CUPrescription"));
    let logged: Value = serde_json::from_str(&args_json).unwrap();
    assert_eq!(
        logged["query"],
        json!({ "bytes": "what calls CUPrescription".len() })
    );

    // Telemetry check: usage table records mode = "fast_search"
    let (tool, mode, served): (String, String, i64) = hub
        .store
        .read(|c| Ok(c.query_row("SELECT tool, mode, served_bytes FROM usage WHERE tool = 'fast_search' ORDER BY id DESC LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?))
        .unwrap();
    assert_eq!(
        (tool.as_str(), mode.as_str()),
        ("fast_search", "fast_search")
    );
    assert!(served > 0);
}

#[test]
fn respects_depth_0_1_2_blocks_transit_through_hub_node_above_hub_threshold_and_handles_external_test_nodes(
) {
    let hub = create_fast_search_hub(false);
    // Build synthetic multi-hop discovery graph with a god-node hub in the middle
    let node = |id: &str, label: &str, file: Option<&str>, line: u32, kind: &str, degree: u32| {
        let mut n =
            json!({ "id": id, "label": label, "kind": kind, "community": 0, "degree": degree });
        if let Some(f) = file {
            n["file"] = json!(f);
            n["line"] = json!(line);
        }
        n
    };
    let nodes = vec![
        node(
            "n:entry",
            "OrderEntry",
            Some("src/OrderEntry.go"),
            10,
            "code",
            1,
        ),
        node(
            "n:god",
            "LoggerHub",
            Some("src/LoggerHub.go"),
            5,
            "code",
            60,
        ),
        node(
            "n:secret_far",
            "FarBehindHub",
            Some("src/Far.go"),
            1,
            "code",
            1,
        ),
        node(
            "n:leaf",
            "InvoiceCalc",
            Some("src/InvoiceCalc.go"),
            22,
            "code",
            2,
        ),
        node("n:leaf2", "TaxRule", Some("src/TaxRule.go"), 33, "code", 1),
        node(
            "n:test",
            "OrderEntryTest",
            Some("tests/OrderEntry.test.go"),
            1,
            "code",
            1,
        ),
        node("ext:pkg", "gorm", None, 0, "external", 1),
    ];
    let edge = |s: &str, d: &str, r: &str| json!({ "src": s, "dst": d, "relation": r, "confidence": "EXTRACTED" });
    let edges = vec![
        edge("n:entry", "n:god", "calls"),
        edge("n:god", "n:secret_far", "calls"),
        edge("n:entry", "n:leaf", "calls"),
        edge("n:leaf", "n:leaf2", "calls"),
        edge("n:entry", "ext:pkg", "imports"),
    ];
    let n = nodes.len();
    discovery(
        &hub,
        "go-billing",
        "gb1",
        json!({
            "version": 1, "producer": "graphify-v1", "hub_threshold": 50, "nodes": nodes, "edges": edges,
            "communities": [{ "id": 0, "label": "Billing", "cohesion": 0.75, "node_count": n, "top_nodes": ["n:entry", "n:leaf"] }],
        }),
    );

    // Add work note referencing InvoiceCalc
    ctxhub_store::notes::ingest_work_note(
        &hub.store,
        hub.data_dir(),
        &hub.dev,
        &json!({
            "project": "his", "repo": "go-billing", "branch": "main", "commit": "gb1", "session_id": "sess-1", "auto": false, "dirty": false,
            "refs": { "files": ["src/InvoiceCalc.go"], "symbols": ["InvoiceCalc"], "features": [], "tickets": [] },
            "sections": { "doing": "Refactoring TaxRule call", "done": "", "decisions": "Split VAT rate", "abandoned": "", "pointers": "", "next": "" },
        }),
    )
    .unwrap();

    // Test file demotion: production node OrderEntry outranks OrderEntryTest
    let d0 = hub.call(
        "fast_search",
        json!({ "repo": "go-billing", "query": "OrderEntry", "depth": 0 }),
    );
    assert_eq!(d0.data["seeds"][0]["id"], "n:entry");
    assert!(ids(&d0.data["seeds"]).contains(&"n:test".to_string()));
    assert_eq!(d0.data["neighbors"].as_array().unwrap().len(), 0);

    // Depth 1 reaches LoggerHub and InvoiceCalc, excludes ext:pkg by default
    let d1 = hub.call(
        "fast_search",
        json!({ "repo": "go-billing", "query": "OrderEntry", "depth": 1 }),
    );
    let n1 = ids(&d1.data["neighbors"]);
    assert!(n1.contains(&"n:god".to_string()));
    assert!(n1.contains(&"n:leaf".to_string()));
    assert!(!n1.contains(&"ext:pkg".to_string()));
    assert!(!n1.contains(&"n:leaf2".to_string()));
    assert!(d1.data["note_refs"]
        .as_array()
        .unwrap()
        .iter()
        .any(|nr| nr["session_id"] == "sess-1"));

    // include_external: true reveals ext:pkg
    let d1_ext = hub.call("fast_search", json!({ "repo": "go-billing", "query": "OrderEntry", "depth": 1, "include_external": true }));
    assert!(ids(&d1_ext.data["neighbors"]).contains(&"ext:pkg".to_string()));

    // Depth 2 reaches n:leaf2 through n:leaf, but does NOT traverse through n:god to n:secret_far!
    let d2 = hub.call(
        "fast_search",
        json!({ "repo": "go-billing", "query": "OrderEntry", "depth": 2 }),
    );
    let n2 = ids(&d2.data["neighbors"]);
    assert!(n2.contains(&"n:leaf2".to_string()));
    assert!(!n2.contains(&"n:secret_far".to_string()));
}

#[test]
fn falls_back_cleanly_when_repo_has_only_g_symbol_fts_no_discovery_graph() {
    let hub = create_fast_search_hub(true);
    let r = hub.call(
        "fast_search",
        json!({ "query": "CUPrescription", "depth": 1 }),
    );
    assert!(!r.is_error, "{}", r.text);
    assert!(r.data["seeds"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["label"].as_str().unwrap().contains("CUPrescription")));
    assert_eq!(r.data["communities"], json!([]));
}

#[test]
fn pages_oversized_responses_strictly_under_6144_bytes_without_duplicating_items() {
    let hub = create_fast_search_hub(false);
    let nodes: Vec<Value> = (0..40)
        .map(|i| {
            json!({
                "id": format!("py:mod{i}"), "label": format!("PipelineStage{i}LongIdentifierForPagination"),
                "file": format!("src/pipelines/stage_{i}_very_long_directory_name/processor.py"), "line": i + 1, "kind": "code", "community": i % 3, "degree": 3,
            })
        })
        .collect();
    let edges: Vec<Value> = (0..39).map(|i| json!({ "src": format!("py:mod{i}"), "dst": format!("py:mod{}", i + 1), "relation": "calls", "confidence": "EXTRACTED" })).collect();
    discovery(
        &hub,
        "py-big",
        "big1",
        json!({
            "version": 1, "producer": "graphify-v1", "hub_threshold": 50, "nodes": nodes, "edges": edges,
            "communities": [
                { "id": 0, "label": "Pipeline A", "cohesion": 0.5, "node_count": 14, "top_nodes": ["py:mod0"] },
                { "id": 1, "label": "Pipeline B", "cohesion": 0.5, "node_count": 13, "top_nodes": ["py:mod1"] },
                { "id": 2, "label": "Pipeline C", "cohesion": 0.5, "node_count": 13, "top_nodes": ["py:mod2"] },
            ],
        }),
    );

    let mut pages: Vec<Value> = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..15 {
        let mut args =
            json!({ "repo": "py-big", "query": "PipelineStage", "depth": 2, "limit": 30 });
        if let Some(c) = &cursor {
            args["cursor"] = json!(c);
        }
        let r = hub.call("fast_search", args);
        assert!(!r.is_error, "{}", r.text);
        assert!(r.text.len() <= FAST_SEARCH_BYTES, "{}", r.text.len());
        let more = r.data.get("more").cloned();
        pages.push(r.data);
        let Some(more) = more else { break };
        assert_eq!(more["tool"], "fast_search");
        cursor = Some(more["args"]["cursor"].as_str().unwrap().to_string());
    }

    assert!(pages.len() > 1);
    assert!(pages.last().unwrap().get("more").is_none());
    let seen: Vec<String> = pages.iter().flat_map(|p| ids(&p["seeds"])).collect();
    let mut unique = seen.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), seen.len());
}

#[test]
fn rejects_tampered_cursor_empty_query_multi_project_omission_and_answers_no_match_cleanly() {
    let hub = create_fast_search_hub(false);

    let empty_res = hub.call(
        "fast_search",
        json!({ "query": "totally_nonexistent_xyzzy_token" }),
    );
    assert!(!empty_res.is_error);
    assert_eq!(empty_res.data, json!({ "items": [], "reason": "no_match" }));

    let bad_cursor = hub.call(
        "fast_search",
        json!({ "query": "CUPrescription", "cursor": "not-a-valid-cursor" }),
    );
    assert!(bad_cursor.is_error);
    assert_eq!(bad_cursor.data["reason"], "invalid_field:cursor");

    let bad_query = hub.call("fast_search", json!({ "query": "   " }));
    assert!(bad_query.is_error);
    assert_eq!(bad_query.data["reason"], "missing_field:query");

    // Multi-project hub without explicit project refuses
    hub.exec("INSERT INTO projects(slug, name, default_branch) VALUES ('p2', 'P2', 'main')");
    let no_proj = hub.call("fast_search", json!({ "query": "CUPrescription" }));
    assert!(no_proj.is_error);
    assert_eq!(no_proj.data["reason"], "missing_field:project");
}
