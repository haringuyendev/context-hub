import { createRequire } from "node:module";
import { Language, Parser, type Node } from "web-tree-sitter";
import type { ParseResult, RawCall } from "./csharp.ts";
import type { Loc, Symbol } from "./types.ts";

/** `aliases` (re-exports only): exported name -> source name, for `export { b as c } from`. */
export type TsImport = { file: string; spec: string; names: string[]; default?: string; aliases?: Record<string, string> };
export type TsParseResult = ParseResult & { imports: TsImport[]; exports: string[] };

const MAX_BYTES = 512 * 1024;
const MAX_RECEIVER = 120;
const MODULE = "<module>";
const ROUTE_VERBS = new Set(["get", "post", "put", "patch", "delete"]);

const CLASS_NODES = new Set(["class_declaration", "abstract_class_declaration"]);
const FUNCTION_NODES = new Set(["function_declaration", "generator_function_declaration"]);
const FUNCTION_VALUES = new Set(["arrow_function", "function_expression", "generator_function"]);

let ts: Parser | undefined;
let tsx: Parser | undefined;

/** Load the TypeScript and TSX grammars once. Must resolve before `parseTypeScript` is called. */
export async function initTypeScript(): Promise<void> {
  if (ts && tsx) return;
  await Parser.init();
  const req = createRequire(import.meta.url);
  const make = async (wasm: string): Promise<Parser> => {
    const p = new Parser();
    p.setLanguage(await Language.load(req.resolve(`tree-sitter-typescript/${wasm}`)));
    return p;
  };
  ts = await make("tree-sitter-typescript.wasm");
  tsx = await make("tree-sitter-tsx.wasm");
}

/**
 * Symbols (classes, interfaces, functions, methods), unresolved calls, imports and exports of one
 * TypeScript or TSX file. A file with syntax errors still yields what could be read, plus a warning.
 */
export function parseTypeScript(file: string, source: string, isTsx: boolean): TsParseResult {
  const parser = isTsx ? tsx : ts;
  if (!parser) throw new Error("parseTypeScript called before initTypeScript() resolved");
  const out: TsParseResult = { symbols: [], rawCalls: [], imports: [], exports: [] };
  if (Buffer.byteLength(source, "utf8") > MAX_BYTES) return { ...out, warning: { file, reason: "too_large" } };
  const tree = parser.parse(source);
  if (!tree) return { ...out, warning: { file, reason: "parse_error" } };
  visit(tree.rootNode, { file, source, containers: [], types: new Map(), module: {}, out });
  if (tree.rootNode.hasError) out.warning = { file, reason: "parse_error" };
  tree.delete();
  return out;
}

type Ctx = {
  file: string;
  source: string;
  containers: string[];
  from?: string; // id of the symbol whose body is being read
  wrapper?: Node; // `export ...` statement around the declaration being read
  types: Map<string, string>; // receiver text (`repo`, `this.repo`) -> its declared type name
  module: { id?: string }; // the file's `<module>` symbol, made on the first module-level call
  out: TsParseResult;
};

function visit(node: Node, ctx: Ctx): void {
  switch (node.type) {
    case "import_statement":
      ctx.out.imports.push(importOf(node, ctx.file));
      return;
    case "export_statement":
      visitExport(node, ctx);
      return;
    case "decorator":
      return; // `@Body()` is metadata, not a call made by the decorated code
    case "interface_declaration":
    case "enum_declaration":
      addSymbol(node, node.type === "interface_declaration" ? "interface" : "class", ctx);
      return;
    case "lexical_declaration":
    case "variable_declaration":
      if (!ctx.from) {
        visitDeclarators(node, ctx);
        return;
      }
      break;
    case "method_definition":
    case "public_field_definition":
      if (ctx.containers.length && !ctx.from) {
        visitMember(node, ctx);
        return;
      }
      break;
    case "expression_statement":
      if (!ctx.from && !ctx.containers.length) {
        visitChildren(node, { ...ctx, from: moduleSymbol(node, ctx), wrapper: undefined });
        return;
      }
      break;
    case "call_expression":
    case "new_expression":
      recordCall(node, ctx);
      if (ctx.from && ctx.from === ctx.module.id && visitRouteCall(node, ctx)) return;
      break;
    case "variable_declarator":
      if (ctx.from) noteLocalType(node, ctx);
      break;
    default:
      if (CLASS_NODES.has(node.type) && !ctx.from) {
        visitClass(node, ctx);
        return;
      }
      if (FUNCTION_NODES.has(node.type) && !ctx.from) {
        const sym = addSymbol(node, "function", ctx);
        if (sym) visitChildren(node, { ...ctx, from: sym.id, wrapper: undefined, types: withParams(node, ctx.types) });
        return;
      }
  }
  visitChildren(node, { ...ctx, wrapper: undefined });
}

