import { beforeAll, describe, expect, test } from "bun:test";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { loadConfig } from "../engine/config.ts";
import { initParser, parseCSharp, type ParseResult } from "../engine/csharp.ts";
import { extractEndpoints } from "../engine/extract/endpoints.ts";
import { diEdges } from "../engine/graph/di.ts";
import { entityGraph } from "../engine/graph/entities.ts";
import { ENTRY_EXTRACTORS, routeEdges } from "../engine/graph/entry.ts";
import { normalizeRoute, type EntryCtx } from "../engine/graph/route-path.ts";
import type { GRoute, GSymbol } from "../engine/graph/types.ts";
import { initTypeScript, parseTypeScript, type TsParseResult } from "../engine/typescript.ts";

const HIS = join(import.meta.dir, "fixtures", "mini-his");
const TS = join(import.meta.dir, "fixtures", "mini-ts");

beforeAll(async () => {
  await initParser();
  await initTypeScript();
});

function listFiles(root: string, dir = root): string[] {
  const out: string[] = [];
  for (const name of readdirSync(dir)) {
    const full = join(dir, name);
    if (statSync(full).isDirectory()) out.push(...listFiles(root, full));
    else out.push(relative(root, full));
  }
  return out.sort();
}

/** Parse every .cs/.ts/.tsx source of a file map the way the indexer will, and build the extractor context. */
function contextOf(sources: Record<string, string>): EntryCtx {
  const parsed = new Map<string, ParseResult | TsParseResult>();
  const symbols: GSymbol[] = [];
  for (const [file, text] of Object.entries(sources)) {
    let result: ParseResult | TsParseResult | undefined;
    if (file.endsWith(".cs")) result = parseCSharp(file, text, { receivers: true });
    else if (/\.tsx?$/.test(file)) result = parseTypeScript(file, text, file.endsWith(".tsx"));
    if (!result) continue;
    parsed.set(file, result);
    const module = file.endsWith(".cs") ? (/namespace\s+([\w.]+)/.exec(text)?.[1] ?? "") : dirname(file);
    for (const s of result.symbols) {
      const qualified = s.container ? `${s.container}.${s.name}` : s.name;
      symbols.push({ id: s.id, kind: s.kind, name: s.name, qualified, file, line: s.loc.line, end_line: s.loc.end_line ?? s.loc.line, module });
    }
  }
  return { symbols, parsed, files: Object.keys(sources), read: (f) => sources[f] ?? "", cfg: loadConfig(HIS) };
}

function fixture(root: string): Record<string, string> {
  return Object.fromEntries(listFiles(root).filter((f) => !f.startsWith("docs/")).map((f) => [f, readFileSync(join(root, f), "utf8")]));
}

const extractor = (name: string) => ENTRY_EXTRACTORS.find((e) => e.name === name)!;
const keys = (routes: GRoute[]): string[] => routes.map((r) => `${r.verb} ${r.path}`).sort();

describe("route paths", () => {
  test("a path is lowercased, loses its trailing slash and turns every parameter into {}", () => {
    expect(normalizeRoute("/Api/Orders/:id/")).toBe("/api/orders/{}");
    expect(normalizeRoute("api/orders/{id:int}")).toBe("/api/orders/{}");
    expect(normalizeRoute("/patients/[id]/visits/[[...rest]]")).toBe("/patients/{}/visits/{}");
    expect(normalizeRoute("/")).toBe("/");
  });
});

