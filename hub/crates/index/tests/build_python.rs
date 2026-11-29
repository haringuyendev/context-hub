//! Python framework layer through the real indexer entry point (Task 29 fix round 1): no TS counterpart.
mod common;

use common::{clear_workdir, fixture_repo};
use ctxhub_core::config::workdir_of;
use ctxhub_core::format::Graph;
use ctxhub_index::build::{build_with_cache, BuildOptions, ENGINE_VERSION};
use ctxhub_index::cache::ParseCache;
use std::path::Path;

fn build(dir: &Path) -> Graph {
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
    index.graph.expect("a graph")
}

fn check(fixture: &str, framework: &str, handler: &str, entity: &str, path: &str) {
    let repo = fixture_repo(&format!("langs/{fixture}"));
    let first = build(repo.path());
    let mut routes: Vec<(String, String, String)> = first
        .routes
        .iter()
        .map(|r| (r.verb.clone(), r.path.clone(), r.framework.clone()))
        .collect();
    routes.sort();
    let want = vec![
        (
            "GET".to_string(),
            format!("{path}/{{}}"),
            framework.to_string(),
        ),
        ("POST".to_string(), path.to_string(), framework.to_string()),
    ];
    assert_eq!(routes, want, "routes of {fixture}");
    assert!(
        first.entities.iter().any(|e| e.id == entity),
        "entity {entity}: {:?}",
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
    // the second run reads every file from the parse cache and must give the same graph
    let second = build(repo.path());
    assert_eq!(
        serde_json::to_value(&first).unwrap(),
        serde_json::to_value(&second).unwrap()
    );
}

#[test]
fn fastapi_fixture_builds_routes_entity_and_flow() {
    check(
        "python-fastapi",
        "fastapi",
        "app/items.py#read_item",
        "app/models.py#Item",
        "/api/items",
    );
}

#[test]
fn flask_fixture_builds_routes_entity_and_flow() {
    check(
        "python-flask",
        "flask",
        "shop/items.py#read_item",
        "shop/models.py#Item",
        "/api/items",
    );
}

#[test]
fn django_fixture_builds_routes_entity_and_flow() {
    check(
        "python-django",
        "django",
        "items/views.py#read_item",
        "items/models.py#Item",
        "/api/items",
    );
}
