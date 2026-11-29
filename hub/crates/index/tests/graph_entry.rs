//! Port of tests/engine-graph-entry.test.ts
mod common;

use common::{context_of, fixture, fixtures};
use ctxhub_core::format::{GEdge, GEntity, GRoute};
use ctxhub_index::conventions::extract_endpoints;
use ctxhub_index::entities::entity_graph;
use ctxhub_index::frameworks::di::Di;
use ctxhub_index::frameworks::hisserver::default_config;
use ctxhub_index::frameworks::{all, route_edges, Framework};
use ctxhub_index::resolve::ParsedFiles;
use ctxhub_index::route_path::normalize;

fn his() -> Vec<(String, String)> {
    fixture(&fixtures().join("mini-his"))
}

fn ts() -> Vec<(String, String)> {
    fixture(&fixtures().join("mini-ts"))
}

fn extractor(id: &str) -> Box<dyn Framework> {
    all().into_iter().find(|f| f.id() == id).unwrap()
}

fn keys(routes: &[GRoute]) -> Vec<String> {
    let mut out: Vec<String> = routes
        .iter()
        .map(|r| format!("{} {}", r.verb, r.path))
        .collect();
    out.sort();
    out
}

fn route(verb: &str, path: &str, handler: &str, framework: &str) -> GRoute {
    GRoute {
        verb: verb.into(),
        path: path.into(),
        handler: handler.into(),
        framework: framework.into(),
    }
}

fn inject(src: &str, dst: &str, reason: &str) -> GEdge {
    GEdge {
        src: src.into(),
        dst: dst.into(),
        kind: "injects".into(),
        confidence: "high".into(),
        reason: reason.into(),
    }
}

fn uses(src: &str, dst: &str) -> GEdge {
    GEdge {
        src: src.into(),
        dst: dst.into(),
        kind: "uses_entity".into(),
        confidence: "low".into(),
        reason: "name-unique-guess".into(),
    }
}

fn entity(id: &str, name: &str, table: &str, file: &str, line: u32) -> GEntity {
    GEntity {
        id: id.into(),
        name: name.into(),
        table: Some(table.into()),
        file: file.into(),
        line,
    }
}

fn di_edges(files: &ParsedFiles) -> Vec<GEdge> {
    Di.edges(files)
}

#[test]
fn a_path_is_lowercased_loses_its_trailing_slash_and_turns_every_parameter_into_braces() {
    assert_eq!(normalize("/Api/Orders/:id/"), "/api/orders/{}");
    assert_eq!(normalize("api/orders/{id:int}"), "/api/orders/{}");
    assert_eq!(
        normalize("/patients/[id]/visits/[[...rest]]"),
        "/patients/{}/visits/{}"
    );
    assert_eq!(normalize("/"), "/");
}

#[test]
fn the_extractors_run_in_the_order_hisserver_aspnet_nest_express_next() {
    let ids: Vec<&str> = all().iter().map(|f| f.id()).collect();
    assert_eq!(ids, ["hisserver", "aspnet", "nest", "express", "next"]);
}

#[test]
fn mini_his_routes_from_the_convention_extractor_equal_the_old_endpoint_table() {
    let ctx = context_of(&his());
    assert!(extractor("hisserver").detect(&ctx));
    let routes = extractor("hisserver").routes(&ctx);
    let cfg = default_config();
    let old: Vec<_> = ctx
        .cs
        .iter()
        .flat_map(|p| match p.symbols.first() {
            Some(s) => extract_endpoints(&s.loc.file, &p.symbols, &p.raw_calls, &cfg),
            None => Vec::new(),
        })
        .collect();
    assert!(!old.is_empty());
    let mut old_keys: Vec<String> = old
        .iter()
        .map(|e| format!("{} {}", e.verb, normalize(&e.route)))
        .collect();
    old_keys.sort();
    assert_eq!(keys(&routes), old_keys);
    assert!(keys(&routes).contains(&"POST /api/m02f00720/cuprescription".to_string()));
    let post = routes
        .iter()
        .find(|r| r.path == "/api/m02f00720/cuprescription")
        .unwrap();
    assert_eq!(
        post.handler,
        "HIS.API/Controllers/M02/M02F00720Controller.cs#M02F00720Controller.CUPrescription"
    );
    assert_eq!(post.framework, "his-server");
    // the ASP.NET extractor leaves the controllers the convention already covers
    assert_eq!(extractor("aspnet").routes(&ctx), []);
}

