import { test, expect, beforeAll } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { initParser, parseCSharp } from "../engine/csharp.ts";

const FIXTURE = join(import.meta.dir, "fixtures", "mini-his");
const CONTROLLER = "HIS.API/Controllers/M02/M02F00720Controller.cs";
const COMMANDS = "HIS.Server/Features/Command/M02/M02F00720Commands.cs";

const read = (rel: string) => readFileSync(join(FIXTURE, rel), "utf8");

beforeAll(async () => {
  await initParser();
});

test("controller: class attributes, method attributes and body, raw calls", () => {
  const { symbols, rawCalls, warning } = parseCSharp(CONTROLLER, read(CONTROLLER));
  expect(warning).toBeUndefined();

  const cls = symbols.find((s) => s.kind === "class" && s.name === "M02F00720Controller")!;
  expect(cls.id).toBe(`${CONTROLLER}#M02F00720Controller`);
  expect(cls.container).toBeUndefined();
  expect(cls.attributes).toContain("Route");
  expect(cls.attributes).toContain("ApiController");
  expect(cls.attr_args?.Route).toBe("api/[controller]");
  expect(cls.loc).toEqual({ file: CONTROLLER, line: 7, end_line: 31 });

  const m = symbols.find((s) => s.kind === "method" && s.name === "CUPrescription")!;
  expect(m.id).toBe(`${CONTROLLER}#M02F00720Controller.CUPrescription`);
  expect(m.container).toBe("M02F00720Controller");
  expect(m.attributes).toContain("HttpPost");
  expect(m.attr_args?.HttpPost).toBe("CUPrescription");
  expect(m.body).toContain("_mediator.Send");
  expect(m.signature).toBe(
    "public async Task<IActionResult> CUPrescription([FromBody] PrescriptionRequest request)",
  );
  expect(m.loc.line).toBe(18);

  const ctor = symbols.find((s) => s.kind === "ctor")!;
  expect(ctor.id).toBe(`${CONTROLLER}#M02F00720Controller.M02F00720Controller`);
  expect(ctor.body).toContain("_mediator = mediator");
  expect(cls.body).toBeUndefined();

  expect(rawCalls).toContainEqual({
    from: m.id,
    callee: "M02F00720Commands.CUPrescription",
    loc: { file: CONTROLLER, line: 21 },
  });
  expect(rawCalls).toContainEqual({ from: m.id, callee: "Send", loc: { file: CONTROLLER, line: 21 } });
});

test("nested types use the dotted chain of enclosing types as container", () => {
  const { symbols, rawCalls } = parseCSharp(COMMANDS, read(COMMANDS));
  const rec = symbols.find((s) => s.name === "CUPrescription")!;
  expect(rec.kind).toBe("class");
  expect(rec.container).toBe("M02F00720Commands");
  expect(rec.id).toBe(`${COMMANDS}#M02F00720Commands.CUPrescription`);

  const handle = symbols.find((s) => s.name === "Handle" && s.container?.endsWith("CUPrescriptionHandler"))!;
  expect(handle.container).toBe("M02F00720Commands.CUPrescriptionHandler");
  expect(handle.id).toBe(`${COMMANDS}#M02F00720Commands.CUPrescriptionHandler.Handle`);
  expect(rawCalls).toContainEqual({ from: handle.id, callee: "Save", loc: { file: COMMANDS, line: 22 } });
});

test("interface is emitted with kind interface", () => {
  const file = "HIS.Server/Service/M02/M02F00720Service.cs";
  const { symbols } = parseCSharp(file, read(file));
  expect(symbols.find((s) => s.name === "IM02F00720Service")?.kind).toBe("interface");
  expect(symbols.filter((s) => s.name === "Save").map((s) => s.container)).toEqual([
    "IM02F00720Service",
    "M02F00720Service",
  ]);
});