function visitChildren(node: Node, ctx: Ctx): void {
  for (const child of node.children) if (child) visit(child, ctx);
}

function visitExport(node: Node, ctx: Ctx): void {
  const declaration = node.childForFieldName("declaration");
  if (node.children.some((c) => c?.type === "default")) ctx.out.exports.push("default");
  const reexport = reexportOf(node, ctx.file);
  if (reexport) ctx.out.imports.push(reexport);
  for (const clause of node.children) {
    if (clause?.type !== "export_clause") continue;
    for (const spec of clause.namedChildren) {
      const name = spec?.childForFieldName("alias") ?? spec?.childForFieldName("name");
      if (name) ctx.out.exports.push(name.text);
    }
  }
  if (declaration) {
    ctx.out.exports.push(...declaredNames(declaration));
    visit(declaration, { ...ctx, wrapper: node });
    return;
  }
  for (const child of node.children) if (child && child !== declaration) visit(child, { ...ctx, wrapper: undefined });
}

/** Names a declaration introduces: `class A` -> A; `const a = 1, b = 2` -> a, b. */
function declaredNames(declaration: Node): string[] {
  if (declaration.type === "lexical_declaration" || declaration.type === "variable_declaration") {
    return declaration.namedChildren
      .filter((c): c is Node => c?.type === "variable_declarator")
      .map((d) => d.childForFieldName("name"))
      .filter((n): n is Node => !!n && n.type === "identifier")
      .map((n) => n.text);
  }
  const name = declaration.childForFieldName("name");
  return name ? [name.text] : [];
}

function visitClass(node: Node, ctx: Ctx): void {
  const sym = addSymbol(node, "class", ctx);
  const body = node.childForFieldName("body");
  if (!sym || !body) return;
  const inner: Ctx = { ...ctx, containers: [...ctx.containers, sym.name], from: undefined, wrapper: undefined, types: memberTypes(body) };
  for (const child of body.children) if (child) visit(child, inner);
}

/** `const f = () => {}` becomes a function symbol; every other declarator is read only for nested definitions. */
function visitDeclarators(node: Node, ctx: Ctx): void {
  for (const decl of node.namedChildren) {
    if (decl?.type !== "variable_declarator") continue;
    const name = decl.childForFieldName("name");
    const value = decl.childForFieldName("value");
    if (name?.type === "identifier" && value && FUNCTION_VALUES.has(value.type)) {
      const sym = addSymbol(node, "function", ctx, name.text, value);
      if (sym) {
        visit(value, { ...ctx, from: sym.id, wrapper: undefined, types: withParams(value, ctx.types) });
        continue;
      }
    }
    if (value) visit(value, { ...ctx, wrapper: undefined });
  }
}

/** A method, or a class field holding an arrow function. */
function visitMember(node: Node, ctx: Ctx): void {
  const value = node.type === "public_field_definition" ? node.childForFieldName("value") : node;
  if (!value || (node.type === "public_field_definition" && !FUNCTION_VALUES.has(value.type))) return;
  const name = node.childForFieldName("name")?.text;
  const kind = name === "constructor" ? "ctor" : "method";
  const sym = addSymbol(node, kind, ctx, name, value, decoratorsBefore(node));
  if (sym) visitChildren(value, { ...ctx, from: sym.id, wrapper: undefined, types: withParams(value, ctx.types) });
}

function addSymbol(
  node: Node,
  kind: Symbol["kind"],
  ctx: Ctx,
  explicitName?: string,
  bodyHolder: Node = node,
  leadingDecorators: Node[] = [],
): Symbol | undefined {
  const name = explicitName ?? node.childForFieldName("name")?.text ?? "";
  if (!name) return undefined;
  const outer = ctx.wrapper ?? node;
  const container = ctx.containers.length ? ctx.containers.join(".") : undefined;
  const { attributes, attr_args } = decoratorsOf([...leadingDecorators, ...childDecorators(outer), ...childDecorators(node)]);
  const sym: Symbol = {
    id: `${ctx.file}#${container ? `${container}.` : ""}${name}`,
    kind,
    name,
    ...(container ? { container } : {}),
    signature: signatureOf(outer, bodyHolder, ctx.source),
    attributes,
    ...(attr_args ? { attr_args } : {}),
    loc: { file: ctx.file, line: outer.startPosition.row + 1, end_line: outer.endPosition.row + 1 },
  };
  ctx.out.symbols.push(sym);
  return sym;
}

const childDecorators = (node: Node): Node[] => node.children.filter((c): c is Node => c?.type === "decorator");

/** Decorators written just before a class member are siblings of the member in the class body. */
function decoratorsBefore(node: Node): Node[] {
  const found: Node[] = [];
  for (let prev = node.previousSibling; prev?.type === "decorator"; prev = prev.previousSibling) found.unshift(prev);
  return found;
}

