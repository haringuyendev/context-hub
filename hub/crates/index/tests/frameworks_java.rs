//! Port of tests/frameworks_java.test.ts (Task 30): the Java framework layer. No TS counterpart exists; the cases come from the plan's brief.
mod common;

use common::{fixture, fixtures};
use ctxhub_core::format::{GEdge, GRoute, Graph};
use ctxhub_core::posix::dirname;
use ctxhub_index::entities::entity_graph;
use ctxhub_index::flows::flows;
use ctxhub_index::frameworks::spring::{injection_edges, Spring};
use ctxhub_index::frameworks::{every, route_edges, Framework};
use ctxhub_index::lang::for_path;
use ctxhub_index::resolve::{graph_symbols, gsymbol, resolve, ParsedFiles};
use ctxhub_index::tags::extract;

const CONTROLLER: &str = "src/main/java/shop/ItemController.java";

/// Java sources parsed as the indexer does: generic facts per .java file plus every text.
fn ctx_of(sources: Vec<(String, String)>) -> ParsedFiles {
    let mut files = ParsedFiles::default();
    for (path, text) in sources {
        if let Some(lang) = for_path(&path).filter(|_| path.ends_with(".java")) {
            files
                .generic
                .push((path.clone(), extract(lang, &path, text.as_bytes()).unwrap()));
        }
        files.sources.insert(path, text);
    }
    files
}

fn ctx(name: &str) -> ParsedFiles {
    ctx_of(fixture(&fixtures().join("langs").join(name)))
}

fn inline(files: &[(&str, &str)]) -> ParsedFiles {
    ctx_of(
        files
            .iter()
            .map(|(p, t)| (p.to_string(), t.to_string()))
            .collect(),
    )
}

fn tuples(routes: Vec<GRoute>) -> Vec<(String, String, String)> {
    let mut v: Vec<_> = routes
        .into_iter()
        .map(|r| (r.verb, r.path, r.handler))
        .collect();
    v.sort();
    v
}

fn routes_of(source: &str) -> Vec<(String, String, String)> {
    tuples(Spring.routes(&inline(&[("A.java", source)])))
}

fn t(verb: &str, path: &str, handler: &str) -> (String, String, String) {
    (verb.to_string(), path.to_string(), handler.to_string())
}