describe("entry extractors", () => {
  test("the extractors run in the order hisserver, aspnet, nest, express, next", () => {
    expect(ENTRY_EXTRACTORS.map((e) => e.name)).toEqual(["hisserver", "aspnet", "nest", "express", "next"]);
  });

  test("mini-his routes from the convention extractor equal the old endpoint table", () => {
    const ctx = contextOf(fixture(HIS));
    expect(extractor("hisserver").detect(ctx.files!, ctx.read)).toBe(true);
    const routes = extractor("hisserver").routes(ctx);
    const old = [...ctx.parsed.entries()].flatMap(([file, p]) => extractEndpoints(file, p.symbols, p.rawCalls, ctx.cfg!));
    expect(old.length).toBeGreaterThan(0);
    expect(routes.map((r) => `${r.verb} ${r.path}`).sort()).toEqual(
      old.map((e) => `${e.verb} ${normalizeRoute(e.route)}`).sort(),
    );
    expect(keys(routes)).toContain("POST /api/m02f00720/cuprescription");
    const post = routes.find((r) => r.path === "/api/m02f00720/cuprescription")!;
    expect(post.handler).toBe("HIS.API/Controllers/M02/M02F00720Controller.cs#M02F00720Controller.CUPrescription");
    expect(post.framework).toBe("his-server");
    // the ASP.NET extractor leaves the controllers the convention already covers
    expect(extractor("aspnet").routes(ctx)).toEqual([]);
  });

  test("an ASP.NET controller with Http and Route attributes yields its routes", () => {
    const ctx = contextOf({
      "Api/OrdersController.cs": `namespace Shop.Api {
  [ApiController]
  [Route("api/[controller]")]
  public class OrdersController : ControllerBase {
    [HttpGet] public IActionResult List() { return Ok(); }
    [HttpGet("{id:int}")] public IActionResult Get(int id) { return Ok(); }
    [HttpPost("create")] public IActionResult Create() { return Ok(); }
    [Route("ping")] [HttpDelete] public IActionResult Ping() { return Ok(); }
    public IActionResult Helper() { return Ok(); }
  }
}`,
    });
    expect(extractor("aspnet").detect(ctx.files!, ctx.read)).toBe(true);
    const routes = extractor("aspnet").routes(ctx);
    expect(keys(routes)).toEqual(["DELETE /api/orders/ping", "GET /api/orders", "GET /api/orders/{}", "POST /api/orders/create"]);
    expect(routes.find((r) => r.verb === "POST")).toEqual({
      verb: "POST",
      path: "/api/orders/create",
      handler: "Api/OrdersController.cs#OrdersController.Create",
      framework: "aspnet",
    });
  });

  test("a minimal API map yields a route", () => {
    const ctx = contextOf({
      "Api/OrderEndpoints.cs": `namespace Shop.Api {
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
}`,
    });
    const routes = extractor("aspnet").routes(ctx);
    expect(keys(routes)).toEqual(["GET /api/orders/{}", "GET /health", "POST /api/orders"]);
    expect(routes.find((r) => r.path === "/api/orders/{}")!.handler).toBe("Api/OrderEndpoints.cs#OrderHandlers.GetOrder");
    // a lambda belongs to the method that maps it
    expect(routes.find((r) => r.path === "/health")!.handler).toBe("Api/OrderEndpoints.cs#OrderEndpoints.MapOrders");
  });

  test("Express app.get and router mounted under a prefix yield the full path", () => {
    const ctx = contextOf(fixture(TS));
    expect(extractor("express").detect(ctx.files!, ctx.read)).toBe(true);
    const routes = extractor("express").routes(ctx);
    expect(keys(routes)).toEqual(["GET /health", "GET /orders", "POST /orders"]);
    const get = routes.find((r) => r.verb === "GET" && r.path === "/orders")!;
    expect(get.handler).toBe("src/routes/orders.ts#<module>.get /:6");
    expect(routes.find((r) => r.path === "/health")!.handler).toBe("src/server.ts#<module>.get /health:9");
    expect(get.framework).toBe("express");
  });

  test("an Express route handled by a named function points at that function", () => {
    const ctx = contextOf({
      "src/app.ts": `import express from "express";
import { listUsers } from "./users";
const app = express();
app.get("/users/:id", listUsers);
`,
      "src/users.ts": `export function listUsers(req: unknown, res: unknown) { return 1; }\n`,
    });
    expect(extractor("express").routes(ctx)).toEqual([
      { verb: "GET", path: "/users/{}", handler: "src/users.ts#listUsers", framework: "express" },
    ]);
  });

  test("a Router with no recognised mount is dropped, an express() app keeps its local path, middleware mounts are read", () => {
    const routerFile = `import { Router } from "express";
export const r = Router();
r.get("/x", (req, res) => { res.send(1); });
`;
    const mounted = (mount: string) =>
      contextOf({
        "src/app.ts": `import express from "express";\nimport { r } from "./r";\nconst app = express();\n${mount}\napp.get("/self", (req, res) => { res.send(1); });\n`,
        "src/r.ts": routerFile,
      });
    const got = (mount: string) => keys(extractor("express").routes(mounted(mount)));
    expect(got('app.use("/api", r);')).toEqual(["GET /api/x", "GET /self"]);
    expect(got('app.use("/api", auth, r);')).toEqual(["GET /api/x", "GET /self"]);
    expect(got('app.use("/api", require("./r"));')).toEqual(["GET /self"]);
    expect(got("")).toEqual(["GET /self"]);
  });

  test("a NestJS controller and its method decorators yield routes", () => {
    const ctx = contextOf(fixture(TS));
    expect(extractor("nest").detect(ctx.files!, ctx.read)).toBe(true);
    const routes = extractor("nest").routes(ctx);
    expect(routes).toEqual([
      { verb: "GET", path: "/orders", handler: "src/nest/orders.controller.ts#OrdersController.findAll", framework: "nest" },
      { verb: "POST", path: "/orders", handler: "src/nest/orders.controller.ts#OrdersController.create", framework: "nest" },
    ]);
  });

  test("a Next.js app/api route file yields one route per exported verb", () => {
    const ctx = contextOf(fixture(TS));
    expect(extractor("next").detect(ctx.files!, ctx.read)).toBe(true);
    expect(extractor("next").routes(ctx)).toEqual([
      { verb: "GET", path: "/api/patients", handler: "app/api/patients/route.ts#GET", framework: "next" },
      { verb: "POST", path: "/api/patients", handler: "app/api/patients/route.ts#POST", framework: "next" },
    ]);
  });

  test("a file named myroute.ts under app/api is not a Next.js route file", () => {
    const ctx = contextOf({
      "app/api/myroute.ts": "export async function GET() { return 1; }\n",
      "app/api/ok/route.ts": "export async function GET() { return 1; }\n",
      "app/route.ts": "export async function GET() { return 1; }\n",
    });
    expect(keys(extractor("next").routes(ctx))).toEqual(["GET /", "GET /api/ok"]);
  });

  test("a route built from a non-constant string is dropped", () => {
    const ctx = contextOf({
      "src/app.ts": `import express from "express";
const app = express();
const BASE = "/dyn";
app.get(BASE + "/x", (req, res) => { res.send(1); });
app.get(\`/t/\${BASE}\`, (req, res) => { res.send(1); });
app.get("/ok", (req, res) => { res.send(1); });
`,
      "src/c.controller.ts": `import { Controller, Get } from "@nestjs/common";
const PATH = "x";
@Controller("c")
export class C {
  @Get(PATH) dyn() { return 1; }
  @Get("fixed") fixed() { return 1; }
  @Get() root() { return 1; }
}
`,
      "Api/DynController.cs": `namespace A { public class DynController : ControllerBase {
  [HttpGet(Routes.List)] public IActionResult List() { return Ok(); }
  [HttpGet("fine")] public IActionResult Fine() { return Ok(); }
} }`,
    });
    expect(keys(extractor("express").routes(ctx))).toEqual(["GET /ok"]);
    expect(keys(extractor("nest").routes(ctx))).toEqual(["GET /c", "GET /c/fixed"]);
    expect(keys(extractor("aspnet").routes(ctx))).toEqual(["GET /fine"]);
  });

  test("routeEdges links each handler to its route", () => {
    const routes: GRoute[] = [{ verb: "GET", path: "/a/{}", handler: "x.ts#h", framework: "express" }];
    expect(routeEdges(routes)).toEqual([
      { src: "x.ts#h", dst: "GET /a/{}", kind: "handles_route", confidence: "high", reason: "convention" },
    ]);
  });
});

