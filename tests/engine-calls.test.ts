import { test, expect, beforeAll } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { initParser, parseCSharp } from "../engine/csharp.ts";
import { resolveCalls } from "../engine/calls.ts";
import type { Call, Symbol } from "../engine/types.ts";

const FIXTURE = join(import.meta.dir, "fixtures", "mini-his");
const CONTROLLER = "HIS.API/Controllers/M02/M02F00720Controller.cs";
const COMMANDS = "HIS.Server/Features/Command/M02/M02F00720Commands.cs";

beforeAll(async () => {
  await initParser();
});

const method = (file: string, container: string, name: string): Symbol => ({
  id: `${file}#${container}.${name}`,
  kind: "method",
  name,
  container,
  signature: name,
  attributes: [],
  loc: { file, line: 1 },
});

const raw = (from: string, callee: string) => ({ from, callee });
const edge = (from: string, to: string): Call => ({ from, to, resolution: "by-name" });

test("fixture: controller method calls the request record, Send creates no edge", () => {
  const parsed = [CONTROLLER, COMMANDS].map((f) => parseCSharp(f, readFileSync(join(FIXTURE, f), "utf8")));
  const symbols = parsed.flatMap((p) => p.symbols);
  const rawCalls = parsed.flatMap((p) => p.rawCalls);
  const calls = resolveCalls(symbols, rawCalls);

  const from = `${CONTROLLER}#M02F00720Controller.CUPrescription`;
  const to = symbols.find((s) => s.name === "CUPrescription" && s.container === "M02F00720Commands")!.id;
  expect(calls).toContainEqual(edge(from, to));
  expect(rawCalls.some((c) => c.callee === "Send")).toBe(true);
  expect(calls.some((c) => c.to.endsWith(".Send"))).toBe(false);
});

test("Validate in 6 files is ambiguous: no edge", () => {
  const targets = [1, 2, 3, 4, 5, 6].map((i) => method(`f${i}.cs`, "V", "Validate"));
  const caller = method("caller.cs", "C", "Run");
  expect(resolveCalls([...targets, caller], [raw(caller.id, "Validate")])).toEqual([]);
});

test("5 or fewer repo-wide candidates give edges; same file wins", () => {
  const others = [1, 2, 3].map((i) => method(`f${i}.cs`, "V", "Validate"));
  const caller = method("caller.cs", "C", "Run");
  expect(resolveCalls([...others, caller], [raw(caller.id, "Validate")])).toHaveLength(3);

  const local = method("caller.cs", "C", "Validate");
  const calls = resolveCalls([...others, caller, local], [raw(caller.id, "Validate")]);
  expect(calls).toEqual([edge(caller.id, local.id)]);
});

test("IA.B falls back to class A.B by naming convention", () => {
  const save = method("svc.cs", "M02F00720Service", "Save");
  const caller = method("c.cs", "C", "Run");
  const calls = resolveCalls([save, caller], [raw(caller.id, "IM02F00720Service.Save")]);
  expect(calls).toEqual([edge(caller.id, save.id)]);
});

test("no self-edge, deduped, sorted by from then to", () => {
  const recursive = method("a.cs", "A", "Go");
  expect(resolveCalls([recursive], [raw(recursive.id, "Go")])).toEqual([]);

  const x = method("x.cs", "X", "Go");
  const y = method("y.cs", "Y", "Go");
  const z = method("z.cs", "Z", "Run");
  const calls = resolveCalls([z, y, x], [raw(z.id, "Go"), raw(z.id, "Go")]);
  expect(calls).toEqual([edge(z.id, x.id), edge(z.id, y.id)]);
});
