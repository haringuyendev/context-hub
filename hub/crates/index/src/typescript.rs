//! TypeScript, TSX and JavaScript facts (symbols, decorators, raw calls, imports, exports) from one
//! tree-sitter parse. Port of engine/typescript.ts.

use crate::csharp::RawCall;
use ctxhub_core::format::{Loc, Symbol, Warning};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use tree_sitter::{Node, Parser};

const MAX_BYTES: usize = 512 * 1024;
const MAX_RECEIVER: usize = 120;
const MODULE: &str = "<module>";
const ROUTE_VERBS: [&str; 5] = ["get", "post", "put", "patch", "delete"];

/// `aliases` (re-exports only): exported name -> source name, for `export { b as c } from`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TsImport {
    pub file: String,
    pub spec: String,
    pub names: Vec<String>,
    pub default: Option<String>,
    pub aliases: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TsFile {
    pub symbols: Vec<Symbol>,
    pub raw_calls: Vec<RawCall>,
    pub imports: Vec<TsImport>,
    pub exports: Vec<String>,
    /// `too_large` (nothing read) or `parse_error` (what could be read is kept).
    pub warning: Option<Warning>,
}

fn is_class(kind: &str) -> bool {
    matches!(kind, "class_declaration" | "abstract_class_declaration")
}

fn is_function_decl(kind: &str) -> bool {
    matches!(
        kind,
        "function_declaration" | "generator_function_declaration"
    )
}

fn is_function_value(kind: &str) -> bool {
    matches!(
        kind,
        "arrow_function" | "function_expression" | "generator_function"
    )
}

/// TSX grammar for `.tsx` and for JavaScript (JSX allowed); the TypeScript grammar otherwise.
fn is_tsx(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    [".tsx", ".jsx", ".js", ".mjs", ".cjs"]
        .iter()
        .any(|e| p.ends_with(e))
}

/// Symbols (classes, interfaces, functions, methods), unresolved calls, imports and exports of one
/// TypeScript, TSX or JavaScript file. A file with syntax errors still yields what could be read, plus a warning.
pub fn parse_ts(path: &str, src: &str) -> TsFile {
    let warn = |reason: &str| Warning {
        file: path.to_string(),
        reason: reason.to_string(),
    };
    if src.len() > MAX_BYTES {
        return TsFile {
            warning: Some(warn("too_large")),
            ..TsFile::default()
        };
    }
    let language = if is_tsx(path) {
        tree_sitter_typescript::LANGUAGE_TSX
    } else {
        tree_sitter_typescript::LANGUAGE_TYPESCRIPT
    };
    let mut parser = Parser::new();
    if parser.set_language(&language.into()).is_err() {
        return TsFile {
            warning: Some(warn("parse_error")),
            ..TsFile::default()
        };
    }
    let Some(tree) = parser.parse(src, None) else {
        return TsFile {
            warning: Some(warn("parse_error")),
            ..TsFile::default()
        };
    };
    let mut w = Walker {
        file: path,
        source: src,
        out: TsFile::default(),
    };
    w.visit(tree.root_node(), &Ctx::new());
    if tree.root_node().has_error() {
        w.out.warning = Some(warn("parse_error"));
    }
    w.out
}

type Types = Rc<RefCell<HashMap<String, String>>>;

#[derive(Clone)]
struct Ctx<'t> {
    containers: Vec<String>,
    /// id of the symbol whose body is being read
    from: Option<String>,
    /// `export ...` statement around the declaration being read
    wrapper: Option<Node<'t>>,
    /// receiver text (`repo`, `this.repo`) -> its declared type name
    types: Types,
    /// the file's `<module>` symbol id, made on the first module-level call
    module: Rc<RefCell<Option<String>>>,
}

impl Ctx<'_> {
    fn new() -> Self {
        Ctx {
            containers: Vec::new(),
            from: None,
            wrapper: None,
            types: Types::default(),
            module: Rc::default(),
        }
    }

    fn without_wrapper(&self) -> Self {
        Ctx {
            wrapper: None,
            ..self.clone()
        }
    }
}

struct Walker<'s> {
    file: &'s str,
    source: &'s str,
    out: TsFile,
}

fn kids(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.children(&mut cursor).collect()
}

fn named_kids(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

fn field<'t>(node: Node<'t>, name: &str) -> Option<Node<'t>> {
    node.child_by_field_name(name)
}

