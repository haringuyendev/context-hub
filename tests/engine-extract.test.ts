import { test, expect, beforeAll } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { initParser, parseCSharp } from "../engine/csharp.ts";
import { loadConfig } from "../engine/config.ts";
import { extractEndpoints } from "../engine/extract/endpoints.ts";
import { extractHandlers } from "../engine/extract/handlers.ts";
import { extractServices } from "../engine/extract/services.ts";
import { extractEntities } from "../engine/extract/entities.ts";
import { extractMigration } from "../engine/extract/sql.ts";
import { extractReport, extractTest } from "../engine/extract/misc.ts";

const FIXTURE = join(import.meta.dir, "fixtures", "mini-his");
const cfg = loadConfig(FIXTURE);
const read = (rel: string) => readFileSync(join(FIXTURE, rel), "utf8");
const parse = (rel: string) => parseCSharp(rel, read(rel));

const CONTROLLER = "HIS.API/Controllers/M02/M02F00720Controller.cs";
const COMMANDS = "HIS.Server/Features/Command/M02/M02F00720Commands.cs";
const SERVICE = "HIS.Server/Service/M02/M02F00720Service.cs";
const ENTITY = "HIS.Core/EntityFramework/Entity/M02/M02_Prescription.cs";
const MIGRATION = "Migrations/20260617_M02_AddFrequencyToPrescription.sql";

beforeAll(async () => {
  await initParser();
});

test("endpoint: POST api/M02F00720/CUPrescription sends the command", () => {
  const { symbols, rawCalls } = parse(CONTROLLER);
  const eps = extractEndpoints(CONTROLLER, symbols, rawCalls, cfg);
  expect(eps).toHaveLength(2);
  expect(eps[1]).toMatchObject({
    verb: "GET",
    route: "api/M02F00720/GetPrescription",
    sends: "M02F00720Commands.GetPrescription",
  });
  expect(eps[0]).toMatchObject({
    verb: "POST",
    route: "api/M02F00720/CUPrescription",
    controller: "M02F00720Controller",
    method: "CUPrescription",
    sends: "M02F00720Commands.CUPrescription",
    feature: "M02F00720",
  });
  expect(eps[0]!.loc).toEqual({ file: CONTROLLER, line: 18, end_line: expect.any(Number) });
});

test("endpoint: file outside Controllers/ yields nothing", () => {
  const { symbols, rawCalls } = parse(CONTROLLER);
  expect(extractEndpoints("HIS.Server/Other/M02F00720Controller.cs", symbols, rawCalls, cfg)).toEqual([]);
});

test("endpoint: route joining, verbs, qualified attributes, no Http attribute", () => {
  const src = `
[Route("api/[controller]")]
public class M05F00001Controller : ControllerBase {
  [Microsoft.AspNetCore.Mvc.HttpGetAttribute]
  public IActionResult List() { return Ok(); }
  [HttpDelete("/v2/remove")]
  public IActionResult Remove() { return Ok(); }
  [HttpPut("~/root/put")]
  public IActionResult Put() { return Ok(); }
  public IActionResult Helper() { return Ok(); }
}`;
  const file = "HIS.API/Controllers/M05/M05F00001Controller.cs";
  const { symbols, rawCalls } = parseCSharp(file, src);
  const eps = extractEndpoints(file, symbols, rawCalls, cfg);
  expect(eps.map((e) => [e.verb, e.route, e.method])).toEqual([
    ["GET", "api/M05F00001", "List"],
    ["DELETE", "v2/remove", "Remove"],
    ["PUT", "root/put", "Put"],
  ]);
  expect(eps[0]!.sends).toBeUndefined();
});

test("endpoint: controller without a feature code in its file name is skipped", () => {
  const src = `[Route("api/x")] public class XController { [HttpGet] public int A() { return 1; } }`;
  const file = "HIS.API/Controllers/XController.cs";
  const { symbols, rawCalls } = parseCSharp(file, src);
  expect(extractEndpoints(file, symbols, rawCalls, cfg)).toEqual([]);
});

test("handlers: requests paired with their Handle bodies", () => {
  const { symbols } = parse(COMMANDS);
  const hs = extractHandlers(COMMANDS, symbols, cfg);
  expect(hs.map((h) => h.request)).toEqual(["CUPrescription", "GetPrescription"]);
  expect(hs[0]).toMatchObject({
    request: "CUPrescription",
    handler: "CUPrescriptionHandler",
    kind: "command",
    feature: "M02F00720",
  });
  expect(hs[0]!.body).toContain("_service.Save");
  expect(hs[0]!.body!.length).toBeGreaterThan(0);
  expect(extractHandlers("HIS.Server/Other/M02F00720Commands.cs", symbols, cfg)).toEqual([]);
});

