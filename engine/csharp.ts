import { createRequire } from "node:module";
import { Language, Parser, type Node, type TreeCursor } from "web-tree-sitter";
import type { Loc, Symbol, Warning } from "./types.ts";

/** `receiver`: text before the last `.` of the callee; `receiverType`: its declared type, when the file shows it. */
export type RawCall = { from: string; callee: string; receiver?: string; receiverType?: string; /** type of a first argument written `new T(..)` (receivers mode) */ arg0Type?: string; loc: Loc };
export type ParseResult = { symbols: Symbol[]; rawCalls: RawCall[]; warning?: Warning };

const MAX_BYTES = 512 * 1024;

/** Type declarations that nest; record/struct/enum are reported as `class`. */
const TYPE_KINDS: Record<string, Symbol["kind"]> = {
  class_declaration: "class",
  record_declaration: "class",
  struct_declaration: "class",
  enum_declaration: "class",
  interface_declaration: "interface",
};
const MEMBER_KINDS: Record<string, Symbol["kind"]> = {
  method_declaration: "method",
  constructor_declaration: "ctor",
};
/** Where a declaration's one-line signature stops (`accessor_list`/`=`: property accessors and initializer). */
const SIGNATURE_END = new Set([
  "block", "arrow_expression_clause", "declaration_list", "enum_member_declaration_list", "accessor_list", "=", ";", "{",
]);

let parser: Parser | undefined;

/** Load the C# grammar once. Must resolve before `parseCSharp` is called. */
export async function initParser(): Promise<void> {
  if (parser) return;
  await Parser.init();
  const wasm = createRequire(import.meta.url).resolve("tree-sitter-c-sharp/tree-sitter-c_sharp.wasm");
  const p = new Parser();
  p.setLanguage(await Language.load(wasm));
  parser = p;
}

export type ParseOptions = { /** fill `receiver`/`receiverType` on raw calls (off: the old call shape) */ receivers?: boolean };

/** Symbols (types, methods, ctors) and unresolved calls of one C# file. */
export function parseCSharp(file: string, source: string, opts: ParseOptions = {}): ParseResult {
  if (!parser) throw new Error("parseCSharp called before initParser() resolved");
  if (Buffer.byteLength(source, "utf8") > MAX_BYTES) return { symbols: [], rawCalls: [], warning: { file, reason: "too_large" } };
  const tree = parser.parse(source);
  if (!tree || tree.rootNode.hasError) {
    tree?.delete();
    return { symbols: [], rawCalls: [], warning: { file, reason: "parse_error" } };
  }
  const out: ParseResult = { symbols: [], rawCalls: [] };
  const cursor = tree.walk();
  visitChildren(cursor, { file, source, containers: [], out, ...(opts.receivers ? { types: new Map() } : {}) });
  cursor.delete();
  tree.delete();
  return out;
}

type Ctx = {
  file: string;
  source: string;
  containers: string[];
  from?: string;
  out: ParseResult;
  types?: Map<string, string>; // receiver text (`_repo`, `this._repo`) -> declared type; set only with `receivers`
};

function visitChildren(cursor: TreeCursor, ctx: Ctx): void {
  if (!cursor.gotoFirstChild()) return;
  do visit(cursor, ctx);
  while (cursor.gotoNextSibling());
  cursor.gotoParent();
}

function visit(cursor: TreeCursor, ctx: Ctx): void {
  const node = cursor.currentNode;
  const typeKind = TYPE_KINDS[node.type];
  const memberKind = MEMBER_KINDS[node.type];
  if (typeKind) {
    const sym = addSymbol(node, typeKind, ctx);
    const types = ctx.types && memberTypes(node);
    visitChildren(cursor, { ...ctx, containers: [...ctx.containers, sym.name], from: undefined, ...(types ? { types } : {}) });
    return;
  }
  if (memberKind) {
    const sym = addSymbol(node, memberKind, ctx);
    const body = node.childForFieldName("body");
    if (body) sym.body = body.text;
    const types = ctx.types && withParams(node, ctx.types);
    visitChildren(cursor, { ...ctx, from: sym.id, ...(types ? { types } : {}) });
    return;
  }
  if (node.type === "property_declaration") {
    addSymbol(node, "property", ctx); // accessor calls are not recorded
    return;
  }
  if (ctx.from) {
    const callee = calleeOf(node);
    if (callee) ctx.out.rawCalls.push(withReceiver({ from: ctx.from, callee, loc: { file: ctx.file, line: node.startPosition.row + 1 } }, node, ctx));
    if (ctx.types && node.type === "variable_declaration") noteDeclared(node, ctx.types);
  }
  visitChildren(cursor, ctx);
}

