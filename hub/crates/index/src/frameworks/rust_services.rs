//! What the Rust web frameworks leave out of the call graph: the model structs (`sqlx::FromRow`, Diesel, SeaORM derives) as entities,
//! and the calls a handler makes through a service object. Generic calls carry no receiver type, so the type of
//! `state.items.get(id)` is worked out from the parameters of the function (`State<AppState>`, `web::Data<ItemService>`), the fields of the
//! structs and `self`, and a type counts only when one struct, enum or trait of the repo has that name: a name two types share gives no edge.

use super::rust::{close_of, rs_files, split_top, RsFile};
use crate::resolve::ParsedFiles;
use crate::route_path::line_at;
use ctxhub_core::format::{GEdge, GEntity, Symbol};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

/// Derives that make a struct a row of a table.
const ENTITY_DERIVES: [&str; 6] = [
    "FromRow",
    "Queryable",
    "Insertable",
    "Selectable",
    "Identifiable",
    "DeriveEntityModel",
];
const MAX_IMPLEMENTATIONS: usize = 32;

static STRUCT_ATTRS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"((?:#\[[^\]]*\][ \t\r\n]*)+)(?:pub(?:\([^)]*\))?[ \t]+)?struct[ \t]+(\w+)")
        .unwrap()
});
static DERIVE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"derive\s*\(([^)]*)\)").unwrap());
static TABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"table_name\s*=\s*(?:"([^"]*)"|(\w+))"#).unwrap());
static IDENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z_]\w*").unwrap());
static IMPL_FOR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bimpl\s*(?:<[^>{]*>)?\s*(?:\w+\s*::\s*)*(\w+)\s*(?:<[^{]*?>)?\s+for\s+&?\s*(?:\w+\s*::\s*)*(\w+)").unwrap()
});
static STATIC_CALL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b([A-Za-z_]\w*)\s*::\s*([a-z_]\w*)\s*\(").unwrap());
static FIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?(\w+)\s*:\s*(.+)$").unwrap()
});
static NO_OP_SUFFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\.(?:clone|as_ref|borrow|as_deref)\(\)$").unwrap());

/// The structs that derive a row mapping, with the table the attributes name (else the struct's name).
pub fn rust_entities(files: &ParsedFiles) -> Vec<GEntity> {
    let mut out = Vec::new();
    for f in rs_files(files) {
        for m in STRUCT_ATTRS.captures_iter(&f.code) {
            let attrs = &m[1];
            let derived = DERIVE.captures_iter(attrs).flat_map(|d| {
                d[1].split(',')
                    .map(|n| n.trim().rsplit("::").next().unwrap_or("").to_string())
                    .collect::<Vec<_>>()
            });
            if !derived
                .into_iter()
                .any(|d| ENTITY_DERIVES.contains(&d.as_str()))
            {
                continue;
            }
            let name = &m[2];
            let line = line_at(&f.code, m.get(2).unwrap().start());
            let Some(symbol) = f
                .facts
                .symbols
                .iter()
                .find(|s| s.kind == "struct" && s.name == *name && s.loc.line == line)
            else {
                continue;
            };
            let table = TABLE
                .captures(attrs)
                .and_then(|t| {
                    t.get(1)
                        .or_else(|| t.get(2))
                        .map(|x| x.as_str().to_string())
                })
                .unwrap_or_else(|| name.to_string());
            out.push(GEntity {
                id: symbol.id.clone(),
                name: name.to_string(),
                table: Some(table),
                file: f.path.to_string(),
                line,
            });
        }
    }
    out
}

struct Types<'a> {
    files: &'a [RsFile<'a>],
    by_name: HashMap<&'a str, Vec<(usize, &'a Symbol)>>,
    /// (type, method) -> methods of that name declared in impl blocks of the type
    methods: HashMap<(&'a str, &'a str), Vec<&'a Symbol>>,
    /// trait -> the types that implement it
    implementors: HashMap<String, Vec<String>>,
}

