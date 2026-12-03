//! Generic fact extraction from a tree-sitter parse, driven by each language's `tags.scm`.
//!
//! Capture convention: `@definition.<kind>` (whole node) with `@name`; `@reference.call` with `@name`
//! and optional `@receiver`; `@reference.<other>` with `@name`; `@import` (module) with optional
//! `@import.name` (imported names). A definition may name its container with `@container` (a Go receiver type);
//! `@definition.impl` (a Rust `impl` block) is a container only and gives no symbol.

use crate::bindings::{self, normalize_receiver, Place, Scope, TypeSrc};
use crate::lang::LangSpec;
use ctxhub_core::format::{Loc, Symbol};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use streaming_iterator::StreamingIterator;
use tree_sitter::{Parser, QueryCursor};

const MAX_FILE_BYTES: usize = 1 << 20;
const MAX_SIGNATURE: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkipReason {
    TooLarge,
    NotUtf8,
    ParseFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Import {
    pub module: String,
    pub names: Vec<String>,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawCall {
    /// Id of the enclosing function or method; the file path for top-level calls.
    pub from: String,
    pub callee: String,
    pub receiver: Option<String>,
    pub line: u32,
    /// The repo type the receiver is declared as, when this file says it (`store` of `OrderStore store`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receiver_type: Option<String>,
    /// The receiver is field `.1` of type `.0`, whose type another file may declare (a Go struct in its own file).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receiver_via: Option<(String, String)>,
    /// The path a call is written through (`Vec` of `Vec::new()`, `serde_json` of `serde_json::from_str`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ref {
    pub name: String,
    pub line: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FileFacts {
    pub symbols: Vec<Symbol>,
    pub imports: Vec<Import>,
    pub calls: Vec<RawCall>,
    pub refs: Vec<Ref>,
    /// (type, field, field type) for every field of a type this file declares or sets with a known type.
    #[serde(default)]
    pub fields: Vec<(String, String, String)>,
}

struct Def {
    kind: String,
    name: String,
    start: usize,
    end: usize,
    line: u32,
    end_line: u32,
    signature: String,
    /// The container the query names itself, which wins over the enclosing definition.
    container: Option<String>,
}

struct PendingCall {
    at: usize,
    callee: String,
    receiver: Option<String>,
    path: Option<String>,
    line: u32,
}

fn is_callable(kind: &str) -> bool {
    kind == "function" || kind == "method"
}

fn first_line(text: &str) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    line.chars().take(MAX_SIGNATURE).collect()
}

/// Module text without quotes, `<>` around system includes, or a leading `import` keyword.
fn normalize_import(raw: &str) -> String {
    let s = raw.trim();
    let s = s.strip_prefix("import ").unwrap_or(s);
    s.trim()
        .trim_matches(|c| matches!(c, '"' | '\'' | '`' | '<' | '>' | ';'))
        .to_string()
}

pub fn extract(lang: &LangSpec, path: &str, src: &[u8]) -> Result<FileFacts, SkipReason> {
    if src.len() > MAX_FILE_BYTES {
        return Err(SkipReason::TooLarge);
    }
    let text = std::str::from_utf8(src).map_err(|_| SkipReason::NotUtf8)?;
    let language = (lang.language)();
    let mut parser = Parser::new();
    parser
        .set_language(&language)
        .map_err(|_| SkipReason::ParseFailed)?;
    let tree = parser.parse(text, None).ok_or(SkipReason::ParseFailed)?;
    let query = lang.query().ok_or(SkipReason::ParseFailed)?;
    let names = query.capture_names();

    let mut defs: Vec<Def> = Vec::new();
    let mut imports: Vec<Import> = Vec::new();
    let mut pending: Vec<PendingCall> = Vec::new();
    let mut refs: Vec<Ref> = Vec::new();

    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(query, tree.root_node(), src);
    while let Some(m) = matches.next() {
        let mut name = None;
        let mut receiver = None;
        let mut call_path = None;
        let mut import = None;
        let mut import_names: Vec<String> = Vec::new();
        let mut def = None;
        let mut container = None;
        let mut call = None;
        let mut other_ref = false;
        let mut ref_line = 1;
        for c in m.captures {
            let text_of = || c.node.utf8_text(src).unwrap_or("").to_string();
            match names[c.index as usize] {
                "name" => {
                    name = Some(text_of());
                    ref_line = c.node.start_position().row as u32 + 1;
                }
                "receiver" => receiver = Some(text_of()),
                "path" => call_path = Some(text_of()),
                "container" => container = Some(text_of()),
                "import" => {
                    import = Some((
                        normalize_import(&text_of()),
                        c.node.start_position().row as u32 + 1,
                    ))
                }
                "import.name" => import_names.push(text_of()),
                "reference.call" => call = Some(c.node),
                n if n.starts_with("definition.") => {
                    def = Some((n["definition.".len()..].to_string(), c.node))
                }
                n if n.starts_with("reference.") => other_ref = true,
                _ => {}
            }
        }
        if let Some((module, line)) = import {
            match imports
                .iter_mut()
                .find(|i| i.module == module && i.line == line)
            {
                Some(existing) => {
                    for n in import_names {
                        if !existing.names.contains(&n) {
                            existing.names.push(n);
                        }
                    }
                }
                None => imports.push(Import {
                    module,
                    names: import_names,
                    line,
                }),
            }
        }
        if let (Some((kind, node)), Some(name)) = (def, name.clone()) {
            let start = node.start_byte();
            if !defs.iter().any(|d| d.start == start && d.name == name) {
                defs.push(Def {
                    kind,
                    name,
                    start,
                    end: node.end_byte(),
                    line: node.start_position().row as u32 + 1,
                    end_line: node.end_position().row as u32 + 1,
                    signature: first_line(node.utf8_text(src).unwrap_or("")),
                    container,
                });
            }
        } else if let (Some(node), Some(callee)) = (call, name.clone()) {
            pending.push(PendingCall {
                at: node.start_byte(),
                callee,
                receiver,
                path: call_path,
                line: node.start_position().row as u32 + 1,
            });
        } else if let (true, Some(name)) = (other_ref, name) {
            refs.push(Ref {
                name,
                line: ref_line,
            });
        }
    }
    defs.sort_by_key(|d| (d.start, std::cmp::Reverse(d.end)));

    // innermost enclosing type-like definition is the container; callables nested in it are methods
    let enclosing = |at: usize, end: usize, skip: Option<usize>, pred: &dyn Fn(&Def) -> bool| {
        defs.iter()
            .enumerate()
            .filter(|(i, d)| Some(*i) != skip && d.start <= at && end <= d.end && pred(d))
            .min_by_key(|(_, d)| d.end - d.start)
            .map(|(i, _)| i)
    };
    let containers: Vec<Option<usize>> = defs
        .iter()
        .enumerate()
        .map(|(i, d)| enclosing(d.start, d.end, Some(i), &|o| !is_callable(&o.kind)))
        .collect();

    let all: Vec<Symbol> = defs
        .iter()
        .zip(&containers)
        .map(|(d, c)| {
            // a C++ method defined outside its class (`void CartStore::save(int id)`) belongs to that class
            let (owner, name) = match d.name.rsplit_once("::") {
                Some((o, n)) if !n.is_empty() => {
                    (o.rsplit("::").next().map(str::to_string), n.to_string())
                }
                _ => (None, d.name.clone()),
            };
            let container = d
                .container
                .clone()
                .or(owner)
                .or_else(|| c.map(|i| defs[i].name.clone()));
            let kind = if d.kind == "function" && container.is_some() {
                "method"
            } else {
                d.kind.as_str()
            };
            Symbol {
                id: format!(
                    "{path}#{}{}",
                    container
                        .as_ref()
                        .map(|c| format!("{c}."))
                        .unwrap_or_default(),
                    name
                ),
                kind: kind.to_string(),
                name,
                container,
                signature: d.signature.clone(),
                body: None,
                attributes: Vec::new(),
                attr_args: None,
                feature: None,
                module: None,
                loc: Loc {
                    file: path.to_string(),
                    line: d.line,
                    end_line: Some(d.end_line),
                },
            }
        })
        .collect();

    // typed names: locals per function, fields per type, the rest of the file
    let callable_at = |at: usize| enclosing(at, at, None, &|d| is_callable(&d.kind));
    let type_at = |at: usize| enclosing(at, at, None, &|d| !is_callable(&d.kind));
    let owner_of = |ci: usize| all[ci].container.clone();
    let mut locals: BTreeMap<usize, Scope> = BTreeMap::new();
    let mut file_scope = Scope::default();
    let mut fields: BTreeMap<String, Scope> = BTreeMap::new();
    let raw = bindings::collect(tree.root_node(), src);
    for pass in 0..2 {
        for b in &raw {
            let ty = match (&b.ty, pass) {
                (TypeSrc::Named(t), 0) => t.clone(),
                (TypeSrc::Local(name), 1) => {
                    let at = match b.place {
                        Place::At(at) | Place::SelfField(at) => at,
                    };
                    match callable_at(at)
                        .and_then(|ci| locals.get(&ci))
                        .and_then(|l| l.get(name))
                    {
                        Some(t) => t.to_string(),
                        None => continue,
                    }
                }
                _ => continue,
            };
            match b.place {
                Place::At(at) => match (callable_at(at), type_at(at)) {
                    (Some(ci), _) => locals.entry(ci).or_default().add(&b.name, &ty),
                    (None, Some(ti)) => fields
                        .entry(defs[ti].name.clone())
                        .or_default()
                        .add(&b.name, &ty),
                    (None, None) => file_scope.add(&b.name, &ty),
                },
                Place::SelfField(at) => {
                    let owner = callable_at(at)
                        .and_then(owner_of)
                        .or_else(|| type_at(at).map(|ti| defs[ti].name.clone()));
                    if let Some(owner) = owner {
                        fields.entry(owner).or_default().add(&b.name, &ty);
                    }
                }
            }
        }
    }
    let empty = Scope::default();
    let calls = pending
        .into_iter()
        .map(|p| {
            let ci = callable_at(p.at);
            let from = ci
                .map(|i| all[i].id.clone())
                .unwrap_or_else(|| path.to_string());
            let local = ci.and_then(|i| locals.get(&i)).unwrap_or(&empty);
            let owner = ci.and_then(owner_of);
            let (receiver_type, receiver_via) = p
                .receiver
                .as_deref()
                .and_then(normalize_receiver)
                .map_or((None, None), |r| {
                    receiver_of(&r, local, &file_scope, owner.as_deref(), &fields)
                });
            RawCall {
                from,
                callee: p.callee,
                receiver: p.receiver,
                line: p.line,
                path: p.path,
                receiver_type,
                receiver_via,
            }
        })
        .collect();
    let fields = fields
        .iter()
        .flat_map(|(owner, scope)| {
            scope
                .iter()
                .map(move |(f, t)| (owner.clone(), f.to_string(), t.to_string()))
        })
        .collect();

    // an `impl` block only names the container of its methods
    let symbols = defs
        .iter()
        .zip(all)
        .filter(|(d, _)| d.kind != "impl")
        .map(|(_, s)| s)
        .collect();
    Ok(FileFacts {
        symbols,
        imports,
        calls,
        refs,
        fields,
    })
}

/// The type a dotted receiver is declared as, through locals, the file, the caller's own fields and fields of each
/// type on the way; or the type and field whose type another file must give. `OrderStore` alone is that type.
fn receiver_of(
    receiver: &str,
    local: &Scope,
    file: &Scope,
    owner: Option<&str>,
    fields: &BTreeMap<String, Scope>,
) -> (Option<String>, Option<(String, String)>) {
    let segs: Vec<&str> = receiver.split('.').collect();
    let field_of =
        |ty: &str, name: &str| fields.get(ty).and_then(|f| f.get(name)).map(str::to_string);
    let first = segs[0];
    let mut cur = if bindings::is_self(first) {
        match owner {
            Some(o) => o.to_string(),
            None => return (None, None),
        }
    } else if local.has(first) {
        match local.get(first) {
            Some(t) => t.to_string(),
            None => return (None, None),
        }
    } else if let Some(t) = file.get(first) {
        t.to_string()
    } else if let Some(t) = owner.and_then(|o| field_of(o, first)) {
        // a field used without `this` (Java, Kotlin, C++, Scala)
        t
    } else if first.starts_with(char::is_uppercase) {
        first.to_string()
    } else if let (Some(o), 1) = (owner, segs.len()) {
        return (None, Some((o.to_string(), first.to_string())));
    } else {
        return (None, None);
    };
    for (i, seg) in segs.iter().enumerate().skip(1) {
        match field_of(&cur, seg) {
            Some(t) => cur = t,
            None if i == segs.len() - 1 => return (None, Some((cur, seg.to_string()))),
            None => return (None, None),
        }
    }
    (Some(cur), None)
}