#[test]
fn an_aspnet_controller_with_http_and_route_attributes_yields_its_routes() {
    let ctx = context_of(&[(
        "Api/OrdersController.cs",
        r#"namespace Shop.Api {
  [ApiController]
  [Route("api/[controller]")]
  public class OrdersController : ControllerBase {
    [HttpGet] public IActionResult List() { return Ok(); }
    [HttpGet("{id:int}")] public IActionResult Get(int id) { return Ok(); }
    [HttpPost("create")] public IActionResult Create() { return Ok(); }
    [Route("ping")] [HttpDelete] public IActionResult Ping() { return Ok(); }
    public IActionResult Helper() { return Ok(); }
  }
}"#,
    )]);
    assert!(extractor("aspnet").detect(&ctx));
    let routes = extractor("aspnet").routes(&ctx);
    assert_eq!(
        keys(&routes),
        [
            "DELETE /api/orders/ping",
            "GET /api/orders",
            "GET /api/orders/{}",
            "POST /api/orders/create"
        ]
    );
    assert_eq!(
        routes.iter().find(|r| r.verb == "POST").unwrap(),
        &route(
            "POST",
            "/api/orders/create",
            "Api/OrdersController.cs#OrdersController.Create",
            "aspnet"
        )
    );
}

#[test]
fn a_minimal_api_map_yields_a_route() {
    let ctx = context_of(&[(
        "Api/OrderEndpoints.cs",
        r#"namespace Shop.Api {
  public static class OrderEndpoints {
    public static void MapOrders(this WebApplication app) {
      var g = app.MapGroup("/api/orders");
      g.MapGet("/{id}", OrderHandlers.GetOrder);
      g.MapPost("/", () => Results.Ok());
      app.MapGet("/health", () => Results.Ok());
    }
  }
  public static class OrderHandlers {
    public static IResult GetOrder(int id) { return Results.Ok(); }
  }
}"#,
    )]);
    let routes = extractor("aspnet").routes(&ctx);
    assert_eq!(
        keys(&routes),
        ["GET /api/orders/{}", "GET /health", "POST /api/orders"]
    );
    assert_eq!(
        routes
            .iter()
            .find(|r| r.path == "/api/orders/{}")
            .unwrap()
            .handler,
        "Api/OrderEndpoints.cs#OrderHandlers.GetOrder"
    );
    // a lambda belongs to the method that maps it
    assert_eq!(
        routes.iter().find(|r| r.path == "/health").unwrap().handler,
        "Api/OrderEndpoints.cs#OrderEndpoints.MapOrders"
    );
}

#[test]
fn express_app_get_and_router_mounted_under_a_prefix_yield_the_full_path() {
    let ctx = context_of(&ts());
    assert!(extractor("express").detect(&ctx));
    let routes = extractor("express").routes(&ctx);
    assert_eq!(
        keys(&routes),
        ["GET /health", "GET /orders", "POST /orders"]
    );
    let get = routes
        .iter()
        .find(|r| r.verb == "GET" && r.path == "/orders")
        .unwrap();
    assert_eq!(get.handler, "src/routes/orders.ts#<module>.get /:6");
    assert_eq!(
        routes.iter().find(|r| r.path == "/health").unwrap().handler,
        "src/server.ts#<module>.get /health:9"
    );
    assert_eq!(get.framework, "express");
}