/** `@Controller("orders")` -> name `Controller`; first string argument per decorator. */
function decoratorsOf(decorators: Node[]): { attributes: string[]; attr_args?: Record<string, string> } {
  const attributes: string[] = [];
  const args: Record<string, string> = {};
  for (const d of decorators) {
    const expr = d.namedChildren[0];
    if (!expr) continue;
    const callee = expr.type === "call_expression" ? expr.childForFieldName("function") : expr;
    const name = callee?.type === "member_expression" ? callee.childForFieldName("property")?.text : callee?.text;
    if (!name) continue;
    attributes.push(name);
    const first = expr.type === "call_expression" ? firstStringArg(expr) : undefined;
    if (first !== undefined && !Object.hasOwn(args, name)) args[name] = first;
  }
  return Object.keys(args).length ? { attributes, attr_args: args } : { attributes };
}

function firstStringArg(call: Node): string | undefined {
  const lit = call.childForFieldName("arguments")?.namedChildren.find((c) => c?.type === "string" || c?.type === "template_string");
  if (!lit) return undefined;
  if (lit.type === "template_string") return lit.namedChildren.some((c) => c?.type === "template_substitution") ? undefined : lit.text.slice(1, -1);
  return lit.text.slice(1, -1);
}

/** Declaration text after the decorators up to the body, collapsed to one line. */
function signatureOf(outer: Node, bodyHolder: Node, source: string): string {
  const first = outer.children.find((c) => c && c.type !== "decorator" && c.type !== "comment");
  const start = first?.startIndex ?? outer.startIndex;
  const body = bodyHolder.childForFieldName("body");
  const end = body && body.startIndex >= start ? body.startIndex : outer.endIndex;
  return source.slice(start, end).replace(/\s+/g, " ").trim();
}

function importOf(node: Node, file: string): TsImport {
  const spec = node.childForFieldName("source")?.text.slice(1, -1) ?? "";
  const imp: TsImport = { file, spec, names: [] };
  const clause = node.namedChildren.find((c) => c?.type === "import_clause");
  for (const part of clause?.namedChildren ?? []) {
    if (!part) continue;
    if (part.type === "identifier") imp.default = part.text;
    else if (part.type === "namespace_import") imp.names.push("*");
    else if (part.type === "named_imports") {
      for (const s of part.namedChildren) {
        const name = s?.childForFieldName("name");
        if (name) imp.names.push(name.text);
      }
    }
  }
  return imp;
}

function recordCall(node: Node, ctx: Ctx): void {
  if (!ctx.from) return;
  const callee = calleeOf(node);
  if (!callee) return;
  const call: RawCall = { from: ctx.from, callee, loc: locOf(ctx.file, node) };
  const receiver = receiverOf(node);
  if (receiver !== undefined) {
    call.receiver = receiver;
    const type = ctx.types.get(receiver);
    if (type) call.receiverType = type;
  }
  ctx.out.rawCalls.push(call);
}

/** `a.b.send(` -> `a.b`; `send(` and `new A(` have none. */
function receiverOf(node: Node): string | undefined {
  if (node.type !== "call_expression") return undefined;
  const fn = node.childForFieldName("function");
  const object = fn?.type === "member_expression" ? fn.childForFieldName("object") : undefined;
  return object ? object.text.replace(/\s+/g, "").replaceAll("?.", ".").slice(0, MAX_RECEIVER) : undefined;
}

/** The file's `<file>#<module>` symbol, made on the first module-level call. */
function moduleSymbol(node: Node, ctx: Ctx): string {
  if (ctx.module.id) return ctx.module.id;
  const root = rootOf(node);
  const sym: Symbol = {
    id: `${ctx.file}#${MODULE}`,
    kind: "function",
    name: MODULE,
    signature: "",
    attributes: [],
    loc: { file: ctx.file, line: 1, end_line: root.endPosition.row + 1 },
  };
  ctx.out.symbols.push(sym);
  ctx.module.id = sym.id;
  return sym.id;
}

function rootOf(node: Node): Node {
  let n = node;
  while (n.parent) n = n.parent;
  return n;
}

/**
 * `router.get("/x", (req, res) => {...})` at module level: each inline handler becomes the symbol
 * `<file>#<module>.get /x:<line>` and its calls are its own. False when `node` is no such call.
 */
