//! Rust framework layer (Task 31): axum and actix-web. No TS counterpart exists; the cases come from the plan's brief.
mod common;

use common::{fixture, fixtures};
use ctxhub_core::format::{GEdge, GRoute, Graph};
use ctxhub_core::posix::dirname;
use ctxhub_index::entities::entity_graph;
use ctxhub_index::flows::flows;
use ctxhub_index::frameworks::actix::Actix;
use ctxhub_index::frameworks::axum::Axum;
use ctxhub_index::frameworks::rust_services::call_edges;
use ctxhub_index::frameworks::{every, route_edges, Framework};
use ctxhub_index::lang::for_path;
use ctxhub_index::resolve::{graph_symbols, gsymbol, resolve, ParsedFiles};
use ctxhub_index::tags::extract;

const FIXTURES: [&str; 2] = ["rust-axum", "rust-actix"];

/// Rust sources parsed as the indexer does: generic facts per .rs file plus every text.
fn ctx_of(sources: &[(String, String)]) -> ParsedFiles {
    let mut files = ParsedFiles::default();
    for (path, text) in sources {
        if path.ends_with(".rs") {
            files.generic.push((
                path.clone(),
                extract(for_path(path).unwrap(), path, text.as_bytes()).unwrap(),
            ));
        }
        files.sources.insert(path.clone(), text.clone());
    }
    files
}

fn ctx(name: &str) -> ParsedFiles {
    ctx_of(&fixture(&fixtures().join("langs").join(name)))
}

fn inline(sources: &[(&str, &str)]) -> ParsedFiles {
    ctx_of(
        &sources
            .iter()
            .map(|(p, t)| (p.to_string(), t.to_string()))
            .collect::<Vec<_>>(),
    )
}

fn tuples(routes: Vec<GRoute>) -> Vec<(String, String, String, String)> {
    let mut v: Vec<_> = routes
        .into_iter()
        .map(|r| (r.verb, r.path, r.handler, r.framework))
        .collect();
    v.sort();
    v
}

/// (verb, path, handler) of every route, sorted.
fn found(fw: &dyn Framework, files: &ParsedFiles) -> Vec<(String, String, String)> {
    let mut v: Vec<_> = fw
        .routes(files)
        .into_iter()
        .map(|r| (r.verb, r.path, r.handler))
        .collect();
    v.sort();
    v
}

fn want(rows: &[(&str, &str, &str)]) -> Vec<(String, String, String)> {
    let mut v: Vec<_> = rows
        .iter()
        .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
        .collect();
    v.sort();
    v
}

fn want_fixture(framework: &str, get: &str, post: &str) -> Vec<(String, String, String, String)> {
    let mut v = vec![
        (
            "GET".to_string(),
            "/api/items/{}".to_string(),
            format!("src/handlers.rs#{get}"),
            framework.to_string(),
        ),
        (
            "POST".to_string(),
            "/api/items".to_string(),
            format!("src/handlers.rs#{post}"),
            framework.to_string(),
        ),
    ];
    v.sort();
    v
}

/// The chain the indexer builds for generic files: call edges, Rust service edges, route edges, entities and their edges.
fn graph(ctx: &ParsedFiles, fw: &dyn Framework) -> Graph {
    let routes = fw.routes(ctx);
    let (entities, entity_edges) = entity_graph(ctx);
    let mut edges: Vec<GEdge> = resolve(ctx).0;
    edges.extend(call_edges(ctx));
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
    assert!(flow.steps.len() >= 3, "{:?}", flow.steps);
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
    // the other languages' fixtures, which the other frameworks own
    for other in [
        "python-fastapi",
        "python-flask",
        "python-django",
        "java-spring",
        "rust",
        "go",
        "typescript",
    ] {
        assert!(!fw.detect(&ctx(other)), "{} detected {other}", fw.id());
    }
    let mut files = ParsedFiles::default();
    for (path, text) in fixture(&fixtures().join("mini-his")) {
        files.sources.insert(path, text);
    }
    assert!(!fw.detect(&files));
}