function addSymbol(node: Node, kind: Symbol["kind"], ctx: Ctx): Symbol {
  const name = node.childForFieldName("name")?.text ?? "";
  const container = ctx.containers.length ? ctx.containers.join(".") : undefined;
  const { attributes, attr_args } = attributesOf(node);
  const sym: Symbol = {
    id: `${ctx.file}#${container ? `${container}.` : ""}${name}`,
    kind,
    name,
    ...(container ? { container } : {}),
    signature: signatureOf(node, ctx.source),
    attributes,
    ...(attr_args ? { attr_args } : {}),
    loc: { file: ctx.file, line: node.startPosition.row + 1, end_line: node.endPosition.row + 1 },
  };
  ctx.out.symbols.push(sym);
  return sym;
}

/** `[Route("x")] [ApiController]` -> names `Route`, `ApiController`; first string argument per attribute. */
function attributesOf(node: Node): { attributes: string[]; attr_args?: Record<string, string> } {
  const attributes: string[] = [];
  const args: Record<string, string> = {};
  for (const list of node.children) {
    if (list?.type !== "attribute_list") continue;
    for (const attr of list.namedChildren) {
      if (attr?.type !== "attribute") continue;
      const name = attr.childForFieldName("name")?.text ?? "";
      attributes.push(name);
      const first = firstStringArg(attr);
      if (first !== undefined && !Object.hasOwn(args, name)) args[name] = first;
    }
  }
  return Object.keys(args).length ? { attributes, attr_args: args } : { attributes };
}

function firstStringArg(attr: Node): string | undefined {
  const argList = attr.namedChildren.find((c) => c?.type === "attribute_argument_list");
  for (const arg of argList?.namedChildren ?? []) {
    const lit = arg?.namedChildren.find((c) => c?.type === "string_literal" || c?.type === "verbatim_string_literal");
    if (!lit) continue;
    if (lit.type === "verbatim_string_literal") return lit.text.slice(2, -1).replaceAll('""', '"');
    return lit.namedChildren.map((c) => c?.text ?? "").join("");
  }
  return undefined;
}

/** Declaration text after the attributes up to the body, collapsed to one line. */
function signatureOf(node: Node, source: string): string {
  const head = headOf(node, source);
  if (node.type !== "property_declaration") return head;
  // Property: `<head> { get; set; }` with accessor bodies, initializer and `=> expr` dropped.
  const accessors = node.childForFieldName("accessors")?.namedChildren
    .filter((c): c is Node => c?.type === "accessor_declaration")
    .map((a) => `${headOf(a, source)};`);
  return `${head} { ${accessors?.length ? accessors.join(" ") : "get;"} }`;
}

function headOf(node: Node, source: string): string {
  const parts = node.children.filter((c): c is Node => !!c && c.type !== "attribute_list" && c.type !== "comment");
  const start = parts[0]?.startIndex ?? node.startIndex;
  const endNode = parts.find((c) => SIGNATURE_END.has(c.type));
  const end = endNode ? endNode.startIndex : node.endIndex;
  return source.slice(start, end).replace(/\s+/g, " ").trim();
}