test("entity properties are emitted with kind property", () => {
  const file = "HIS.Core/EntityFramework/Entity/M02/M02_Prescription.cs";
  const { symbols } = parseCSharp(file, read(file));
  const prop = symbols.find((s) => s.kind === "property" && s.name === "Frequency")!;
  expect(prop.container).toBe("M02_Prescription");
  expect(prop.id).toBe(`${file}#M02_Prescription.Frequency`);
  expect(prop.signature).toBe("public string? Frequency { get; set; }");
  expect(prop.body).toBeUndefined();
  expect(prop.attributes).toEqual([]);
  expect(prop.loc).toEqual({ file, line: 8, end_line: 8 });
  expect(symbols.filter((s) => s.kind === "property").map((s) => s.name)).toEqual([
    "PrescriptionID", "PatientID", "CreatedAt", "Frequency",
  ]);
});

test("property signatures drop accessor bodies, initializers and expression bodies", () => {
  const src = `class P
{
    public string Full { get { return a + b; } private set { a = value; } }
    public List<X> Xs { get; set; } = new List<X>();
    public int Count => Xs.Count;
}`;
  const sig = (name: string) => parseCSharp("P.cs", src).symbols.find((s) => s.name === name)?.signature;
  expect(sig("Full")).toBe("public string Full { get; private set; }");
  expect(sig("Xs")).toBe("public List<X> Xs { get; set; }");
  expect(sig("Count")).toBe("public int Count { get; }");
});

test("broken source yields parse_error and no symbols", () => {
  const r = parseCSharp("Broken.cs", "class {");
  expect(r.symbols).toEqual([]);
  expect(r.warning).toEqual({ file: "Broken.cs", reason: "parse_error" });
});

test("source over 512KB yields too_large", () => {
  const r = parseCSharp("Big.cs", "//" + "x".repeat(512 * 1024));
  expect(r.symbols).toEqual([]);
  expect(r.warning).toEqual({ file: "Big.cs", reason: "too_large" });
});

test("with receivers on, raw calls carry the receiver and its type from fields, parameters and locals", () => {
  const { rawCalls } = parseCSharp(CONTROLLER, read(CONTROLLER), { receivers: true });
  const send = rawCalls.find((c) => c.callee === "Send" && c.loc.line === 21)!;
  expect(send.receiver).toBe("_mediator");
  expect(send.receiverType).toBe("IMediator");
  const created = rawCalls.find((c) => c.callee === "M02F00720Commands.CUPrescription")!;
  expect(created.receiver).toBeUndefined();

  const save = parseCSharp(COMMANDS, read(COMMANDS), { receivers: true }).rawCalls.find((c) => c.callee === "Save")!;
  expect(save).toMatchObject({ receiver: "_service", receiverType: "IM02F00720Service" });

  const src = [
    "class A {",
    "  void Run(Repo repo, List<Item> items) {",
    "    repo.Save();",
    "    var h = new Helper();",
    "    h.Go();",
    "    Store s = Make();",
    "    s.Put();",
    "    this.Local();",
    "    Util.Format();",
    "    items.Add(null);",
    "  }",
    "}",
  ].join("\n");
  const calls = parseCSharp("a.cs", src, { receivers: true }).rawCalls.map((c) => [c.callee, c.receiver, c.receiverType]);
  expect(calls).toEqual([
    ["Save", "repo", "Repo"],
    ["Helper", undefined, undefined],
    ["Go", "h", "Helper"],
    ["Make", undefined, undefined],
    ["Put", "s", "Store"],
    ["Local", "this", undefined],
    ["Format", "Util", undefined],
    ["Add", "items", "List"],
  ]);
});

test("without the receivers option raw calls keep their old shape", () => {
  for (const c of parseCSharp(CONTROLLER, read(CONTROLLER)).rawCalls) expect(Object.keys(c).sort()).toEqual(["callee", "from", "loc"]);
});

test("with receivers on, a null-conditional call keeps its callee and receiver", () => {
  const src = "class A { void R(Repo a) { a?.Foo(); a?.B.Go(); } }";
  const calls = parseCSharp("a.cs", src, { receivers: true }).rawCalls.map((c) => [c.callee, c.receiver, c.receiverType]);
  expect(calls).toEqual([
    ["Foo", "a", "Repo"],
    ["Go", "a.B", undefined],
  ]);
});
