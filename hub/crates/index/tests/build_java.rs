//! Java framework layer through the real indexer entry point (Task 30): no TS counterpart.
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

#[test]
fn spring_fixture_builds_routes_entity_and_flow() {
    let repo = fixture_repo("langs/java-spring");
    let (first, cold_hits) = build(repo.path());
    assert_eq!(cold_hits, 0);
    let mut routes: Vec<(String, String, String)> = first
        .routes
        .iter()
        .map(|r| (r.verb.clone(), r.path.clone(), r.framework.clone()))
        .collect();
    routes.sort();
    assert_eq!(
        routes,
        vec![
            (
                "GET".to_string(),
                "/api/items/{}".to_string(),
                "spring".to_string()
            ),
            (
                "POST".to_string(),
                "/api/items".to_string(),
                "spring".to_string()
            )
        ]
    );
    let handler = "src/main/java/shop/ItemController.java#ItemController.read";
    let entity = "src/main/java/shop/Item.java#Item";
    assert!(
        first
            .entities
            .iter()
            .any(|e| e.id == entity && e.table.as_deref() == Some("items")),
        "entity: {:?}",
        first.entities
    );
    let flow = first
        .flows
        .iter()
        .find(|f| f.entry == handler && f.kind == "data")
        .unwrap_or_else(|| panic!("no data flow from {handler}: {:?}", first.flows));
    assert!(first
        .edges
        .iter()
        .any(|e| e.src == flow.terminal && e.dst == entity && e.kind == "uses_entity"));
    assert!(first
        .edges
        .iter()
        .any(|e| e.src == handler && e.dst == "GET /api/items/{}" && e.kind == "handles_route"));
    // the second run reads every file from the parse cache and must give the same graph
    let (second, hits) = build(repo.path());
    assert!(hits > 0, "second run read nothing from the cache");
    assert_eq!(
        serde_json::to_value(&first).unwrap(),
        serde_json::to_value(&second).unwrap()
    );
}