fn graph(ctx: &ParsedFiles) -> Graph {
    let routes = Spring.routes(ctx);
    let (entities, entity_edges) = entity_graph(ctx);
    let mut edges: Vec<GEdge> = resolve(ctx).0;
    edges.extend(route_edges(&routes));
    edges.extend(injection_edges(ctx));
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

#[test]
fn spring_routes() {
    let routes = Spring.routes(&ctx("java-spring"));
    assert!(routes.iter().all(|r| r.framework == "spring"));
    assert_eq!(
        tuples(routes),
        vec![
            t(
                "GET",
                "/api/items/{}",
                &format!("{CONTROLLER}#ItemController.read")
            ),
            t(
                "POST",
                "/api/items",
                &format!("{CONTROLLER}#ItemController.create")
            ),
        ]
    );
}

#[test]
fn spring_flow() {
    let ctx = ctx("java-spring");
    let g = graph(&ctx);
    let handler = format!("{CONTROLLER}#ItemController.read");
    let entity = "src/main/java/shop/Item.java#Item";
    let found = flows(&g);
    let flow = found
        .iter()
        .find(|f| f.entry == handler && f.kind == "data")
        .unwrap_or_else(|| panic!("no data flow from {handler}: {found:?}"));
    assert_eq!(flow.steps[0], handler);
    assert!(
        flow.steps
            .iter()
            .any(|s| s.ends_with("ItemService.java#ItemService.load")),
        "{:?}",
        flow.steps
    );
    let e = g
        .entities
        .iter()
        .find(|e| e.id == entity)
        .unwrap_or_else(|| panic!("entity missing: {:?}", g.entities));
    assert_eq!(e.table.as_deref(), Some("items"));
    assert!(g
        .edges
        .iter()
        .any(|e| e.src == flow.terminal && e.dst == entity && e.kind == "uses_entity"));
}

#[test]
fn spring_not_detected_elsewhere() {
    assert!(Spring.detect(&ctx("java-spring")));
    for other in [
        "python-fastapi",
        "python-flask",
        "python-django",
        "csharp",
        "java",
        "typescript",
        "mini-his",
        "mini-ts",
        "mini-web",
    ] {
        let dir = fixtures().join(if other.starts_with("mini") {
            other.to_string()
        } else {
            format!("langs/{other}")
        });
        assert!(
            !Spring.detect(&ctx_of(fixture(&dir))),
            "spring detected {other}"
        );
    }
}

#[test]
fn other_frameworks_ignore_the_java_fixture() {
    let files = ctx("java-spring");
    for fw in every().iter().filter(|f| f.id() != "spring") {
        assert!(!fw.detect(&files), "{} detected the java fixture", fw.id());
    }
}

#[test]
fn every_lists_spring_before_the_rust_frameworks() {
    let ids: Vec<&str> = every().iter().map(|f| f.id()).collect();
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

#[test]
fn class_prefix_joins_method_paths() {
    let src = r#"
import org.springframework.web.bind.annotation.*;
@RestController
@RequestMapping("/api/v1/")
class A {
    @GetMapping("/items/{id}") void one(@PathVariable long id) {}
    @PutMapping(path = "items/{id}") void put(long id) {}
    @DeleteMapping(value = "/items/{id}") void del(long id) {}
    @PatchMapping("/items") void patch() {}
    @PostMapping void root() {}
}"#;
    assert_eq!(
        routes_of(src),
        vec![
            t("DELETE", "/api/v1/items/{}", "A.java#A.del"),
            t("GET", "/api/v1/items/{}", "A.java#A.one"),
            t("PATCH", "/api/v1/items", "A.java#A.patch"),
            t("POST", "/api/v1", "A.java#A.root"),
            t("PUT", "/api/v1/items/{}", "A.java#A.put"),
        ]
    );
}

#[test]
fn typed_and_regex_path_params_become_placeholders() {
    let src = r#"
import org.springframework.stereotype.Controller;
@Controller
class A {
    @GetMapping("/users/{id:\\d+}/orders/{order:[0-9]{3}}") void a() {}
    @GetMapping("/files/{*rest}") void b() {}
}"#;
    assert_eq!(
        routes_of(src),
        vec![
            t("GET", "/files/{}", "A.java#A.b"),
            t("GET", "/users/{}/orders/{}", "A.java#A.a")
        ]
    );
}

#[test]
fn request_mapping_methods_paths_and_defaults() {
    let src = r#"
import org.springframework.web.bind.annotation.*;
@RestController
@RequestMapping(value = {"/a", "/b"})
class A {
    @RequestMapping(value = "/x", method = RequestMethod.GET) void one() {}
    @RequestMapping(path = "/y", method = {RequestMethod.POST, RequestMethod.PUT}) void two() {}
    @RequestMapping("/z") void any() {}
    @GetMapping({"/m", "/n"}) void many() {}
    void notMapped() {}
}"#;
    let got = routes_of(src);
    let want: Vec<_> = [
        ("GET", "/a/x", "one"),
        ("GET", "/b/x", "one"),
        ("POST", "/a/y", "two"),
        ("POST", "/b/y", "two"),
        ("PUT", "/a/y", "two"),
        ("PUT", "/b/y", "two"),
        ("ANY", "/a/z", "any"),
        ("ANY", "/b/z", "any"),
        ("GET", "/a/m", "many"),
        ("GET", "/a/n", "many"),
        ("GET", "/b/m", "many"),
        ("GET", "/b/n", "many"),
    ]
    .iter()
    .map(|(v, p, h)| t(v, p, &format!("A.java#A.{h}")))
    .collect();
    let mut want = want;
    want.sort();
    assert_eq!(got, want);
}

#[test]
fn only_controllers_serve_routes() {
    let src = r#"
import org.springframework.web.bind.annotation.*;
@Service
class NotAController {
    @GetMapping("/x") void a() {}
}
@RestController
class Yes {
    @GetMapping("/y") void b() {}
    // @GetMapping("/commented") void c() {}
}"#;
    assert_eq!(routes_of(src), vec![t("GET", "/y", "A.java#Yes.b")]);
}

#[test]
fn comments_and_modifiers_between_annotations_are_skipped() {
    let src = r#"
@RestController
// the root
@RequestMapping("/p")
public class A {
    /** reads */
    @GetMapping("/q")
    // one more
    @ResponseBody public String one() { return ""; }
}"#;
    assert_eq!(routes_of(src), vec![t("GET", "/p/q", "A.java#A.one")]);
}

#[test]
fn entities_come_from_entity_annotations() {
    let ctx = inline(&[
        ("a/Plain.java", "import jakarta.persistence.Entity;\n@Entity\npublic class Plain { }\n"),
        ("a/Named.java", "@javax.persistence.Entity\n@Table(name = \"named_rows\", schema = \"s\")\nclass Named { }\n"),
        ("a/Other.java", "@Service\nclass Other { }\n"),
    ]);
    let (entities, _) = entity_graph(&ctx);
    let mut got: Vec<_> = entities
        .iter()
        .map(|e| (e.id.clone(), e.table.clone().unwrap()))
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            ("a/Named.java#Named".to_string(), "named_rows".to_string()),
            ("a/Plain.java#Plain".to_string(), "Plain".to_string())
        ]
    );
}

