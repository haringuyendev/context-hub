//! C# facts (symbols, attributes, signatures, bodies, raw calls) from one tree-sitter parse.
//! Port of engine/csharp.ts; the generic extractor in tags.rs does not carry these details.

use ctxhub_core::format::{Loc, Symbol, Warning};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use tree_sitter::{Node, Parser};

const MAX_BYTES: usize = 512 * 1024;
const MAX_RECEIVER: usize = 120;

/// Where a declaration's one-line signature stops.
const SIGNATURE_END: [&str; 8] = [
    "block",
    "arrow_expression_clause",
    "declaration_list",
    "enum_member_declaration_list",
    "accessor_list",
    "=",
    ";",
    "{",
];

/// A call seen in a method body, before it is linked to a symbol.
/// `receiver`: text before the last `.` of the callee; `receiver_type`: its declared type when the file shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawCall {
    pub from: String,
    pub callee: String,
    pub receiver: Option<String>,
    pub receiver_type: Option<String>,
    /// Type of a first argument written `new T(..)`.
    pub arg0_type: Option<String>,
    pub loc: Loc,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CsFile {
    pub symbols: Vec<Symbol>,
    pub raw_calls: Vec<RawCall>,
    pub usings: Vec<String>,
    pub namespace: Option<String>,
    /// `too_large` or `parse_error`; the file then has no symbols.
    pub warning: Option<Warning>,
}

fn type_kind(node_type: &str) -> Option<&'static str> {
    match node_type {
        "class_declaration" | "record_declaration" | "struct_declaration" | "enum_declaration" => {
            Some("class")
        }
        "interface_declaration" => Some("interface"),
        _ => None,
    }
}

fn member_kind(node_type: &str) -> Option<&'static str> {
    match node_type {
        "method_declaration" => Some("method"),
        "constructor_declaration" => Some("ctor"),
        _ => None,
    }
}

/// Symbols (types, methods, ctors, properties) and unresolved calls of one C# file.
pub fn parse_csharp(path: &str, src: &str) -> CsFile {
    let skip = |reason: &str| CsFile {
        warning: Some(Warning {
            file: path.to_string(),
            reason: reason.to_string(),
        }),
        ..CsFile::default()
    };
    if src.len() > MAX_BYTES {
        return skip("too_large");
    }
    let mut parser = Parser::new();
    if parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .is_err()
    {
        return skip("parse_error");
    }
    let Some(tree) = parser.parse(src, None) else {
        return skip("parse_error");
    };
    if tree.root_node().has_error() {
        return skip("parse_error");
    }
    let mut w = Walker {
        path,
        src,
        out: CsFile::default(),
    };
    let mut types = HashMap::new();
    w.visit_children(tree.root_node(), &[], None, &mut types);
    w.out
}

struct Walker<'a> {
    path: &'a str,
    src: &'a str,
    out: CsFile,
}

fn text<'a>(node: Node, src: &'a str) -> &'a str {
    &src[node.start_byte()..node.end_byte()]
}

fn children(node: Node) -> impl Iterator<Item = Node> {
    (0..node.child_count()).filter_map(move |i| node.child(i))
}

fn named_children(node: Node) -> impl Iterator<Item = Node> {
    (0..node.named_child_count()).filter_map(move |i| node.named_child(i))
}

impl<'a> Walker<'a> {
    fn visit_children(
        &mut self,
        node: Node,
        containers: &[String],
        from: Option<&str>,
        types: &mut HashMap<String, String>,
    ) {
        for child in children(node) {
            self.visit(child, containers, from, types);
        }
    }

    fn visit(
        &mut self,
        node: Node,
        containers: &[String],
        from: Option<&str>,
        types: &mut HashMap<String, String>,
    ) {
        let kind = node.kind();
        if let Some(tk) = type_kind(kind) {
            let sym = self.add_symbol(node, tk, containers);
            let mut inner = containers.to_vec();
            inner.push(sym.name);
            let mut member_types = member_types(node, self.src);
            self.visit_children(node, &inner, None, &mut member_types);
            return;
        }
        if let Some(mk) = member_kind(kind) {
            let sym = self.add_symbol(node, mk, containers);
            if let Some(body) = node.child_by_field_name("body") {
                let at = self.out.symbols.len() - 1;
                self.out.symbols[at].body = Some(text(body, self.src).to_string());
            }
            let mut scoped = with_params(node, types, self.src);
            self.visit_children(node, containers, Some(&sym.id), &mut scoped);
            return;
        }
        if kind == "property_declaration" {
            self.add_symbol(node, "property", containers); // accessor calls are not recorded
            return;
        }
        if kind == "using_directive" {
            self.add_using(node);
        } else if (kind == "namespace_declaration" || kind == "file_scoped_namespace_declaration")
            && self.out.namespace.is_none()
        {
            self.out.namespace = node
                .child_by_field_name("name")
                .map(|n| text(n, self.src).to_string());
        }
        if let Some(from) = from {
            if let Some(callee) = callee_of(node, self.src) {
                let call = RawCall {
                    from: from.to_string(),
                    callee,
                    receiver: None,
                    receiver_type: None,
                    arg0_type: None,
                    loc: Loc {
                        file: self.path.to_string(),
                        line: node.start_position().row as u32 + 1,
                        end_line: None,
                    },
                };
                let call = with_receiver(call, node, types, self.src);
                self.out.raw_calls.push(call);
            }
            if kind == "variable_declaration" {
                note_declared(node, types, "", self.src);
            }
        }
        self.visit_children(node, containers, from, types);
    }