function visitRouteCall(node: Node, ctx: Ctx): boolean {
  const fn = node.childForFieldName("function");
  const verb = fn?.type === "member_expression" ? fn.childForFieldName("property")?.text : undefined;
  const args = node.childForFieldName("arguments");
  const path = firstStringArg(node);
  if (!verb || !ROUTE_VERBS.has(verb) || !args || path === undefined) return false;
  if (!args.namedChildren.some((a) => a && FUNCTION_VALUES.has(a.type))) return false;
  if (fn) visit(fn, ctx);
  for (const arg of args.namedChildren) {
    if (!arg) continue;
    if (!FUNCTION_VALUES.has(arg.type)) {
      visit(arg, ctx);
      continue;
    }
    const name = `${verb} ${path}:${arg.startPosition.row + 1}`;
    const sym: Symbol = {
      id: `${ctx.file}#${MODULE}.${name}`,
      kind: "function",
      name,
      container: MODULE,
      signature: signatureOf(arg, arg, ctx.source),
      attributes: [],
      loc: { file: ctx.file, line: arg.startPosition.row + 1, end_line: arg.endPosition.row + 1 },
    };
    ctx.out.symbols.push(sym);
    visitChildren(arg, { ...ctx, from: sym.id, types: withParams(arg, ctx.types) });
  }
  return true;
}

/** `const s: Store = ...` or `const h = new Helper()` inside a body: remember the local's type. */
function noteLocalType(decl: Node, ctx: Ctx): void {
  const name = decl.childForFieldName("name");
  if (name?.type !== "identifier") return;
  const value = decl.childForFieldName("value");
  const type = typeName(decl.childForFieldName("type")) ??
    (value?.type === "new_expression" ? value.childForFieldName("constructor")?.text : undefined);
  if (type) ctx.types.set(name.text, type);
}

/** The receiver types inside a function: the outer ones plus its typed parameters. */
function withParams(fn: Node, outer: Map<string, string>): Map<string, string> {
  const types = new Map(outer);
  for (const p of fn.childForFieldName("parameters")?.namedChildren ?? []) {
    const name = p?.childForFieldName("pattern");
    const type = typeName(p?.childForFieldName("type"));
    if (name?.type === "identifier" && type) types.set(name.text, type);
  }
  return types;
}

/** `this.x` types of a class: typed fields and constructor parameter properties. */
function memberTypes(body: Node): Map<string, string> {
  const types = new Map<string, string>();
  for (const member of body.namedChildren) {
    if (member?.type === "public_field_definition") {
      const type = typeName(member.childForFieldName("type"));
      const name = member.childForFieldName("name")?.text;
      if (name && type) types.set(`this.${name}`, type);
    }
    if (member?.type === "method_definition" && member.childForFieldName("name")?.text === "constructor") {
      for (const p of member.childForFieldName("parameters")?.namedChildren ?? []) {
        if (!p?.children.some((c) => c?.type === "accessibility_modifier" || c?.text === "readonly")) continue;
        const name = p.childForFieldName("pattern");
        const type = typeName(p.childForFieldName("type"));
        if (name?.type === "identifier" && type) types.set(`this.${name.text}`, type);
      }
    }
  }
  return types;
}

/** `: Box<Item>` -> `Box`; unions, literals and object types have no single name. */
function typeName(annotation: Node | null | undefined): string | undefined {
  const t = annotation?.type === "type_annotation" ? annotation.namedChildren[0] : annotation;
  if (!t) return undefined;
  if (t.type === "type_identifier" || t.type === "nested_type_identifier") return t.text;
  if (t.type === "generic_type") return t.childForFieldName("name")?.text;
  return undefined;
}

/** `export { a, b as c } from "./x"` -> names a, b; `export * from "./y"` -> `*`. */
function reexportOf(node: Node, file: string): TsImport | undefined {
  const source = node.childForFieldName("source");
  if (!source) return undefined;
  const imp: TsImport = { file, spec: source.text.slice(1, -1), names: [] };
  const clause = node.children.find((c) => c?.type === "export_clause");
  if (!clause) imp.names.push("*");
  for (const spec of clause?.namedChildren ?? []) {
    const name = spec?.childForFieldName("name");
    if (!name) continue;
    imp.names.push(name.text);
    const alias = spec?.childForFieldName("alias");
    if (alias) imp.aliases = { ...imp.aliases, [alias.text]: name.text };
  }
  return imp;
}

const locOf = (file: string, node: Node): Loc => ({ file, line: node.startPosition.row + 1 });

/** `a.b.send(` -> `send`; `fetch(` -> `fetch`; `new A.B(` -> `A.B`. */
function calleeOf(node: Node): string | undefined {
  if (node.type === "new_expression") {
    const ctor = node.childForFieldName("constructor");
    return ctor && (ctor.type === "identifier" || ctor.type === "member_expression") ? ctor.text.replace(/\s+/g, "") : undefined;
  }
  const fn = node.childForFieldName("function");
  if (!fn) return undefined;
  if (fn.type === "identifier") return fn.text;
  if (fn.type === "member_expression") return fn.childForFieldName("property")?.text;
  return undefined;
}