#[test]
fn axum_routes() {
    assert_eq!(
        tuples(Axum.routes(&ctx("rust-axum"))),
        want_fixture("axum", "read_item", "create_item")
    );
}

#[test]
fn axum_flow() {
    assert_flow(
        &ctx("rust-axum"),
        &Axum,
        "src/handlers.rs#read_item",
        "src/models.rs#Item",
    );
}

#[test]
fn axum_not_detected_elsewhere() {
    not_elsewhere(&Axum, "rust-axum");
}

#[test]
fn actix_routes() {
    assert_eq!(
        tuples(Actix.routes(&ctx("rust-actix"))),
        want_fixture("actix", "read_item", "create_item")
    );
}

#[test]
fn actix_flow() {
    assert_flow(
        &ctx("rust-actix"),
        &Actix,
        "src/handlers.rs#read_item",
        "src/models.rs#Item",
    );
}

#[test]
fn actix_not_detected_elsewhere() {
    not_elsewhere(&Actix, "rust-actix");
}

#[test]
fn axum_params_and_chained_verbs() {
    let files = inline(&[(
        "src/a.rs",
        r#"use axum::{routing::{get, post, delete}, Router};
async fn list() {}
async fn show() {}
async fn make() {}
async fn drop_it() {}

pub fn router() -> Router {
    Router::new()
        .route("/p/:id", get(show).post(make))
        .route("/q/{id}/{*rest}", delete(drop_it))
        .route("/files/*path", get(list))
}
"#,
    )]);
    assert_eq!(
        found(&Axum, &files),
        want(&[
            ("DELETE", "/q/{}/{}", "src/a.rs#drop_it"),
            ("GET", "/files/{}", "src/a.rs#list"),
            ("GET", "/p/{}", "src/a.rs#show"),
            ("POST", "/p/{}", "src/a.rs#make"),
        ])
    );
}

#[test]
fn axum_nest_and_merge_prefixes() {
    let files = inline(&[
        (
            "src/main.rs",
            r#"use axum::Router;
mod admin;
mod users;

fn app() -> Router {
    let api = Router::new().nest("/users", users::routes()).merge(admin::routes());
    Router::new().nest("/v1", api).route("/health", axum::routing::get(health))
}

async fn health() {}
"#,
        ),
        (
            "src/users.rs",
            r#"use axum::{routing::get, Router};
pub fn routes() -> Router { Router::new().route("/:id", get(show)) }
async fn show() {}
"#,
        ),
        (
            "src/admin.rs",
            r#"use axum::{routing::get, Router};
pub fn routes() -> Router { Router::new().nest("/admin", Router::new().route("/stats", get(stats))) }
async fn stats() {}
"#,
        ),
    ]);
    assert_eq!(
        found(&Axum, &files),
        want(&[
            ("GET", "/health", "src/main.rs#health"),
            ("GET", "/v1/admin/stats", "src/admin.rs#stats"),
            ("GET", "/v1/users/{}", "src/users.rs#show"),
        ])
    );
}

#[test]
fn axum_handler_name_two_files_share_gives_no_route_unless_same_file() {
    let files = inline(&[
        (
            "src/a.rs",
            r#"use axum::{routing::get, Router};
async fn h() {}
fn r() -> Router { Router::new().route("/y", get(h)) }
"#,
        ),
        ("src/b.rs", "async fn h() {}\n"),
        (
            "src/main.rs",
            r#"use axum::{routing::get, Router};
fn r() -> Router { Router::new().route("/x", get(h)) }
"#,
        ),
    ]);
    assert_eq!(found(&Axum, &files), want(&[("GET", "/y", "src/a.rs#h")]));
}