    /// `using A.B;` -> `A.B`; `using static X;` -> `X`; aliases (`using A = B.C;`) -> `B.C`.
    fn add_using(&mut self, node: Node) {
        if let Some(t) = named_children(node).last() {
            let name = text(t, self.src).split_whitespace().collect::<String>();
            if !name.is_empty() && !self.out.usings.contains(&name) {
                self.out.usings.push(name);
            }
        }
    }

    fn add_symbol(&mut self, node: Node, kind: &str, containers: &[String]) -> Symbol {
        let name = node
            .child_by_field_name("name")
            .map(|n| text(n, self.src))
            .unwrap_or("")
            .to_string();
        let container = if containers.is_empty() {
            None
        } else {
            Some(containers.join("."))
        };
        let (attributes, attr_args) = attributes_of(node, self.src);
        let sym = Symbol {
            id: format!(
                "{}#{}{}",
                self.path,
                container
                    .as_ref()
                    .map(|c| format!("{c}."))
                    .unwrap_or_default(),
                name
            ),
            kind: kind.to_string(),
            name,
            container,
            signature: signature_of(node, self.src),
            body: None,
            attributes,
            attr_args,
            feature: None,
            module: None,
            loc: Loc {
                file: self.path.to_string(),
                line: node.start_position().row as u32 + 1,
                end_line: Some(node.end_position().row as u32 + 1),
            },
        };
        self.out.symbols.push(sym.clone());
        sym
    }
}

/// `[Route("x")] [ApiController]` -> names `Route`, `ApiController`; first string argument per attribute.
fn attributes_of(node: Node, src: &str) -> (Vec<String>, Option<BTreeMap<String, String>>) {
    let mut attributes = Vec::new();
    let mut args = BTreeMap::new();
    for list in children(node).filter(|c| c.kind() == "attribute_list") {
        for attr in named_children(list).filter(|c| c.kind() == "attribute") {
            let name = attr
                .child_by_field_name("name")
                .map(|n| text(n, src))
                .unwrap_or("")
                .to_string();
            attributes.push(name.clone());
            if let Some(first) = first_string_arg(attr, src) {
                args.entry(name).or_insert(first);
            }
        }
    }
    (attributes, if args.is_empty() { None } else { Some(args) })
}

fn first_string_arg(attr: Node, src: &str) -> Option<String> {
    let arg_list = named_children(attr).find(|c| c.kind() == "attribute_argument_list")?;
    for arg in named_children(arg_list) {
        let Some(lit) = named_children(arg)
            .find(|c| c.kind() == "string_literal" || c.kind() == "verbatim_string_literal")
        else {
            continue;
        };
        if lit.kind() == "verbatim_string_literal" {
            let t = text(lit, src);
            return Some(
                t.get(2..t.len().saturating_sub(1))
                    .unwrap_or("")
                    .replace("\"\"", "\""),
            );
        }
        return Some(named_children(lit).map(|c| text(c, src)).collect());
    }
    None
}

/// Declaration text after the attributes up to the body, collapsed to one line.
fn signature_of(node: Node, src: &str) -> String {
    let head = head_of(node, src);
    if node.kind() != "property_declaration" {
        return head;
    }
    // Property: head plus accessors; accessor bodies, initializer and `=> expr` are dropped.
    let accessors: Vec<String> = node
        .child_by_field_name("accessors")
        .map(|l| {
            named_children(l)
                .filter(|c| c.kind() == "accessor_declaration")
                .map(|a| format!("{};", head_of(a, src)))
                .collect()
        })
        .unwrap_or_default();
    format!(
        "{head} {{ {} }}",
        if accessors.is_empty() {
            "get;".to_string()
        } else {
            accessors.join(" ")
        }
    )
}