#[test]
fn an_express_route_handled_by_a_named_function_points_at_that_function() {
    let ctx = context_of(&[
        (
            "src/app.ts",
            "import express from \"express\";\nimport { listUsers } from \"./users\";\nconst app = express();\napp.get(\"/users/:id\", listUsers);\n",
        ),
        ("src/users.ts", "export function listUsers(req: unknown, res: unknown) { return 1; }\n"),
    ]);
    assert_eq!(
        extractor("express").routes(&ctx),
        [route(
            "GET",
            "/users/{}",
            "src/users.ts#listUsers",
            "express"
        )]
    );
}

#[test]
fn a_router_with_no_recognised_mount_is_dropped_an_express_app_keeps_its_local_path_middleware_mounts_are_read(
) {
    let router_file = "import { Router } from \"express\";\nexport const r = Router();\nr.get(\"/x\", (req, res) => { res.send(1); });\n";
    let got = |mount: &str| {
        let app = format!(
            "import express from \"express\";\nimport {{ r }} from \"./r\";\nconst app = express();\n{mount}\napp.get(\"/self\", (req, res) => {{ res.send(1); }});\n"
        );
        keys(&extractor("express").routes(&context_of(&[
            ("src/app.ts", app.as_str()),
            ("src/r.ts", router_file),
        ])))
    };
    assert_eq!(got("app.use(\"/api\", r);"), ["GET /api/x", "GET /self"]);
    assert_eq!(
        got("app.use(\"/api\", auth, r);"),
        ["GET /api/x", "GET /self"]
    );
    assert_eq!(got("app.use(\"/api\", require(\"./r\"));"), ["GET /self"]);
    assert_eq!(got(""), ["GET /self"]);
}

#[test]
fn a_nestjs_controller_and_its_method_decorators_yield_routes() {
    let ctx = context_of(&ts());
    assert!(extractor("nest").detect(&ctx));
    assert_eq!(
        extractor("nest").routes(&ctx),
        [
            route(
                "GET",
                "/orders",
                "src/nest/orders.controller.ts#OrdersController.findAll",
                "nest"
            ),
            route(
                "POST",
                "/orders",
                "src/nest/orders.controller.ts#OrdersController.create",
                "nest"
            ),
        ]
    );
}

#[test]
fn a_nextjs_app_api_route_file_yields_one_route_per_exported_verb() {
    let ctx = context_of(&ts());
    assert!(extractor("next").detect(&ctx));
    assert_eq!(
        extractor("next").routes(&ctx),
        [
            route(
                "GET",
                "/api/patients",
                "app/api/patients/route.ts#GET",
                "next"
            ),
            route(
                "POST",
                "/api/patients",
                "app/api/patients/route.ts#POST",
                "next"
            ),
        ]
    );
}

#[test]
fn a_file_named_myroute_ts_under_app_api_is_not_a_nextjs_route_file() {
    let ctx = context_of(&[
        (
            "app/api/myroute.ts",
            "export async function GET() { return 1; }\n",
        ),
        (
            "app/api/ok/route.ts",
            "export async function GET() { return 1; }\n",
        ),
        (
            "app/route.ts",
            "export async function GET() { return 1; }\n",
        ),
    ]);
    assert_eq!(
        keys(&extractor("next").routes(&ctx)),
        ["GET /", "GET /api/ok"]
    );
}

#[test]
fn a_route_built_from_a_non_constant_string_is_dropped() {
    let ctx = context_of(&[
        (
            "src/app.ts",
            r#"import express from "express";
const app = express();
const BASE = "/dyn";
app.get(BASE + "/x", (req, res) => { res.send(1); });
app.get(`/t/${BASE}`, (req, res) => { res.send(1); });
app.get("/ok", (req, res) => { res.send(1); });
"#,
        ),
        (
            "src/c.controller.ts",
            r#"import { Controller, Get } from "@nestjs/common";
const PATH = "x";
@Controller("c")
export class C {
  @Get(PATH) dyn() { return 1; }
  @Get("fixed") fixed() { return 1; }
  @Get() root() { return 1; }
}
"#,
        ),
        (
            "Api/DynController.cs",
            r#"namespace A { public class DynController : ControllerBase {
  [HttpGet(Routes.List)] public IActionResult List() { return Ok(); }
  [HttpGet("fine")] public IActionResult Fine() { return Ok(); }
} }"#,
        ),
    ]);
    assert_eq!(keys(&extractor("express").routes(&ctx)), ["GET /ok"]);
    assert_eq!(
        keys(&extractor("nest").routes(&ctx)),
        ["GET /c", "GET /c/fixed"]
    );
    assert_eq!(keys(&extractor("aspnet").routes(&ctx)), ["GET /fine"]);
}