impl<'a> Types<'a> {
    fn new(files: &'a [RsFile<'a>]) -> Self {
        let mut by_name: HashMap<&str, Vec<(usize, &Symbol)>> = HashMap::new();
        let mut methods: HashMap<(&str, &str), Vec<&Symbol>> = HashMap::new();
        let mut implementors: HashMap<String, Vec<String>> = HashMap::new();
        for (i, f) in files.iter().enumerate() {
            for s in &f.facts.symbols {
                match (s.kind.as_str(), s.container.as_deref()) {
                    ("struct" | "enum" | "interface", _) => {
                        by_name.entry(s.name.as_str()).or_default().push((i, s))
                    }
                    ("method", Some(c)) => methods.entry((c, s.name.as_str())).or_default().push(s),
                    _ => {}
                }
            }
            for m in IMPL_FOR.captures_iter(&f.skel) {
                implementors
                    .entry(m[1].to_string())
                    .or_default()
                    .push(m[2].to_string());
            }
        }
        Types {
            files,
            by_name,
            methods,
            implementors,
        }
    }

    /// The one struct, enum or trait of the repo called `name`.
    fn unique(&self, name: &str) -> Option<(usize, &'a Symbol)> {
        match self.by_name.get(name).map(Vec::as_slice) {
            Some([one]) => Some(*one),
            _ => None,
        }
    }

    /// The repo type a written type means: the first of its names that is one.
    fn of_text(&self, text: &str) -> Option<(usize, &'a Symbol)> {
        IDENT.find_iter(text).find_map(|t| self.unique(t.as_str()))
    }

    /// The type of each field of a braced struct.
    fn fields(&self, (file, ty): (usize, &Symbol)) -> HashMap<String, (usize, &'a Symbol)> {
        let f = &self.files[file];
        let mut out = HashMap::new();
        let Some(at) = line_start(&f.skel, ty.loc.line) else {
            return out;
        };
        let Some(open) = f.skel[at..]
            .find(['{', ';'])
            .map(|p| at + p)
            .filter(|&p| f.skel.as_bytes()[p] == b'{')
        else {
            return out;
        };
        let Some(close) = close_of(&f.skel, open) else {
            return out;
        };
        for (a, b) in split_top(&f.skel, open + 1, close, true) {
            if let Some(c) = FIELD.captures(f.skel[a..b].trim()) {
                if let Some(t) = self.of_text(&c[2]) {
                    out.insert(c[1].to_string(), t);
                }
            }
        }
        out
    }

    /// The methods `ty.name` can reach: those of the type's impl blocks, and for a trait those of its implementors.
    fn reached(&self, (_, ty): (usize, &Symbol), name: &str) -> Vec<&'a Symbol> {
        let mut found: Vec<&Symbol> = self
            .methods
            .get(&(ty.name.as_str(), name))
            .cloned()
            .unwrap_or_default();
        if ty.kind == "interface" {
            for imp in self
                .implementors
                .get(&ty.name)
                .into_iter()
                .flatten()
                .take(MAX_IMPLEMENTATIONS)
            {
                if self.unique(imp).is_some() {
                    found.extend(
                        self.methods
                            .get(&(imp.as_str(), name))
                            .into_iter()
                            .flatten()
                            .copied(),
                    );
                }
            }
        }
        found
    }
}

fn line_start(text: &str, line: u32) -> Option<usize> {
    if line <= 1 {
        return Some(0);
    }
    text.match_indices('\n')
        .nth(line as usize - 2)
        .map(|(i, _)| i + 1)
}

