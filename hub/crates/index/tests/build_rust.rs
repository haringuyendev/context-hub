//! Rust framework layer through the real indexer entry point (Task 31): no TS counterpart.
mod common;

use common::{clear_workdir, fixture_repo};
use ctxhub_core::config::workdir_of;
use ctxhub_core::format::Graph;
use ctxhub_index::build::{build_with_cache, BuildOptions, ENGINE_VERSION};
use ctxhub_index::cache::ParseCache;
use std::path::Path;

fn build(dir: &Path) -> (Graph, usize) {
    clear_workdir();
    let cache = ParseCache::open(&workdir_of(dir), ENGINE_VERSION, false).unwrap();
    let (index, _) = build_with_cache(
        &BuildOptions {
            repo: dir.to_path_buf(),
            full: false,
            graph_json: None,
        },
        &cache,
    )
    .unwrap();
    (index.graph.expect("a graph"), cache.hits())
}

fn check(fixture: &str, framework: &str) {
    let repo = fixture_repo(&format!("langs/{fixture}"));
    let (first, cold_hits) = build(repo.path());
    assert_eq!(cold_hits, 0);
    let mut routes: Vec<(String, String, String)> = first
        .routes
        .iter()
        .map(|r| (r.verb.clone(), r.path.clone(), r.framework.clone()))
        .collect();
    routes.sort();
    let want = vec![
        (
            "GET".to_string(),
            "/api/items/{}".to_string(),
            framework.to_string(),
        ),
        (
            "POST".to_string(),
            "/api/items".to_string(),
            framework.to_string(),
        ),
    ];
    assert_eq!(routes, want, "routes of {fixture}");
    let entity = "src/models.rs#Item";
    assert!(
        first.entities.iter().any(|e| e.id == entity),
        "entity {entity}: {:?}",
        first.entities
    );
    let handler = "src/handlers.rs#read_item";
    let flow = first
        .flows
        .iter()
        .find(|f| f.entry == handler && f.kind == "data")
        .unwrap_or_else(|| panic!("no data flow from {handler}: {:?}", first.flows));
    assert!(first
        .edges
        .iter()
        .any(|e| e.src == flow.terminal && e.dst == entity && e.kind == "uses_entity"));
    assert!(
        first.edges.iter().any(|e| e.src == handler
            && e.dst == "src/service.rs#ItemService.get"
            && e.kind == "calls"),
        "handler reaches the service"
    );
    // the second run reads every file from the parse cache and must give the same graph
    let (second, warm_hits) = build(repo.path());
    assert!(warm_hits > 0, "the second run must hit the parse cache");
    assert_eq!(
        serde_json::to_value(&first).unwrap(),
        serde_json::to_value(&second).unwrap()
    );
}

#[test]
fn axum_fixture_builds_routes_entity_and_flow() {
    check("rust-axum", "axum");
}

#[test]
fn actix_fixture_builds_routes_entity_and_flow() {
    check("rust-actix", "actix");
}