const SERVICES: [(&str, &str); 5] = [
    ("Entity.java", "@Entity\nclass Thing { }\n"),
    (
        "Repo.java",
        "interface ThingRepository extends CrudRepository<Thing, Long> { }\n",
    ),
    ("Port.java", "interface Port { void run(); }\n"),
    (
        "Adapter.java",
        "@Service\nclass Adapter implements Port { public void run() { } }\n",
    ),
    ("Plain.java", "class Plain { void go() { } }\n"),
];

fn calls_of(user: &str) -> Vec<(String, String, String, String)> {
    let mut files: Vec<(&str, &str)> = SERVICES.to_vec();
    files.push(("User.java", user));
    let ctx = inline(&files);
    let mut v: Vec<_> = injection_edges(&ctx)
        .into_iter()
        .map(|e| (e.src, e.dst, e.kind, e.reason))
        .collect();
    v.sort();
    v
}

#[test]
fn constructor_injection_links_calls_and_the_injected_class() {
    let got = calls_of("@Service\nclass User {\n  private final Port port;\n  User(Port port) { this.port = port; }\n  void a() { port.run(); }\n}\n");
    assert!(
        got.contains(&(
            "User.java#User.a".into(),
            "Adapter.java#Adapter.run".into(),
            "calls".into(),
            "spring-injection".into()
        )),
        "{got:?}"
    );
    assert!(
        got.contains(&(
            "User.java#User".into(),
            "Port.java#Port".into(),
            "injects".into(),
            "ctor-param".into()
        )),
        "{got:?}"
    );
}

#[test]
fn autowired_field_and_this_receiver() {
    let got = calls_of("@Service\nclass User {\n  @Autowired private Plain plain;\n  void a() { this.plain.go(); plain.go(); }\n}\n");
    assert!(
        got.contains(&(
            "User.java#User.a".into(),
            "Plain.java#Plain.go".into(),
            "calls".into(),
            "spring-injection".into()
        )),
        "{got:?}"
    );
    assert!(
        got.contains(&(
            "User.java#User".into(),
            "Plain.java#Plain".into(),
            "injects".into(),
            "autowired".into()
        )),
        "{got:?}"
    );
}

#[test]
fn locals_are_not_injected_fields() {
    let got = calls_of("class User {\n  void a() { Plain plain = new Plain(); plain.go(); }\n}\n");
    assert!(got.iter().all(|e| e.2 == "uses_entity"), "{got:?}");
}

#[test]
fn lombok_final_fields_count_as_constructor_injection() {
    let got = calls_of("@Service\n@RequiredArgsConstructor\nclass User {\n  private final Plain plain;\n  void a() { plain.go(); }\n}\n");
    assert!(
        got.contains(&(
            "User.java#User".into(),
            "Plain.java#Plain".into(),
            "injects".into(),
            "ctor-param".into()
        )),
        "{got:?}"
    );
    assert!(
        got.contains(&(
            "User.java#User.a".into(),
            "Plain.java#Plain.go".into(),
            "calls".into(),
            "spring-injection".into()
        )),
        "{got:?}"
    );
}

#[test]
fn spring_data_repository_gets_the_call_and_the_entity() {
    let got = calls_of("@Service\nclass User {\n  private final ThingRepository things;\n  User(ThingRepository things) { this.things = things; }\n  void a() { things.findAll(); }\n}\n");
    assert!(
        got.contains(&(
            "User.java#User.a".into(),
            "Repo.java#ThingRepository".into(),
            "calls".into(),
            "spring-data".into()
        )),
        "{got:?}"
    );
    assert!(
        got.contains(&(
            "Repo.java#ThingRepository".into(),
            "Entity.java#Thing".into(),
            "uses_entity".into(),
            "spring-data-repository".into()
        )),
        "{got:?}"
    );
}