/// Text without its first and last character (the quotes of a string).
fn unquote(text: &str) -> String {
    let mut chars = text.chars();
    chars.next();
    chars.next_back();
    chars.as_str().to_string()
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl<'s> Walker<'s> {
    fn text(&self, node: Node) -> &'s str {
        &self.source[node.byte_range()]
    }

    fn field_text(&self, node: Node, name: &str) -> Option<&'s str> {
        field(node, name).map(|n| self.text(n))
    }

    fn visit<'t>(&mut self, node: Node<'t>, ctx: &Ctx<'t>) {
        let kind = node.kind();
        match kind {
            "import_statement" => {
                let imp = self.import_of(node);
                self.out.imports.push(imp);
                return;
            }
            "export_statement" => {
                self.visit_export(node, ctx);
                return;
            }
            // `@Body()` is metadata, not a call made by the decorated code
            "decorator" => return,
            "interface_declaration" | "enum_declaration" => {
                self.add_symbol(
                    node,
                    if kind == "interface_declaration" {
                        "interface"
                    } else {
                        "class"
                    },
                    ctx,
                    None,
                    node,
                    &[],
                );
                return;
            }
            "lexical_declaration" | "variable_declaration" if ctx.from.is_none() => {
                self.visit_declarators(node, ctx);
                return;
            }
            "method_definition" | "public_field_definition"
                if !ctx.containers.is_empty() && ctx.from.is_none() =>
            {
                self.visit_member(node, ctx);
                return;
            }
            "expression_statement" if ctx.from.is_none() && ctx.containers.is_empty() => {
                let inner = Ctx {
                    from: Some(self.module_symbol(node, ctx)),
                    wrapper: None,
                    ..ctx.clone()
                };
                self.visit_children(node, &inner);
                return;
            }
            // a component rendered as `<CartList />` is a use of that function, as a call is
            "jsx_opening_element" | "jsx_self_closing_element" => self.record_call(node, ctx),
            "call_expression" | "new_expression" => {
                self.record_call(node, ctx);
                let in_module = ctx.from.is_some() && ctx.from == *ctx.module.borrow();
                if in_module && self.visit_route_call(node, ctx) {
                    return;
                }
            }
            "variable_declarator" if ctx.from.is_some() => self.note_local_type(node, ctx),
            _ if is_class(kind) && ctx.from.is_none() => {
                self.visit_class(node, ctx);
                return;
            }
            _ if is_function_decl(kind) && ctx.from.is_none() => {
                if let Some((id, _)) = self.add_symbol(node, "function", ctx, None, node, &[]) {
                    let inner = self.body_ctx(&id, node, ctx);
                    self.visit_children(node, &inner);
                }
                return;
            }
            _ => {}
        }
        self.visit_children(node, &ctx.without_wrapper());
    }

    fn visit_children<'t>(&mut self, node: Node<'t>, ctx: &Ctx<'t>) {
        for child in kids(node) {
            self.visit(child, ctx);
        }
    }

    /// The context inside function `fn_node` that is symbol `id`.
    fn body_ctx<'t>(&self, id: &str, fn_node: Node<'t>, ctx: &Ctx<'t>) -> Ctx<'t> {
        Ctx {
            from: Some(id.to_string()),
            wrapper: None,
            types: self.with_params(fn_node, &ctx.types),
            ..ctx.clone()
        }
    }

    fn visit_export<'t>(&mut self, node: Node<'t>, ctx: &Ctx<'t>) {
        let declaration = field(node, "declaration");
        if kids(node).iter().any(|c| c.kind() == "default") {
            self.out.exports.push("default".to_string());
        }
        if let Some(reexport) = self.reexport_of(node) {
            self.out.imports.push(reexport);
        }
        for clause in kids(node)
            .into_iter()
            .filter(|c| c.kind() == "export_clause")
        {
            for spec in named_kids(clause) {
                if let Some(name) = field(spec, "alias").or_else(|| field(spec, "name")) {
                    self.out.exports.push(self.text(name).to_string());
                }
            }
        }
        if let Some(decl) = declaration {
            let names = self.declared_names(decl);
            self.out.exports.extend(names);
            self.visit(
                decl,
                &Ctx {
                    wrapper: Some(node),
                    ..ctx.clone()
                },
            );
            return;
        }
        for child in kids(node) {
            self.visit(child, &ctx.without_wrapper());
        }
    }

    /// Names a declaration introduces: `class A` -> A; `const a = 1, b = 2` -> a, b.
    fn declared_names(&self, declaration: Node) -> Vec<String> {
        if matches!(
            declaration.kind(),
            "lexical_declaration" | "variable_declaration"
        ) {
            return named_kids(declaration)
                .into_iter()
                .filter(|c| c.kind() == "variable_declarator")
                .filter_map(|d| field(d, "name"))
                .filter(|n| n.kind() == "identifier")
                .map(|n| self.text(n).to_string())
                .collect();
        }
        self.field_text(declaration, "name")
            .map(|n| vec![n.to_string()])
            .unwrap_or_default()
    }

    fn visit_class<'t>(&mut self, node: Node<'t>, ctx: &Ctx<'t>) {
        let sym = self.add_symbol(node, "class", ctx, None, node, &[]);
        let (Some((_, name)), Some(body)) = (sym, field(node, "body")) else {
            return;
        };
        let mut containers = ctx.containers.clone();
        containers.push(name);
        let inner = Ctx {
            containers,
            from: None,
            wrapper: None,
            types: Rc::new(RefCell::new(self.member_types(body))),
            module: ctx.module.clone(),
        };
        for child in kids(body) {
            self.visit(child, &inner);
        }
    }

    /// `const f = () => {}` becomes a function symbol; every other declarator is read only for nested definitions.
    fn visit_declarators<'t>(&mut self, node: Node<'t>, ctx: &Ctx<'t>) {
        for decl in named_kids(node) {
            if decl.kind() != "variable_declarator" {
                continue;
            }
            let name = field(decl, "name");
            let value = field(decl, "value");
            if let (Some(name), Some(value)) = (name, value) {
                if name.kind() == "identifier" && is_function_value(value.kind()) {
                    let explicit = self.text(name);
                    if let Some((id, _)) =
                        self.add_symbol(node, "function", ctx, Some(explicit), value, &[])
                    {
                        let inner = self.body_ctx(&id, value, ctx);
                        self.visit(value, &inner);
                        continue;
                    }
                }
            }
            if let Some(value) = value {
                self.visit(value, &ctx.without_wrapper());
            }
        }
    }

    /// A method, or a class field holding an arrow function.
    fn visit_member<'t>(&mut self, node: Node<'t>, ctx: &Ctx<'t>) {
        let is_field = node.kind() == "public_field_definition";
        let value = if is_field {
            field(node, "value")
        } else {
            Some(node)
        };
        let Some(value) = value else { return };
        if is_field && !is_function_value(value.kind()) {
            return;
        }
        let name = self.field_text(node, "name");
        let kind = if name == Some("constructor") {
            "ctor"
        } else {
            "method"
        };
        let leading = decorators_before(node);
        if let Some((id, _)) = self.add_symbol(node, kind, ctx, name, value, &leading) {
            let inner = self.body_ctx(&id, value, ctx);
            self.visit_children(value, &inner);
        }
    }

    /// Adds a symbol and returns its id and name; None when it has no name.
    fn add_symbol<'t>(
        &mut self,
        node: Node<'t>,
        kind: &str,
        ctx: &Ctx<'t>,
        explicit_name: Option<&str>,
        body_holder: Node<'t>,
        leading: &[Node<'t>],
    ) -> Option<(String, String)> {
        let name = explicit_name
            .or_else(|| self.field_text(node, "name"))
            .unwrap_or("");
        if name.is_empty() {
            return None;
        }
        let outer = ctx.wrapper.unwrap_or(node);
        let container = (!ctx.containers.is_empty()).then(|| ctx.containers.join("."));
        let mut decorators: Vec<Node> = leading.to_vec();
        decorators.extend(child_decorators(outer));
        decorators.extend(child_decorators(node));
        let (attributes, attr_args) = self.decorators_of(&decorators);
        let id = format!(
            "{}#{}{}",
            self.file,
            container
                .as_ref()
                .map(|c| format!("{c}."))
                .unwrap_or_default(),
            name
        );
        self.out.symbols.push(Symbol {
            id: id.clone(),
            kind: kind.to_string(),
            name: name.to_string(),
            container,
            signature: self.signature_of(outer, body_holder),
            body: None,
            attributes,
            attr_args,
            feature: None,
            module: None,
            loc: Loc {
                file: self.file.to_string(),
                line: outer.start_position().row as u32 + 1,
                end_line: Some(outer.end_position().row as u32 + 1),
            },
        });
        Some((id, name.to_string()))
    }

    /// `@Controller("orders")` -> name `Controller`; first string argument per decorator.
    fn decorators_of(
        &self,
        decorators: &[Node],
    ) -> (Vec<String>, Option<BTreeMap<String, String>>) {
        let mut attributes = Vec::new();
        let mut args = BTreeMap::new();
        for d in decorators {
            let Some(expr) = named_kids(*d).into_iter().next() else {
                continue;
            };
            let is_call = expr.kind() == "call_expression";
            let callee = if is_call {
                field(expr, "function")
            } else {
                Some(expr)
            };
            let name = callee.map(|c| {
                if c.kind() == "member_expression" {
                    self.field_text(c, "property")
                } else {
                    Some(self.text(c))
                }
            });
            let Some(Some(name)) = name else { continue };
            attributes.push(name.to_string());
            if is_call {
                if let Some(first) = self.first_string_arg(expr) {
                    args.entry(name.to_string()).or_insert(first);
                }
            }
        }
        (attributes, (!args.is_empty()).then_some(args))
    }

    fn first_string_arg(&self, call: Node) -> Option<String> {
        let args = field(call, "arguments")?;
        let lit = named_kids(args)
            .into_iter()
            .find(|c| matches!(c.kind(), "string" | "template_string"))?;
        if lit.kind() == "template_string"
            && named_kids(lit)
                .iter()
                .any(|c| c.kind() == "template_substitution")
        {
            return None;
        }
        Some(unquote(self.text(lit)))
    }

    /// Declaration text after the decorators up to the body, collapsed to one line.
    fn signature_of(&self, outer: Node, body_holder: Node) -> String {
        let first = kids(outer)
            .into_iter()
            .find(|c| c.kind() != "decorator" && c.kind() != "comment");
        let start = first.map_or(outer.start_byte(), |f| f.start_byte());
        let end = match field(body_holder, "body") {
            Some(body) if body.start_byte() >= start => body.start_byte(),
            _ => outer.end_byte(),
        };
        collapse(&self.source[start..end])
    }

    fn import_of(&self, node: Node) -> TsImport {
        let spec = field(node, "source")
            .map(|s| unquote(self.text(s)))
            .unwrap_or_default();
        let mut imp = TsImport {
            file: self.file.to_string(),
            spec,
            ..TsImport::default()
        };
        let clause = named_kids(node)
            .into_iter()
            .find(|c| c.kind() == "import_clause");
        for part in clause.map(named_kids).unwrap_or_default() {
            match part.kind() {
                "identifier" => imp.default = Some(self.text(part).to_string()),
                "namespace_import" => imp.names.push("*".to_string()),
                "named_imports" => {
                    for s in named_kids(part) {
                        if let Some(name) = self.field_text(s, "name") {
                            imp.names.push(name.to_string());
                        }
                    }
                }
                _ => {}
            }
        }
        imp
    }

    fn record_call(&mut self, node: Node, ctx: &Ctx) {
        let Some(from) = &ctx.from else { return };
        let Some(callee) = self.callee_of(node) else {
            return;
        };
        let receiver = self.receiver_of(node);
        let receiver_type = receiver
            .as_ref()
            .and_then(|r| ctx.types.borrow().get(r).cloned());
        self.out.raw_calls.push(RawCall {
            from: from.clone(),
            callee,
            receiver,
            receiver_type,
            arg0_type: None,
            loc: self.loc_of(node),
        });
    }

    fn loc_of(&self, node: Node) -> Loc {
        Loc {
            file: self.file.to_string(),
            line: node.start_position().row as u32 + 1,
            end_line: None,
        }
    }

    /// `a.b.send(` -> `send`; `fetch(` -> `fetch`; `new A.B(` -> `A.B`.
    fn callee_of(&self, node: Node) -> Option<String> {
        if matches!(
            node.kind(),
            "jsx_opening_element" | "jsx_self_closing_element"
        ) {
            let tag = field(node, "name").filter(|n| n.kind() == "identifier")?;
            let name = self.text(tag);
            return name
                .starts_with(|c: char| c.is_ascii_uppercase())
                .then(|| name.to_string());
        }
        if node.kind() == "new_expression" {
            let ctor = field(node, "constructor")?;
            return matches!(ctor.kind(), "identifier" | "member_expression")
                .then(|| self.text(ctor).split_whitespace().collect::<String>());
        }
        let f = field(node, "function")?;
        match f.kind() {
            "identifier" => Some(self.text(f).to_string()),
            "member_expression" => self.field_text(f, "property").map(str::to_string),
            _ => None,
        }
    }

    /// `a.b.send(` -> `a.b`; `send(` and `new A(` have none.
    fn receiver_of(&self, node: Node) -> Option<String> {
        if node.kind() != "call_expression" {
            return None;
        }
        let f = field(node, "function").filter(|f| f.kind() == "member_expression")?;
        let object = field(f, "object")?;
        let text: String = self.text(object).split_whitespace().collect();
        Some(text.replace("?.", ".").chars().take(MAX_RECEIVER).collect())
    }

    /// The file's `<file>#<module>` symbol, made on the first module-level call.
    fn module_symbol(&mut self, node: Node, ctx: &Ctx) -> String {
        if let Some(id) = ctx.module.borrow().clone() {
            return id;
        }
        let mut root = node;
        while let Some(parent) = root.parent() {
            root = parent;
        }
        let id = format!("{}#{MODULE}", self.file);
        self.out.symbols.push(Symbol {
            id: id.clone(),
            kind: "function".to_string(),
            name: MODULE.to_string(),
            container: None,
            signature: format!("function {MODULE}"),
            body: None,
            attributes: Vec::new(),
            attr_args: None,
            feature: None,
            module: None,
            loc: Loc {
                file: self.file.to_string(),
                line: 1,
                end_line: Some(root.end_position().row as u32 + 1),
            },
        });
        *ctx.module.borrow_mut() = Some(id.clone());
        id
    }

    /// `router.get("/x", (req, res) => {...})` at module level: each inline handler becomes the symbol
    /// `<file>#<module>.get /x:<line>` and its calls are its own. False when `node` is no such call.
    fn visit_route_call<'t>(&mut self, node: Node<'t>, ctx: &Ctx<'t>) -> bool {
        let f = field(node, "function");
        let verb = f
            .filter(|f| f.kind() == "member_expression")
            .and_then(|f| self.field_text(f, "property"));
        let args = field(node, "arguments");
        let path = self.first_string_arg(node);
        let (Some(verb), Some(args), Some(path)) = (verb, args, path) else {
            return false;
        };
        if !ROUTE_VERBS.contains(&verb) {
            return false;
        }
        let args = named_kids(args);
        if !args.iter().any(|a| is_function_value(a.kind())) {
            return false;
        }
        if let Some(f) = f {
            self.visit(f, ctx);
        }
        for arg in args {
            if !is_function_value(arg.kind()) {
                self.visit(arg, ctx);
                continue;
            }
            let line = arg.start_position().row as u32 + 1;
            let name = format!("{verb} {path}:{line}");
            let id = format!("{}#{MODULE}.{name}", self.file);
            self.out.symbols.push(Symbol {
                id: id.clone(),
                kind: "function".to_string(),
                name,
                container: Some(MODULE.to_string()),
                signature: self.signature_of(arg, arg),
                body: None,
                attributes: Vec::new(),
                attr_args: None,
                feature: None,
                module: None,
                loc: Loc {
                    file: self.file.to_string(),
                    line,
                    end_line: Some(arg.end_position().row as u32 + 1),
                },
            });
            let inner = Ctx {
                from: Some(id),
                types: self.with_params(arg, &ctx.types),
                ..ctx.clone()
            };
            self.visit_children(arg, &inner);
        }
        true
    }

    /// `const s: Store = ...` or `const h = new Helper()` inside a body: remember the local's type.
    fn note_local_type(&self, decl: Node, ctx: &Ctx) {
        let Some(name) = field(decl, "name").filter(|n| n.kind() == "identifier") else {
            return;
        };
        let value = field(decl, "value");
        let ty = self.type_name(field(decl, "type")).or_else(|| {
            value
                .filter(|v| v.kind() == "new_expression")
                .and_then(|v| self.field_text(v, "constructor"))
                .map(str::to_string)
        });
        if let Some(ty) = ty {
            ctx.types
                .borrow_mut()
                .insert(self.text(name).to_string(), ty);
        }
    }

    /// The receiver types inside a function: the outer ones plus its typed parameters.
    fn with_params(&self, fn_node: Node, outer: &Types) -> Types {
        let mut types = outer.borrow().clone();
        for p in field(fn_node, "parameters")
            .map(named_kids)
            .unwrap_or_default()
        {
            let name = field(p, "pattern").filter(|n| n.kind() == "identifier");
            if let (Some(name), Some(ty)) = (name, self.type_name(field(p, "type"))) {
                types.insert(self.text(name).to_string(), ty);
            }
        }
        Rc::new(RefCell::new(types))
    }

    /// The class of `new X()`, when the value is one.
    fn constructed(&self, value: Option<Node>) -> Option<String> {
        value
            .filter(|v| v.kind() == "new_expression")
            .and_then(|v| self.field_text(v, "constructor"))
            .map(str::to_string)
    }

    /// `this.x = new X()` statements in a constructor body.
    fn constructor_assignments(&self, body: Node, types: &mut HashMap<String, String>) {
        for st in named_kids(body)
            .into_iter()
            .filter(|n| n.kind() == "expression_statement")
        {
            let Some(a) = st
                .named_child(0)
                .filter(|a| a.kind() == "assignment_expression")
            else {
                continue;
            };
            let left = field(a, "left").filter(|l| l.kind() == "member_expression");
            let this_prop = left
                .filter(|l| field(*l, "object").is_some_and(|o| o.kind() == "this"))
                .and_then(|l| self.field_text(l, "property"));
            if let (Some(prop), Some(ty)) = (this_prop, self.constructed(field(a, "right"))) {
                types.entry(format!("this.{prop}")).or_insert(ty);
            }
        }
    }

    /// `this.x` types of a class: typed fields, fields set to `new X()`, constructor parameter properties and
    /// `this.x = new X()` in the constructor.
    fn member_types(&self, body: Node) -> HashMap<String, String> {
        let mut types = HashMap::new();
        for member in named_kids(body) {
            if member.kind() == "public_field_definition" {
                let ty = self
                    .type_name(field(member, "type"))
                    .or_else(|| self.constructed(field(member, "value")));
                if let (Some(name), Some(ty)) = (self.field_text(member, "name"), ty) {
                    types.insert(format!("this.{name}"), ty);
                }
            }
            if member.kind() == "method_definition"
                && self.field_text(member, "name") == Some("constructor")
            {
                if let Some(b) = field(member, "body") {
                    self.constructor_assignments(b, &mut types);
                }
                for p in field(member, "parameters")
                    .map(named_kids)
                    .unwrap_or_default()
                {
                    let is_property = kids(p).iter().any(|c| {
                        c.kind() == "accessibility_modifier" || self.text(*c) == "readonly"
                    });
                    if !is_property {
                        continue;
                    }
                    let name = field(p, "pattern").filter(|n| n.kind() == "identifier");
                    if let (Some(name), Some(ty)) = (name, self.type_name(field(p, "type"))) {
                        types.insert(format!("this.{}", self.text(name)), ty);
                    }
                }
            }
        }
        types
    }

    /// `: Box<Item>` -> `Box`; unions, literals and object types have no single name.
    fn type_name(&self, annotation: Option<Node>) -> Option<String> {
        let a = annotation?;
        let t = if a.kind() == "type_annotation" {
            named_kids(a).into_iter().next()?
        } else {
            a
        };
        match t.kind() {
            "type_identifier" | "nested_type_identifier" => Some(self.text(t).to_string()),
            "generic_type" => self.field_text(t, "name").map(str::to_string),
            _ => None,
        }
    }

    /// `export { a, b as c } from "./x"` -> names a, b; `export * from "./y"` -> `*`.
    fn reexport_of(&self, node: Node) -> Option<TsImport> {
        let source = field(node, "source")?;
        let mut imp = TsImport {
            file: self.file.to_string(),
            spec: unquote(self.text(source)),
            ..TsImport::default()
        };
        let clause = kids(node).into_iter().find(|c| c.kind() == "export_clause");
        if clause.is_none() {
            imp.names.push("*".to_string());
        }
        for spec in clause.map(named_kids).unwrap_or_default() {
            let Some(name) = self.field_text(spec, "name") else {
                continue;
            };
            imp.names.push(name.to_string());
            if let Some(alias) = self.field_text(spec, "alias") {
                imp.aliases
                    .get_or_insert_with(BTreeMap::new)
                    .insert(alias.to_string(), name.to_string());
            }
        }
        Some(imp)
    }
}

fn child_decorators(node: Node) -> Vec<Node> {
    kids(node)
        .into_iter()
        .filter(|c| c.kind() == "decorator")
        .collect()
}

/// Decorators written just before a class member are siblings of the member in the class body.
fn decorators_before(node: Node) -> Vec<Node> {
    let mut found = Vec::new();
    let mut prev = node.prev_sibling();
    while let Some(p) = prev.filter(|p| p.kind() == "decorator") {
        found.insert(0, p);
        prev = p.prev_sibling();
    }
    found
}