#[test]
fn axum_comments_strings_and_other_receivers_are_not_routes() {
    let files = inline(&[(
        "src/a.rs",
        r#"use axum::{routing::get, Router};
// Router::new().route("/ghost", get(h))
/* Router::new().route("/block", get(h)) */
async fn h() {}

fn r(client: Client) -> Router {
    let _doc = "Router::new().route("/str", get(h))";
    client.route("/other", get(h));
    Router::new().route("/real", get(h))
}
"#,
    )]);
    assert_eq!(
        found(&Axum, &files),
        want(&[("GET", "/real", "src/a.rs#h")])
    );
}

#[test]
fn axum_handlers_that_are_methods_and_rebound_routers() {
    let files = inline(&[(
        "src/a.rs",
        r#"use axum::{routing::{get, post}, Router};
struct H;
impl H {
    async fn show() {}
    async fn make() {}
    pub fn router() -> Router {
        Router::new().route("/m", get(Self::show).post(H::make))
    }
}

async fn a() {}
async fn b() {}
fn rebound() -> Router {
    let mut app = Router::new();
    app = app.route("/a", get(a));
    app.route("/b", post(b))
}
"#,
    )]);
    assert_eq!(
        found(&Axum, &files),
        want(&[
            ("GET", "/a", "src/a.rs#a"),
            ("GET", "/m", "src/a.rs#H.show"),
            ("POST", "/b", "src/a.rs#b"),
            ("POST", "/m", "src/a.rs#H.make"),
        ])
    );
}

#[test]
fn actix_attribute_macros_and_route_macro() {
    let files = inline(&[(
        "src/a.rs",
        r#"use actix_web::{get, route, web, HttpResponse};
#[get("/a/{id}")]
async fn a() {}

#[actix_web::put("/b")]
async fn b() {}

#[route("/c", method = "GET", method = "POST")]
async fn c() {}

#[tracing::instrument]
#[delete("/d/{id:\d{3}}")]
async fn d() {}
"#,
    )]);
    assert_eq!(
        found(&Actix, &files),
        want(&[
            ("DELETE", "/d/{}", "src/a.rs#d"),
            ("GET", "/a/{}", "src/a.rs#a"),
            ("GET", "/c", "src/a.rs#c"),
            ("POST", "/c", "src/a.rs#c"),
            ("PUT", "/b", "src/a.rs#b"),
        ])
    );
}

#[test]
fn actix_scope_nesting_and_handler_registered_twice() {
    let files = inline(&[(
        "src/a.rs",
        r#"use actix_web::{get, web, App};
#[get("/ping")]
async fn ping() {}

fn app() {
    App::new()
        .service(web::scope("/v1").service(web::scope("/api").service(ping)))
        .service(web::scope("/v2").service(ping));
}
"#,
    )]);
    assert_eq!(
        found(&Actix, &files),
        want(&[
            ("GET", "/v1/api/ping", "src/a.rs#ping"),
            ("GET", "/v2/ping", "src/a.rs#ping")
        ])
    );
}

#[test]
fn actix_resource_and_route_builders() {
    let files = inline(&[(
        "src/a.rs",
        r#"use actix_web::{web, App};
async fn a() {}
async fn b() {}
async fn c() {}
async fn d() {}

fn build() {
    App::new()
        .service(web::resource("/p/{id}").route(web::get().to(a)).route(web::post().to(b)))
        .service(web::resource("/any").to(d))
        .route("/h", web::get().to(c));
}
"#,
    )]);
    assert_eq!(
        found(&Actix, &files),
        want(&[
            ("ANY", "/any", "src/a.rs#d"),
            ("GET", "/h", "src/a.rs#c"),
            ("GET", "/p/{}", "src/a.rs#a"),
            ("POST", "/p/{}", "src/a.rs#b")
        ])
    );
}