describe("dependency injection", () => {
  test("AddScoped<IOrderService, OrderService> yields an injects edge", () => {
    const ctx = contextOf({
      "Svc/OrderService.cs": `namespace Shop.Svc {
  public interface IOrderService { void Place(); }
  public class OrderService : IOrderService { public void Place() { } }
}`,
      "Program.cs": `using Shop.Svc;
var builder = WebApplication.CreateBuilder(args);
builder.Services.AddScoped<IOrderService, OrderService>();
builder.Services.AddSingleton<IUnknown, AlsoUnknown>();
`,
    });
    const edges = diEdges(ctx).filter((e) => e.reason === "di-registration");
    expect(edges).toEqual([
      { src: "Svc/OrderService.cs#IOrderService", dst: "Svc/OrderService.cs#OrderService", kind: "injects", confidence: "high", reason: "di-registration" },
    ]);
  });

  test("a constructor parameter typed by an interface yields an injects edge", () => {
    const ctx = contextOf(fixture(HIS));
    const edges = diEdges(ctx).filter((e) => e.reason === "ctor-param");
    expect(edges).toContainEqual({
      src: "HIS.Server/Features/Command/M02/M02F00720Commands.cs#M02F00720Commands.CUPrescriptionHandler",
      dst: "HIS.Server/Service/M02/M02F00720Service.cs#IM02F00720Service",
      kind: "injects",
      confidence: "high",
      reason: "ctor-param",
    });
    // IMediator and HIS_DBContext are not in the repo: no edge
    expect(edges.every((e) => e.dst.includes("IM02F00720Service"))).toBe(true);
  });

  test("a TypeScript constructor parameter typed by a class yields an injects edge", () => {
    const ctx = contextOf(fixture(TS));
    expect(diEdges(ctx)).toContainEqual({
      src: "src/nest/orders.controller.ts#OrdersController",
      dst: "src/services/order-service.ts#OrderService",
      kind: "injects",
      confidence: "high",
      reason: "ctor-param",
    });
  });

  test("a parameter type found in two namespaces is not guessed", () => {
    const ctx = contextOf({
      "A/IRepo.cs": `namespace A { public interface IRepo { } }`,
      "B/IRepo.cs": `namespace B { public interface IRepo { } }`,
      "C/User.cs": `namespace C { public class User { public User(IRepo r) { } } }`,
      "D/Owner.cs": `using B;\nnamespace D { public class Owner { public Owner(IRepo r) { } } }`,
    });
    expect(diEdges(ctx)).toEqual([
      { src: "D/Owner.cs#Owner", dst: "B/IRepo.cs#IRepo", kind: "injects", confidence: "high", reason: "ctor-param" },
    ]);
  });
});

