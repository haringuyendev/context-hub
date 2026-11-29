//! Python framework layer (Task 29): FastAPI, Flask and Django. No TS counterpart exists; the cases come from the plan's brief.
mod common;

use common::{fixture, fixtures};
use ctxhub_core::format::{GEdge, GRoute, Graph};
use ctxhub_core::posix::dirname;
use ctxhub_index::entities::entity_graph;
use ctxhub_index::flows::flows;
use ctxhub_index::frameworks::django::Django;
use ctxhub_index::frameworks::fastapi::FastApi;
use ctxhub_index::frameworks::flask::Flask;
use ctxhub_index::frameworks::{every, route_edges, Framework};
use ctxhub_index::lang::for_path;
use ctxhub_index::resolve::{graph_symbols, gsymbol, resolve, ParsedFiles};
use ctxhub_index::tags::extract;

const FIXTURES: [&str; 3] = ["python-fastapi", "python-flask", "python-django"];

/// Python sources parsed as the indexer does: generic facts per .py file plus every text.
fn ctx(name: &str) -> ParsedFiles {
    let mut files = ParsedFiles::default();
    for (path, text) in fixture(&fixtures().join("langs").join(name)) {
        if path.ends_with(".py") {
            files.generic.push((
                path.clone(),
                extract(for_path(&path).unwrap(), &path, text.as_bytes()).unwrap(),
            ));
        }
        files.sources.insert(path, text);
    }
    files
}

fn tuples(routes: Vec<GRoute>) -> Vec<(String, String, String, String)> {
    let mut v: Vec<_> = routes
        .into_iter()
        .map(|r| (r.verb, r.path, r.handler, r.framework))
        .collect();
    v.sort();
    v
}

fn want(
    framework: &str,
    base: &str,
    get: &str,
    post: &str,
    path: &str,
) -> Vec<(String, String, String, String)> {
    let mut v = vec![
        (
            "GET".to_string(),
            format!("{path}/{{}}"),
            format!("{base}#{get}"),
            framework.to_string(),
        ),
        (
            "POST".to_string(),
            path.to_string(),
            format!("{base}#{post}"),
            framework.to_string(),
        ),
    ];
    v.sort();
    v
}

/// The chain the indexer builds for generic files: call edges, route edges, entities and their edges.
fn graph(ctx: &ParsedFiles, fw: &dyn Framework) -> Graph {
    let routes = fw.routes(ctx);
    let (entities, entity_edges) = entity_graph(ctx);
    let mut edges: Vec<GEdge> = resolve(ctx).0;
    edges.extend(route_edges(&routes));
    edges.extend(entity_edges);
    let mut symbols = graph_symbols(ctx);
    symbols.extend(
        ctx.generic
            .iter()
            .flat_map(|(p, f)| f.symbols.iter().map(|s| gsymbol(s, dirname(p).to_string()))),
    );
    Graph {
        files: vec![],
        symbols,
        edges,
        routes,
        entities,
        flows: vec![],
        unresolved: vec![],
        contracts: vec![],
    }
}

fn assert_flow(ctx: &ParsedFiles, fw: &dyn Framework, handler: &str, entity: &str) {
    let g = graph(ctx, fw);
    let found = flows(&g);
    let flow = found
        .iter()
        .find(|f| f.entry == handler && f.kind == "data")
        .unwrap_or_else(|| panic!("no data flow from {handler}: {found:?}"));
    assert_eq!(flow.steps[0], handler);
    assert!(
        g.entities.iter().any(|e| e.id == entity),
        "entity {entity} missing: {:?}",
        g.entities
    );
    assert!(g
        .edges
        .iter()
        .any(|e| e.src == flow.terminal && e.dst == entity && e.kind == "uses_entity"));
}

fn not_elsewhere(fw: &dyn Framework, own: &str) {
    assert!(
        fw.detect(&ctx(own)),
        "{} must detect its own fixture",
        fw.id()
    );
    for other in FIXTURES.iter().filter(|f| **f != own) {
        assert!(!fw.detect(&ctx(other)), "{} detected {other}", fw.id());
    }
    let his = fixture(&fixtures().join("mini-his"));
    let mut files = ParsedFiles::default();
    for (path, text) in his {
        files.sources.insert(path, text);
    }
    assert!(!fw.detect(&files));
}

#[test]
fn fastapi_routes() {
    let routes = FastApi.routes(&ctx("python-fastapi"));
    assert_eq!(
        tuples(routes),
        want(
            "fastapi",
            "app/items.py",
            "read_item",
            "create_item",
            "/api/items"
        )
    );
}

#[test]
fn fastapi_flow() {
    assert_flow(
        &ctx("python-fastapi"),
        &FastApi,
        "app/items.py#read_item",
        "app/models.py#Item",
    );
}

#[test]
fn fastapi_not_detected_elsewhere() {
    not_elsewhere(&FastApi, "python-fastapi");
}

#[test]
fn flask_routes() {
    let routes = Flask.routes(&ctx("python-flask"));
    assert_eq!(
        tuples(routes),
        want(
            "flask",
            "shop/items.py",
            "read_item",
            "create_item",
            "/api/items"
        )
    );
}

#[test]
fn flask_flow() {
    assert_flow(
        &ctx("python-flask"),
        &Flask,
        "shop/items.py#read_item",
        "shop/models.py#Item",
    );
}

#[test]
fn flask_not_detected_elsewhere() {
    not_elsewhere(&Flask, "python-flask");
}

#[test]
fn django_routes() {
    let routes = Django.routes(&ctx("python-django"));
    assert_eq!(
        tuples(routes),
        want(
            "django",
            "items/views.py",
            "read_item",
            "create_item",
            "/api/items"
        )
    );
}

#[test]
fn django_flow() {
    assert_flow(
        &ctx("python-django"),
        &Django,
        "items/views.py#read_item",
        "items/models.py#Item",
    );
}

#[test]
fn django_not_detected_elsewhere() {
    not_elsewhere(&Django, "python-django");
}

#[test]
fn every_lists_the_python_frameworks_after_the_five_route_frameworks() {
    let all = every();
    let ids: Vec<&str> = all.iter().map(|f| f.id()).collect();
    assert_eq!(
        ids,
        [
            "hisserver",
            "aspnet",
            "nest",
            "express",
            "next",
            "fastapi",
            "flask",
            "django",
            "spring",
            "axum",
            "actix"
        ]
    );
}
