//! The declared type of the names a call goes through, for every language the generic parser reads.
//!
//! One walk of the syntax tree finds names with a type: fields, parameters and locals with a written type
//! (`private OrderStore store`, `s *OrderStore`, `store: OrderStore`, `OrderStore $store`) and names bound to a
//! constructed value (`new X()`, `X()`, `X.new`, `X::new()`, `&X{}`, `NewX()`). The walk reads tree-sitter field
//! names (`type`, `name`, `declarator`, `pattern`, `left`, `value`) that most grammars share, so it needs no
//! per-language query. A name declared inside a function is local to it; one declared in a type body, or set on
//! `this`/`self`/`@` inside a method, is a field of that type. A name given two different types in one scope has none.

use std::collections::BTreeMap;
use tree_sitter::Node;

/// Where a binding lives, before the walk knows the functions and types of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// A plain name at this byte offset: local of the innermost function there, else a field of the innermost type.
    At(usize),
    /// `this.x`, `self.x`, `@x`, `$this->x` set at this byte offset: a field of the type the method belongs to.
    SelfField(usize),
}

/// The type a binding gets: a written or constructed type name, or the type of another local (`self.x = x`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeSrc {
    Named(String),
    Local(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawBinding {
    pub place: Place,
    pub name: String,
    pub ty: TypeSrc,
}

/// Kinds of node that may declare a name: declarations, parameters, properties, assignments.
fn may_declare(kind: &str) -> bool {
    const YES: &[&str] = &[
        "declaration",
        "parameter",
        "property",
        "variable",
        "var_spec",
        "val_definition",
        "var_definition",
        "assignment",
    ];
    const NO: &[&str] = &[
        "function",
        "method",
        "class",
        "struct",
        "interface",
        "trait",
        "enum",
        "type_",
        "import",
        "package",
        "namespace",
        "impl",
        "module",
        "protocol",
        "object_declaration",
        "parameters",
        "parameter_list",
        "variable_name",
        "constructor_declaration",
        "init_declaration",
        "use_declaration",
        "operator",
    ];
    // `class_parameter` (Kotlin, Scala) is a parameter, `type_parameter` a generic one
    (kind.ends_with("parameter") && !kind.contains("type_parameter"))
        || (YES.iter().any(|y| kind.contains(y)) && !NO.iter().any(|n| kind.contains(n)))
}

fn is_ident(kind: &str) -> bool {
    kind.ends_with("identifier") || kind == "constant" || kind == "name"
}

fn text<'a>(n: Node, src: &'a [u8]) -> &'a str {
    n.utf8_text(src).unwrap_or("")
}

fn named_children(n: Node) -> Vec<Node> {
    let mut c = n.walk();
    n.named_children(&mut c).collect()
}

fn fields<'t>(n: Node<'t>, name: &str) -> Vec<Node<'t>> {
    let mut c = n.walk();
    n.children_by_field_name(name, &mut c).collect()
}

/// A plain identifier: letters, digits, `_`, not starting with a digit.
fn plain(s: &str) -> bool {
    let mut cs = s.chars();
    cs.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && cs.all(|c| c.is_alphanumeric() || c == '_')
}

/// The base name of a written type: `*OrderStore`, `&mut Repo`, `List<Item>` -> `List`, `pkg.Store` -> `pkg.Store`,
/// `a::b::Repo` -> `a.b.Repo`, `App\Repo` -> `App.Repo`, `Repo?` -> `Repo`. None for placeholders (`var`, `auto`) and anything that is no name.
pub fn base_type(raw: &str) -> Option<String> {
    let s = raw.trim().trim_start_matches(':').trim();
    let s = s.trim_start_matches(['*', '&', '?', '^']).trim();
    let s = s.strip_prefix("mut ").unwrap_or(s);
    let s = s
        .strip_prefix("const ")
        .unwrap_or(s)
        .trim()
        .trim_start_matches(['*', '&']);
    let end = s
        .find(['<', '[', '(', '{', ' ', '\n', '|'])
        .unwrap_or(s.len());
    let s = s[..end].trim_end_matches(['*', '&', '?', '!']);
    let last = s.rsplit(['.', '\\', ':']).next().unwrap_or(s);
    let placeholder = matches!(
        last,
        "var" | "val" | "let" | "auto" | "dynamic" | "Self" | "self" | "any" | "object"
    );
    if !plain(last) || placeholder {
        return None;
    }
    // the package or module it was written with stays in front (`billing.Service`): the resolver picks the type
    // of that package and never a same-named one beside the caller
    let segs: Vec<&str> = s
        .split(['.', '\\', ':'])
        .filter(|p| !p.is_empty() && !matches!(*p, "crate" | "self" | "super"))
        .collect();
    Some(if segs.len() > 1 && segs.iter().all(|p| plain(p)) {
        segs.join(".")
    } else {
        last.to_string()
    })
}