#[test]
fn route_edges_links_each_handler_to_its_route() {
    let routes = [route("GET", "/a/{}", "x.ts#h", "express")];
    assert_eq!(
        route_edges(&routes),
        [GEdge {
            src: "x.ts#h".into(),
            dst: "GET /a/{}".into(),
            kind: "handles_route".into(),
            confidence: "high".into(),
            reason: "convention".into()
        }]
    );
}

#[test]
fn add_scoped_iorderservice_orderservice_yields_an_injects_edge() {
    let ctx = context_of(&[
        (
            "Svc/OrderService.cs",
            r#"namespace Shop.Svc {
  public interface IOrderService { void Place(); }
  public class OrderService : IOrderService { public void Place() { } }
}"#,
        ),
        (
            "Program.cs",
            r#"using Shop.Svc;
var builder = WebApplication.CreateBuilder(args);
builder.Services.AddScoped<IOrderService, OrderService>();
builder.Services.AddSingleton<IUnknown, AlsoUnknown>();
"#,
        ),
    ]);
    let edges: Vec<GEdge> = di_edges(&ctx)
        .into_iter()
        .filter(|e| e.reason == "di-registration")
        .collect();
    assert_eq!(
        edges,
        [inject(
            "Svc/OrderService.cs#IOrderService",
            "Svc/OrderService.cs#OrderService",
            "di-registration"
        )]
    );
}

#[test]
fn a_constructor_parameter_typed_by_an_interface_yields_an_injects_edge() {
    let ctx = context_of(&his());
    let edges: Vec<GEdge> = di_edges(&ctx)
        .into_iter()
        .filter(|e| e.reason == "ctor-param")
        .collect();
    assert!(edges.contains(&inject(
        "HIS.Server/Features/Command/M02/M02F00720Commands.cs#M02F00720Commands.CUPrescriptionHandler",
        "HIS.Server/Service/M02/M02F00720Service.cs#IM02F00720Service",
        "ctor-param",
    )));
    // IMediator and HIS_DBContext are not in the repo: no edge
    assert!(edges.iter().all(|e| e.dst.contains("IM02F00720Service")));
}

#[test]
fn a_typescript_constructor_parameter_typed_by_a_class_yields_an_injects_edge() {
    let ctx = context_of(&ts());
    assert!(di_edges(&ctx).contains(&inject(
        "src/nest/orders.controller.ts#OrdersController",
        "src/services/order-service.ts#OrderService",
        "ctor-param"
    )));
}

#[test]
fn a_parameter_type_found_in_two_namespaces_is_not_guessed() {
    let ctx = context_of(&[
        ("A/IRepo.cs", "namespace A { public interface IRepo { } }"),
        ("B/IRepo.cs", "namespace B { public interface IRepo { } }"),
        (
            "C/User.cs",
            "namespace C { public class User { public User(IRepo r) { } } }",
        ),
        (
            "D/Owner.cs",
            "using B;\nnamespace D { public class Owner { public Owner(IRepo r) { } } }",
        ),
    ]);
    assert_eq!(
        di_edges(&ctx),
        [inject("D/Owner.cs#Owner", "B/IRepo.cs#IRepo", "ctor-param")]
    );
}