/// The edges from a function to the methods it reaches through a typed receiver (`svc.get()`, `self.repo.find()`) or a type path
/// (`Repo::insert()`, `Self::helper()`), when the type is the only one of its name.
pub fn call_edges(files: &ParsedFiles) -> Vec<GEdge> {
    let rs = rs_files(files);
    let types = Types::new(&rs);
    let mut edges: Vec<GEdge> = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut push = |src: &str, dst: &str| {
        if src != dst && seen.insert((src.to_string(), dst.to_string())) {
            edges.push(GEdge {
                src: src.into(),
                dst: dst.into(),
                kind: "calls".into(),
                confidence: "high".into(),
                reason: "rust-type".into(),
            });
        }
    };
    for f in &rs {
        for func in f
            .facts
            .symbols
            .iter()
            .filter(|s| matches!(s.kind.as_str(), "function" | "method"))
        {
            let Some(start) = line_start(&f.skel, func.loc.line) else {
                continue;
            };
            let end = line_start(&f.skel, func.loc.end_line.unwrap_or(func.loc.line) + 1)
                .unwrap_or(f.skel.len());
            let own = func.container.as_deref().and_then(|c| types.unique(c));
            let env = params_of(&types, f, func, start, own);

            for call in f.facts.calls.iter().filter(|c| c.from == func.id) {
                let Some(receiver) = call.receiver.as_deref() else {
                    continue;
                };
                let Some(ty) = receiver_type(&types, &env, receiver) else {
                    continue;
                };
                for m in types.reached(ty, &call.callee) {
                    push(&func.id, &m.id);
                }
            }
            for c in STATIC_CALL.captures_iter(&f.skel[start..end.max(start)]) {
                let ty = if &c[1] == "Self" {
                    own
                } else {
                    types.unique(&c[1])
                };
                for m in ty.into_iter().flat_map(|t| types.reached(t, &c[2])) {
                    push(&func.id, &m.id);
                }
            }
        }
    }
    edges
}

/// The types of the names a function has at hand: `self` and its parameters (`State(state): State<AppState>`, `svc: web::Data<Svc>`).
fn params_of<'a>(
    types: &Types<'a>,
    f: &RsFile,
    func: &Symbol,
    start: usize,
    own: Option<(usize, &'a Symbol)>,
) -> HashMap<String, (usize, &'a Symbol)> {
    let mut env = HashMap::new();
    if let Some(o) = own {
        env.insert("self".to_string(), o);
    }
    // the `fn name` of this function: the first one at or after its first line whose name ends there
    let Some(after_name) = f.skel[start..]
        .match_indices(&format!("fn {}", func.name))
        .map(|(i, m)| start + i + m.len())
        .find(|&e| {
            !f.skel
                .as_bytes()
                .get(e)
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
        })
    else {
        return env;
    };
    let Some(open) = f.skel[after_name..].find('(').map(|p| after_name + p) else {
        return env;
    };
    let Some(close) = close_of(&f.skel, open) else {
        return env;
    };
    for (a, b) in split_top(&f.skel, open + 1, close, true) {
        let param = &f.skel[a..b];
        let Some(colon) = top_colon(param) else {
            continue;
        };
        let pattern = param[..colon].trim().trim_end_matches(')').trim();
        let Some(var) = IDENT
            .find_iter(pattern)
            .last()
            .map(|m| m.as_str().to_string())
            .filter(|v| v != "mut")
        else {
            continue;
        };
        if let Some(ty) = types.of_text(&param[colon + 1..]) {
            env.insert(var, ty);
        }
    }
    env
}

/// The offset of the first `:` outside brackets that is not part of `::`.
fn top_colon(text: &str) -> Option<usize> {
    let b = text.as_bytes();
    let mut depth = 0usize;
    for i in 0..b.len() {
        match b[i] {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b')' | b']' | b'}' | b'>' => depth = depth.saturating_sub(1),
            b':' if depth == 0 && b.get(i + 1) != Some(&b':') && (i == 0 || b[i - 1] != b':') => {
                return Some(i)
            }
            _ => {}
        }
    }
    None
}

/// The type of a receiver such as `svc`, `state.items`, `self.repo`: the first name from the environment, then a field of the struct at each dot.
fn receiver_type<'a>(
    types: &Types<'a>,
    env: &HashMap<String, (usize, &'a Symbol)>,
    receiver: &str,
) -> Option<(usize, &'a Symbol)> {
    let mut text = receiver.trim().trim_start_matches(['&', '*']).to_string();
    while let Some(m) = NO_OP_SUFFIX.find(&text) {
        text.truncate(m.start());
    }
    if text.contains(['(', '[', '<']) {
        return None;
    }
    let mut parts = text.split('.');
    let mut ty = *env.get(parts.next()?.trim())?;
    for field in parts {
        ty = *types.fields(ty).get(field.trim())?;
    }
    Some(ty)
}