/// `this.x`, `self.x`, `@x`, `$this->x` -> `x` with true; a plain name -> it with false; else None.
fn target_name(n: Node, src: &[u8]) -> Option<(String, bool)> {
    let t = normalize_receiver(text(n, src))?;
    let segs: Vec<&str> = t.split('.').collect();
    match segs.as_slice() {
        [one] if plain(one) && !is_self(one) => Some((one.to_string(), false)),
        [me, field] if is_self(me) && plain(field) => Some((field.to_string(), true)),
        _ => None,
    }
}

pub fn is_self(s: &str) -> bool {
    matches!(s, "this" | "self")
}

/// A receiver as dotted names: `$this->repo` -> `this.repo`, `@store` -> `this.store`, `a::b` -> `a.b`,
/// `(*s).x` stays as is (None when anything is left that is no name).
pub fn normalize_receiver(raw: &str) -> Option<String> {
    let s = raw
        .trim()
        .replace("->", ".")
        .replace("::", ".")
        .replace("?.", ".")
        .replace("!!", "");
    let s = if let Some(rest) = s.strip_prefix('@').filter(|r| !r.starts_with('@')) {
        format!("this.{rest}")
    } else {
        s
    };
    let out: Vec<&str> = s
        .split('.')
        .map(|seg| seg.trim().trim_start_matches('$'))
        .collect();
    out.iter().all(|seg| plain(seg)).then(|| out.join("."))
}

/// The value bound in a declaration or assignment.
fn value_of<'t>(n: Node<'t>) -> Option<Node<'t>> {
    for f in ["value", "right", "result", "default_value"] {
        if let Some(v) = n.child_by_field_name(f) {
            // Go `x := a` keeps its values in an expression list
            return Some(if v.kind() == "expression_list" {
                v.named_child(0)?
            } else {
                v
            });
        }
    }
    // Kotlin `val x = X()`: the value is the child after the variable
    let kids = named_children(n);
    let at = kids
        .iter()
        .position(|k| k.kind() == "variable_declaration")?;
    kids.get(at + 1).copied()
}

/// The type a value is constructed as: `new X()`, `X()`, `X.new`, `X::new()`, `&X{}`, `NewX()`; or the local it copies.
fn value_type(v: Node, src: &[u8]) -> Option<TypeSrc> {
    let kind = v.kind();
    let named = |s: &str| base_type(s).map(TypeSrc::Named);
    if kind.contains("creation") || kind == "new_expression" || kind == "instance_expression" {
        let ty = v
            .child_by_field_name("type")
            .or_else(|| v.child_by_field_name("constructor"))
            .or_else(|| {
                named_children(v)
                    .into_iter()
                    .find(|c| is_ident(c.kind()) || c.kind().contains("type"))
            })?;
        return named(text(ty, src));
    }
    if kind == "unary_expression" {
        return value_type(v.child_by_field_name("operand")?, src);
    }
    if kind == "composite_literal" {
        return named(text(v.child_by_field_name("type")?, src));
    }
    if kind == "call" || kind == "call_expression" {
        // Ruby `X.new`
        if let (Some(r), Some(m)) = (
            v.child_by_field_name("receiver"),
            v.child_by_field_name("method"),
        ) {
            return (text(m, src) == "new" && r.kind() == "constant")
                .then(|| named(text(r, src)))
                .flatten();
        }
        let f = v
            .child_by_field_name("function")
            .or_else(|| v.named_child(0))?;
        let f_text = text(f, src);
        if f.kind() == "scoped_identifier" {
            // Rust `X::new()`, `X::with_capacity()`: a constructor-like function on a type
            let name = f.child_by_field_name("name").map(|n| text(n, src))?;
            let path = f.child_by_field_name("path").map(|p| text(p, src))?;
            return (name == "new" || name.starts_with("new_") || name == "default")
                .then(|| named(path))
                .flatten();
        }
        if !is_ident(f.kind()) {
            return None;
        }
        // Go `NewOrderStore()`
        if let Some(rest) = f_text
            .strip_prefix("New")
            .filter(|r| r.starts_with(char::is_uppercase))
        {
            return named(rest);
        }
        return f_text
            .starts_with(char::is_uppercase)
            .then(|| named(f_text))
            .flatten();
    }
    if is_ident(kind) && plain(text(v, src)) {
        return Some(TypeSrc::Local(text(v, src).to_string()));
    }
    None
}

/// The written type of a declaration: its `type` field, else a type child (Kotlin and Swift keep no field).
fn written_type(n: Node, src: &[u8]) -> Option<String> {
    if let Some(t) = n.child_by_field_name("type") {
        return base_type(text(t, src));
    }
    let typed = |c: &Node| matches!(c.kind(), "user_type" | "type_annotation" | "nullable_type");
    let kids = named_children(n);
    if let Some(t) = kids.iter().find(|c| typed(c)) {
        return base_type(text(*t, src));
    }
    // Swift parameters name the type with a second `name` field; Kotlin keeps it inside the variable
    for c in fields(n, "name").into_iter().chain(
        kids.iter()
            .copied()
            .filter(|c| c.kind() == "variable_declaration"),
    ) {
        if let Some(t) = named_children(c)
            .into_iter()
            .find(typed)
            .or_else(|| typed(&c).then_some(c))
        {
            return base_type(text(t, src));
        }
    }
    None
}