fn head_of(node: Node, src: &str) -> String {
    let parts: Vec<Node> = children(node)
        .filter(|c| c.kind() != "attribute_list" && c.kind() != "comment")
        .collect();
    let start = parts.first().map_or(node.start_byte(), |p| p.start_byte());
    let end = parts
        .iter()
        .find(|c| SIGNATURE_END.contains(&c.kind()))
        .map_or(node.end_byte(), |c| c.start_byte());
    src[start..end.max(start)]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `a.b.Send(` -> `Send`; `Foo<T>(` -> `Foo`; `new A.B<T>(` -> `A.B`.
fn callee_of(node: Node, src: &str) -> Option<String> {
    if node.kind() == "object_creation_expression" {
        return node
            .child_by_field_name("type")
            .map(|t| strip_type_args(text(t, src)));
    }
    if node.kind() != "invocation_expression" {
        return None;
    }
    let f = node.child_by_field_name("function")?;
    let target = match f.kind() {
        "identifier" | "generic_name" => Some(f),
        "conditional_access_expression" => named_children(f)
            .find(|c| c.kind() == "member_binding_expression")
            .and_then(|b| b.child_by_field_name("name")),
        _ => f.child_by_field_name("name"),
    };
    target.map(|t| strip_type_args(text(t, src)))
}

fn strip_type_args(t: &str) -> String {
    let mut out = String::new();
    let mut depth = 0i32;
    for ch in t.chars() {
        match ch {
            '<' => depth += 1,
            '>' => depth -= 1,
            c if depth == 0 && !c.is_whitespace() => out.push(c),
            _ => {}
        }
    }
    out
}

fn with_receiver(
    mut call: RawCall,
    node: Node,
    types: &HashMap<String, String>,
    src: &str,
) -> RawCall {
    if node.kind() != "invocation_expression" {
        return call;
    }
    let created = node
        .child_by_field_name("arguments")
        .and_then(|a| named_children(a).next())
        .and_then(|arg| named_children(arg).find(|c| c.kind() == "object_creation_expression"))
        .and_then(|c| c.child_by_field_name("type"));
    if let Some(t) = created {
        call.arg0_type = Some(strip_type_args(text(t, src)));
    }
    let Some(f) = node.child_by_field_name("function") else {
        return call;
    };
    if f.kind() != "member_access_expression" && f.kind() != "conditional_access_expression" {
        return call;
    }
    let target = if f.kind() == "conditional_access_expression" {
        named_children(f).find(|c| c.kind() == "member_binding_expression")
    } else {
        f.child_by_field_name("name")
    };
    let raw = match target {
        Some(t) => &src[f.start_byte()..t.start_byte()],
        None => text(f, src),
    };
    let compact: String = raw
        .split_whitespace()
        .collect::<String>()
        .replace("?.", ".");
    let receiver = compact.trim_end_matches(['.', '?']);
    if receiver.is_empty() {
        return call;
    }
    let ty = types.get(receiver).or_else(|| {
        if receiver.starts_with("this.") {
            None
        } else {
            types.get(&format!("this.{receiver}"))
        }
    });
    call.receiver = Some(receiver.chars().take(MAX_RECEIVER).collect());
    call.receiver_type = ty.cloned();
    call
}

/// `Store s = ...` / `var h = new Helper()` / `IRepo _repo;`: remember each variable's type.
fn note_declared(decl: Node, types: &mut HashMap<String, String>, prefix: &str, src: &str) {
    let declared = decl.child_by_field_name("type");
    for v in named_children(decl).filter(|c| c.kind() == "variable_declarator") {
        let Some(name) = v.child_by_field_name("name") else {
            continue;
        };
        let created = named_children(v)
            .find(|c| c.kind() == "object_creation_expression")
            .and_then(|c| c.child_by_field_name("type"));
        let ty = match declared {
            Some(d) if d.kind() == "implicit_type" => created.map(|c| type_text(c, src)),
            Some(d) => Some(type_text(d, src)),
            None => None,
        };
        if let Some(ty) = ty {
            types.insert(format!("{prefix}{}", text(name, src)), ty);
        }
    }
}

/// Fields and properties of a type, as `this.x` receivers (bare `x` is looked up as `this.x` too).
fn member_types(type_node: Node, src: &str) -> HashMap<String, String> {
    let mut types = HashMap::new();
    let Some(body) = type_node.child_by_field_name("body") else {
        return types;
    };
    for member in named_children(body) {
        if member.kind() == "field_declaration" {
            if let Some(decl) = named_children(member).find(|c| c.kind() == "variable_declaration")
            {
                note_declared(decl, &mut types, "this.", src);
            }
        } else if member.kind() == "property_declaration" {
            if let (Some(name), Some(ty)) = (
                member.child_by_field_name("name"),
                member.child_by_field_name("type"),
            ) {
                types.insert(format!("this.{}", text(name, src)), type_text(ty, src));
            }
        }
    }
    types
}

fn with_params(
    member: Node,
    outer: &HashMap<String, String>,
    src: &str,
) -> HashMap<String, String> {
    let mut types = outer.clone();
    if let Some(params) = member.child_by_field_name("parameters") {
        for p in named_children(params).filter(|c| c.kind() == "parameter") {
            if let (Some(name), Some(ty)) =
                (p.child_by_field_name("name"), p.child_by_field_name("type"))
            {
                types.insert(text(name, src).to_string(), type_text(ty, src));
            }
        }
    }
    types
}

/// `List<Item>` -> `List`; `Repo?` -> `Repo`.
fn type_text(ty: Node, src: &str) -> String {
    strip_type_args(text(ty, src))
        .trim_end_matches(['?', '[', ']'])
        .to_string()
}