/** `a.b.Send(` -> `Send`; `Foo<T>(` -> `Foo`; `new A.B<T>(` -> `A.B`. */
function calleeOf(node: Node): string | undefined {
  if (node.type === "object_creation_expression") {
    const type = node.childForFieldName("type");
    return type ? stripTypeArgs(type.text) : undefined;
  }
  if (node.type !== "invocation_expression") return undefined;
  const fn = node.childForFieldName("function");
  if (!fn) return undefined;
  const target = fn.type === "identifier" || fn.type === "generic_name" ? fn
    : fn.type === "conditional_access_expression" ? fn.namedChildren.find((c) => c?.type === "member_binding_expression")?.childForFieldName("name")
    : fn.childForFieldName("name");
  return target ? stripTypeArgs(target.text) : undefined;
}

function stripTypeArgs(text: string): string {
  let out = "";
  let depth = 0;
  for (const ch of text) {
    if (ch === "<") depth++;
    else if (ch === ">") depth--;
    else if (depth === 0 && !/\s/.test(ch)) out += ch;
  }
  return out;
}

const MAX_RECEIVER = 120;

function withReceiver(call: RawCall, node: Node, ctx: Ctx): RawCall {
  if (!ctx.types || node.type !== "invocation_expression") return call;
  const created = node.childForFieldName("arguments")?.namedChildren[0]?.namedChildren.find((c) => c?.type === "object_creation_expression")?.childForFieldName("type");
  if (created) call = { ...call, arg0Type: stripTypeArgs(created.text) };
  const fn = node.childForFieldName("function");
  if (fn?.type !== "member_access_expression" && fn?.type !== "conditional_access_expression") return call;
  const target = fn.type === "conditional_access_expression" ? fn.namedChildren.find((c) => c?.type === "member_binding_expression") : fn.childForFieldName("name");
  const receiver = (target ? ctx.source.slice(fn.startIndex, target.startIndex) : fn.text).replace(/\s+/g, "").replaceAll("?.", ".").replace(/[.?]+$/, "");
  if (!receiver) return call;
  const type = ctx.types.get(receiver) ?? (receiver.startsWith("this.") ? undefined : ctx.types.get(`this.${receiver}`));
  return { ...call, receiver: receiver.slice(0, MAX_RECEIVER), ...(type ? { receiverType: type } : {}) };
}

/** `Store s = ...` / `var h = new Helper()` / `IRepo _repo;`: remember each variable's type. */
function noteDeclared(decl: Node, types: Map<string, string>, prefix = ""): void {
  const declared = decl.childForFieldName("type");
  for (const v of decl.namedChildren) {
    if (v?.type !== "variable_declarator") continue;
    const name = v.childForFieldName("name")?.text;
    const created = v.namedChildren.find((c) => c?.type === "object_creation_expression")?.childForFieldName("type");
    const type = declared?.type === "implicit_type" ? created && typeText(created) : declared && typeText(declared);
    if (name && type) types.set(prefix + name, type);
  }
}

/** Fields and properties of a type, as `this.x` receivers (bare `x` is looked up as `this.x` too). */
function memberTypes(typeNode: Node): Map<string, string> {
  const types = new Map<string, string>();
  for (const member of typeNode.childForFieldName("body")?.namedChildren ?? []) {
    if (member?.type === "field_declaration") {
      const decl = member.namedChildren.find((c) => c?.type === "variable_declaration");
      if (decl) noteDeclared(decl, types, "this.");
    } else if (member?.type === "property_declaration") {
      const name = member.childForFieldName("name")?.text;
      const type = member.childForFieldName("type");
      if (name && type) types.set(`this.${name}`, typeText(type));
    }
  }
  return types;
}

function withParams(member: Node, outer: Map<string, string>): Map<string, string> {
  const types = new Map(outer);
  for (const p of member.childForFieldName("parameters")?.namedChildren ?? []) {
    if (p?.type !== "parameter") continue;
    const name = p.childForFieldName("name")?.text;
    const type = p.childForFieldName("type");
    if (name && type) types.set(name, typeText(type));
  }
  return types;
}

/** `List<Item>` -> `List`; `Repo?` -> `Repo`. */
const typeText = (type: Node): string => stripTypeArgs(type.text).replace(/[?\[\]]+$/, "");