describe("data entities", () => {
  test("M02_Prescription is an entity and the handler that uses it has a uses_entity edge", () => {
    const ctx = contextOf(fixture(HIS));
    const { entities, edges } = entityGraph(ctx);
    const entity = entities.find((e) => e.name === "M02_Prescription")!;
    expect(entity).toEqual({
      id: "HIS.Core/EntityFramework/Entity/M02/M02_Prescription.cs#M02_Prescription",
      name: "M02_Prescription",
      table: "M02_Prescription",
      file: "HIS.Core/EntityFramework/Entity/M02/M02_Prescription.cs",
      line: 3,
    });
    expect(edges).toContainEqual({
      src: "HIS.Server/Service/M02/M02F00720Service.cs#M02F00720Service.Save",
      dst: entity.id,
      kind: "uses_entity",
      confidence: "low",
      reason: "name-unique-guess",
    });
    // the entity's own members do not "use" it
    expect(edges.some((e) => e.src.startsWith(entity.id))).toBe(false);
  });

  test("an entity named only in a string or a comment gets no edge", () => {
    const ctx = contextOf({
      "Data/Shop.cs": `namespace Shop.Data {
  public class Invoice { public int Id { get; set; } }
  public class Ctx : DbContext { public DbSet<Invoice> Rows { get; set; } }
}`,
      "Svc/Billing.cs": `namespace Shop.Svc {
  public class Billing {
    public string Label() { return "Invoice"; }
    public int Note() { // Invoice is created elsewhere
      /* Invoice */ return 1;
    }
    public object Make() { return new Invoice(); }
  }
}`,
    });
    expect(entityGraph(ctx).edges.map((e) => e.src)).toEqual(["Svc/Billing.cs#Billing.Make"]);
  });

  test("a class held by a DbSet is an entity and a symbol that touches the DbSet uses it", () => {
    const ctx = contextOf({
      "Data/Shop.cs": `namespace Shop.Data {
  public class Invoice { public int Id { get; set; } }
  public class ShopContext : DbContext { public DbSet<Invoice> Invoices { get; set; } }
}`,
      "Svc/Billing.cs": `namespace Shop.Svc {
  public class Billing {
    private readonly ShopContext _db;
    public int Count() { return _db.Invoices.Count(); }
    public int Other() { return 1; }
  }
}`,
    });
    const { entities, edges } = entityGraph(ctx);
    expect(entities).toEqual([{ id: "Data/Shop.cs#Invoice", name: "Invoice", table: "Invoices", file: "Data/Shop.cs", line: 2 }]);
    expect(edges.filter((e) => e.kind === "uses_entity").map((e) => e.src)).toEqual(["Svc/Billing.cs#Billing.Count"]);
  });

  test("the Prisma model Order is an entity", () => {
    const ctx = contextOf(fixture(TS));
    const { entities, edges } = entityGraph(ctx);
    expect(entities).toContainEqual({ id: "prisma/schema.prisma#Order", name: "Order", table: "Order", file: "prisma/schema.prisma", line: 10 });
    expect(edges).toContainEqual({
      src: "src/services/order-service.ts#OrderService.create",
      dst: "prisma/schema.prisma#Order",
      kind: "uses_entity",
      confidence: "low",
      reason: "name-unique-guess",
    });
  });

  test("a TypeORM class with @Entity() is an entity named by its table argument", () => {
    const ctx = contextOf({
      "src/user.entity.ts": `import { Entity } from "typeorm";
@Entity("users")
export class UserRow {
  id = 1;
}
`,
    });
    const { entities } = entityGraph(ctx);
    expect(entities).toEqual([{ id: "src/user.entity.ts#UserRow", name: "UserRow", table: "users", file: "src/user.entity.ts", line: 2 }]);
  });
});