#[test]
fn actix_configure_functions_take_the_scope_prefix() {
    let files = inline(&[(
        "src/a.rs",
        r#"use actix_web::{web, App};
async fn list() {}

fn users(cfg: &mut web::ServiceConfig) {
    cfg.service(web::resource("/users").route(web::get().to(list)));
    cfg.route("/direct", web::post().to(list));
}

fn app() {
    App::new().service(web::scope("/api").configure(users));
}
"#,
    )]);
    assert_eq!(
        found(&Actix, &files),
        want(&[
            ("GET", "/api/users", "src/a.rs#list"),
            ("POST", "/api/direct", "src/a.rs#list")
        ])
    );
}

fn edges_from(files: &ParsedFiles, src: &str) -> Vec<String> {
    let mut v: Vec<String> = call_edges(files)
        .into_iter()
        .filter(|e| e.src == src && e.kind == "calls")
        .map(|e| e.dst)
        .collect();
    v.sort();
    v
}

#[test]
fn rust_service_call_edges_follow_extractor_and_field_types() {
    let files = inline(&[(
        "src/a.rs",
        r#"use actix_web::web;
pub struct Svc { repo: Repo }
pub struct Repo;
impl Svc {
    pub fn run(&self) { self.repo.find(); Self::local(); Repo::make(); }
    fn local() {}
}
impl Repo {
    pub fn find(&self) {}
    pub fn make() {}
}
async fn h(svc: web::Data<Svc>) { svc.run(); }
"#,
    )]);
    assert_eq!(edges_from(&files, "src/a.rs#h"), vec!["src/a.rs#Svc.run"]);
    assert_eq!(
        edges_from(&files, "src/a.rs#Svc.run"),
        vec![
            "src/a.rs#Repo.find",
            "src/a.rs#Repo.make",
            "src/a.rs#Svc.local"
        ]
    );
}

#[test]
fn rust_service_call_with_a_type_name_two_files_share_gives_no_edge() {
    let files = inline(&[
        ("src/a.rs", "pub struct ItemService;\nimpl ItemService { pub fn get(&self) {} }\n"),
        ("src/b.rs", "pub struct ItemService;\nimpl ItemService { pub fn get(&self) {} }\n"),
        ("src/c.rs", "pub struct Other;\nimpl Other { pub fn get(&self) {} }\n"),
        (
            "src/h.rs",
            "async fn h(svc: web::Data<ItemService>, o: web::Data<Other>) { svc.get(); o.get(); ItemService::get(); }\n",
        ),
    ]);
    assert_eq!(edges_from(&files, "src/h.rs#h"), vec!["src/c.rs#Other.get"]);
}

#[test]
fn rust_trait_object_fans_out_to_implementations() {
    let files = inline(&[(
        "src/a.rs",
        r#"pub trait Store { fn load(&self); }
pub struct Mem;
impl Store for Mem { fn load(&self) {} }
pub struct Svc { store: Box<dyn Store> }
impl Svc { pub fn run(&self) { self.store.load() } }
"#,
    )]);
    assert_eq!(
        edges_from(&files, "src/a.rs#Svc.run"),
        vec!["src/a.rs#Mem.load"]
    );
}

#[test]
fn rust_entities_come_from_derives_and_table_attributes() {
    let files = inline(&[(
        "src/m.rs",
        r#"#[derive(Debug, sqlx::FromRow)]
pub struct Plain { id: u32 }

#[derive(Queryable)]
#[diesel(table_name = orders)]
pub struct Order { id: u32 }

#[derive(Debug, Clone)]
pub struct NotAnEntity { id: u32 }

#[derive(DeriveEntityModel)]
#[sea_orm(table_name = "cakes")]
pub struct Cake { id: u32 }
"#,
    )]);
    let (entities, _) = entity_graph(&files);
    let mut got: Vec<(String, Option<String>)> =
        entities.into_iter().map(|e| (e.id, e.table)).collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            ("src/m.rs#Cake".to_string(), Some("cakes".to_string())),
            ("src/m.rs#Order".to_string(), Some("orders".to_string())),
            ("src/m.rs#Plain".to_string(), Some("Plain".to_string())),
        ]
    );
}

#[test]
fn every_lists_the_rust_frameworks_after_spring() {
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