test("handlers: Features/Query is a query", () => {
  const file = "HIS.Server/Features/Query/M02/M02F00730Queries.cs";
  const src = `public static class M02F00730Queries {
    public record Find(long Id);
    public class FindHandler { public int Handle(Find q) { return 1; } }
  }`;
  const { symbols } = parseCSharp(file, src);
  const hs = extractHandlers(file, symbols, cfg);
  expect(hs).toHaveLength(1);
  expect(hs[0]).toMatchObject({ request: "Find", handler: "FindHandler", kind: "query", feature: "M02F00730" });
});

test("service: interface, deps, public methods, module", () => {
  const { symbols } = parse(SERVICE);
  const svcs = extractServices(SERVICE, symbols, cfg);
  expect(svcs).toHaveLength(1);
  expect(svcs[0]).toMatchObject({
    class: "M02F00720Service",
    interface: "IM02F00720Service",
    deps: ["HIS_DBContext"],
    methods: ["Save"],
    module: "M02",
    feature: "M02F00720",
  });
  expect(extractServices("HIS.Server/Other/M02F00720Service.cs", symbols, cfg)).toEqual([]);
});

test("service: generic deps and several constructor parameters", () => {
  const file = "HIS.Server/Service/M03/M03F00001Service.cs";
  const src = `public class M03F00001Service : BaseService, IM03F00001Service {
    public M03F00001Service(HIS_DBContext db, ILogger<M03F00001Service> log, Dictionary<string, int> map = null) { }
    public void A() { }
    private void B() { }
  }`;
  const { symbols } = parseCSharp(file, src);
  const [s] = extractServices(file, symbols, cfg);
  expect(s!.deps).toEqual(["HIS_DBContext", "ILogger<M03F00001Service>", "Dictionary<string, int>"]);
  expect(s!.interface).toBe("IM03F00001Service");
  expect(s!.methods).toEqual(["A"]);
});

test("entity: table and public props", () => {
  const { symbols } = parse(ENTITY);
  const [e] = extractEntities(ENTITY, symbols, cfg);
  expect(e).toMatchObject({ table: "M02_Prescription", module: "M02" });
  expect(e!.props).toContainEqual({ name: "Frequency", type: "string?" });
  expect(e!.props).toContainEqual({ name: "PrescriptionID", type: "long" });
  expect(extractEntities("HIS.Core/Other/M02_Prescription.cs", symbols, cfg)).toEqual([]);
});

test("migration: date, module, statements", () => {
  const m = extractMigration(MIGRATION, read(MIGRATION), cfg);
  expect(m.date).toBe("20260617");
  expect(m.module).toBe("M02");
  expect(m.feature).toBeUndefined();
  expect(m.name).toBe("M02_AddFrequencyToPrescription");
  expect(m.statements[0]).toStartWith("ALTER TABLE");
  expect(m.statements).toHaveLength(1);
  expect(m.loc).toEqual({ file: MIGRATION, line: 1 });
});

test("migration: feature code, case-insensitive statements, 200 char cut", () => {
  const file = "Migrations/20260701_M02F00720_Seed.sql";
  const long = "insert into T values ('" + "x".repeat(300) + "')";
  const m = extractMigration(file, `  create table T (id int);\nGO\n${long}\nselect 1;\n`, cfg);
  expect(m.feature).toBe("M02F00720");
  expect(m.module).toBe("M02");
  expect(m.statements).toHaveLength(2);
  expect(m.statements[0]).toBe("create table T (id int);");
  expect(m.statements[1]!.length).toBe(200);
});

test("report and test file", () => {
  expect(extractReport("REPORT/R04R90001.repx")).toEqual({ code: "R04R90001", file: "REPORT/R04R90001.repx" });
  expect(extractTest("HIS.Tests/M02/PrescriptionTests.cs", cfg)).toEqual({
    file: "HIS.Tests/M02/PrescriptionTests.cs",
    module: "M02",
  });
  expect(extractTest("HIS.Tests/M02/M02F00720Tests.cs", cfg).feature).toBe("M02F00720");
});