#[test]
fn m02_prescription_is_an_entity_and_the_handler_that_uses_it_has_a_uses_entity_edge() {
    let ctx = context_of(&his());
    let (entities, edges) = entity_graph(&ctx);
    let found = entities
        .iter()
        .find(|e| e.name == "M02_Prescription")
        .unwrap();
    assert_eq!(
        found,
        &entity(
            "HIS.Core/EntityFramework/Entity/M02/M02_Prescription.cs#M02_Prescription",
            "M02_Prescription",
            "M02_Prescription",
            "HIS.Core/EntityFramework/Entity/M02/M02_Prescription.cs",
            3
        )
    );
    assert!(edges.contains(&uses(
        "HIS.Server/Service/M02/M02F00720Service.cs#M02F00720Service.Save",
        &found.id
    )));
    // the entity's own members do not "use" it
    assert!(!edges.iter().any(|e| e.src.starts_with(&found.id)));
}

#[test]
fn an_entity_named_only_in_a_string_or_a_comment_gets_no_edge() {
    let ctx = context_of(&[
        (
            "Data/Shop.cs",
            r#"namespace Shop.Data {
  public class Invoice { public int Id { get; set; } }
  public class Ctx : DbContext { public DbSet<Invoice> Rows { get; set; } }
}"#,
        ),
        (
            "Svc/Billing.cs",
            r#"namespace Shop.Svc {
  public class Billing {
    public string Label() { return "Invoice"; }
    public int Note() { // Invoice is created elsewhere
      /* Invoice */ return 1;
    }
    public object Make() { return new Invoice(); }
  }
}"#,
        ),
    ]);
    let srcs: Vec<String> = entity_graph(&ctx).1.into_iter().map(|e| e.src).collect();
    assert_eq!(srcs, ["Svc/Billing.cs#Billing.Make"]);
}

#[test]
fn a_class_held_by_a_dbset_is_an_entity_and_a_symbol_that_touches_the_dbset_uses_it() {
    let ctx = context_of(&[
        (
            "Data/Shop.cs",
            r#"namespace Shop.Data {
  public class Invoice { public int Id { get; set; } }
  public class ShopContext : DbContext { public DbSet<Invoice> Invoices { get; set; } }
}"#,
        ),
        (
            "Svc/Billing.cs",
            r#"namespace Shop.Svc {
  public class Billing {
    private readonly ShopContext _db;
    public int Count() { return _db.Invoices.Count(); }
    public int Other() { return 1; }
  }
}"#,
        ),
    ]);
    let (entities, edges) = entity_graph(&ctx);
    assert_eq!(
        entities,
        [entity(
            "Data/Shop.cs#Invoice",
            "Invoice",
            "Invoices",
            "Data/Shop.cs",
            2
        )]
    );
    let srcs: Vec<&str> = edges
        .iter()
        .filter(|e| e.kind == "uses_entity")
        .map(|e| e.src.as_str())
        .collect();
    assert_eq!(srcs, ["Svc/Billing.cs#Billing.Count"]);
}

#[test]
fn the_prisma_model_order_is_an_entity() {
    let ctx = context_of(&ts());
    let (entities, edges) = entity_graph(&ctx);
    assert!(entities.contains(&entity(
        "prisma/schema.prisma#Order",
        "Order",
        "Order",
        "prisma/schema.prisma",
        10
    )));
    assert!(edges.contains(&uses(
        "src/services/order-service.ts#OrderService.create",
        "prisma/schema.prisma#Order"
    )));
}

#[test]
fn a_typeorm_class_with_entity_is_an_entity_named_by_its_table_argument() {
    let ctx = context_of(&[(
        "src/user.entity.ts",
        "import { Entity } from \"typeorm\";\n@Entity(\"users\")\nexport class UserRow {\n  id = 1;\n}\n",
    )]);
    assert_eq!(
        entity_graph(&ctx).0,
        [entity(
            "src/user.entity.ts#UserRow",
            "UserRow",
            "users",
            "src/user.entity.ts",
            2
        )]
    );
}