/// The innermost name of a C-style declarator (`*repo`, `&s`, `x = new T()`), skipping function declarators.
fn declarator_name<'t>(d: Node<'t>) -> Option<Node<'t>> {
    if d.kind() == "function_declarator" {
        return None;
    }
    if is_ident(d.kind()) {
        return Some(d);
    }
    if let Some(n) = d.child_by_field_name("name").filter(|n| is_ident(n.kind())) {
        return Some(n);
    }
    let inner = d
        .child_by_field_name("declarator")
        .or_else(|| d.named_child(0))?;
    declarator_name(inner)
}

/// The names a declaration binds, each with whether it is set on `this`/`self`, and the node of each name's value.
fn declared<'t>(n: Node<'t>, src: &[u8]) -> Vec<((String, bool), Option<Node<'t>>)> {
    let mut out = Vec::new();
    let own_value = value_of(n);
    let names = fields(n, "name");
    let declarators = fields(n, "declarator");
    if !declarators.is_empty() {
        for d in declarators {
            let value = d.child_by_field_name("value").or(own_value);
            if let Some(name) = declarator_name(d) {
                out.push(((text(name, src).to_string(), false), value));
            }
        }
    } else if !names.is_empty() {
        for name in names {
            // Swift: the binding sits in a pattern; PHP: in a variable name; a second Swift `name` is the type
            let name = if name.kind() == "pattern" {
                name.child_by_field_name("bound_identifier").unwrap_or(name)
            } else {
                name
            };
            if name.kind() == "user_type" {
                continue;
            }
            if let Some(t) = target_name(name, src) {
                out.push((t, own_value));
            }
        }
    } else if let Some(lhs) = ["pattern", "left", "target"]
        .iter()
        .find_map(|f| n.child_by_field_name(f))
    {
        let lhs = if lhs.kind() == "expression_list" {
            lhs.named_child(0).unwrap_or(lhs)
        } else {
            lhs
        };
        if let Some(t) = target_name(lhs, src) {
            out.push((t, own_value));
        }
    } else {
        let kids = named_children(n);
        // PHP `private Repo $repo;`
        for el in kids.iter().filter(|c| c.kind() == "property_element") {
            if let Some(t) = el
                .child_by_field_name("name")
                .and_then(|x| target_name(x, src))
            {
                out.push((t, el.child_by_field_name("default_value").or(own_value)));
            }
        }
        if out.is_empty() {
            // Kotlin `val x = ...` and `x: T` parameters, Python `x: T` parameters
            let holder = kids
                .iter()
                .find(|c| c.kind() == "variable_declaration")
                .copied()
                .unwrap_or(n);
            if let Some(id) = named_children(holder)
                .into_iter()
                .find(|c| is_ident(c.kind()))
            {
                out.push(((text(id, src).to_string(), false), own_value));
            }
        }
    }
    out
}

/// Every binding with a type in the tree under `root`.
pub fn collect(root: Node, src: &[u8]) -> Vec<RawBinding> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        stack.extend(named_children(n));
        if !may_declare(n.kind()) {
            continue;
        }
        let written = written_type(n, src);
        // PHP constructor promotion (`private Repo $repo` in `__construct`) declares a field
        let promoted = n.kind() == "property_promotion_parameter";
        for ((name, on_self), value) in declared(n, src) {
            let ty = match &written {
                Some(t) => TypeSrc::Named(t.clone()),
                None => match value.and_then(|v| value_type(v, src)) {
                    Some(t) => t,
                    None => continue,
                },
            };
            let at = n.start_byte();
            let place = if on_self || promoted {
                Place::SelfField(at)
            } else {
                Place::At(at)
            };
            out.push(RawBinding { place, name, ty });
        }
    }
    out.sort_by_key(|b| match b.place {
        Place::At(at) | Place::SelfField(at) => at,
    });
    out
}

/// Names to types in one scope; a name given two different types keeps none.
#[derive(Debug, Default, Clone)]
pub struct Scope(BTreeMap<String, Option<String>>);

impl Scope {
    pub fn add(&mut self, name: &str, ty: &str) {
        self.0
            .entry(name.to_string())
            .and_modify(|t| {
                if t.as_deref() != Some(ty) {
                    *t = None;
                }
            })
            .or_insert_with(|| Some(ty.to_string()));
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).and_then(|t| t.as_deref())
    }

    pub fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0
            .iter()
            .filter_map(|(k, v)| v.as_deref().map(|v| (k.as_str(), v)))
    }
}
