//! Call resolution over the code graph's symbols. Port of engine/graph/resolve.ts.
//!
//! Tiers, in order: same class or file; receiver type (interface fan-out, at most 32 implementations);
//! TS import or C# `using`; unique-name guess (low confidence, only for calls without a receiver).
//! A call none of them settles is counted in `unresolved` per calling symbol and cause and adds no edge.

use crate::csharp::{CsFile, RawCall};
use crate::tags::FileFacts;
use crate::typescript::{TsFile, TsImport};
use ctxhub_core::format::{GEdge, GSymbol, GUnresolved, Loc};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

const MAX_FANOUT: usize = 32;
const MAX_REEXPORT_DEPTH: usize = 5;

/// What the resolver reads: graph symbols and the raw facts of every file.
#[derive(Debug, Default)]
pub struct ResolveInput {
    pub symbols: Vec<GSymbol>,
    pub raw_calls: Vec<RawCall>,
    pub imports: Vec<TsImport>,
    /// C# file -> namespaces it brings in with `using`.
    pub usings: HashMap<String, Vec<String>>,
    /// class or interface symbol id -> names (simple or qualified) of the types it extends or implements.
    pub supertypes: HashMap<String, Vec<String>>,
    /// Files whose import specs may name a module by a path suffix without a `/` (Python `from b import f`).
    pub generic_files: HashSet<String>,
}

/// The parsed files of a repository, one list per way of parsing: C# and TS/JS have their own
/// parsers; every other language arrives as the generic facts of `tags::extract` with its path.
#[derive(Debug, Default)]
pub struct ParsedFiles {
    pub cs: Vec<CsFile>,
    pub ts: Vec<TsFile>,
    pub generic: Vec<(String, FileFacts)>,
    /// Source text per repo path (every file, not only the parsed ones). The framework layer scans it
    /// with patterns; it never parses it again. Empty when the caller has nothing to scan.
    pub sources: BTreeMap<String, String>,
}

/// Kinds a receiver can be typed as: classes and interfaces, Go/Rust/C++ structs, Kotlin/Scala objects.
fn is_type(kind: &str) -> bool {
    matches!(kind, "class" | "interface" | "struct" | "object")
}

fn is_self(receiver: &str) -> bool {
    matches!(receiver, "this" | "base" | "super" | "self")
}

/// `a.b.c` with every segment an identifier (letters, digits, `_`, `$`; not starting with a digit).
fn is_plain_receiver(receiver: &str) -> bool {
    receiver.split('.').all(|seg| {
        let mut chars = seg.chars();
        chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
    })
}

fn last_segment(name: &str) -> &str {
    let name = name.find('<').map_or(name, |i| &name[..i]);
    name.rsplit('.').next().unwrap_or(name)
}

/// A call path (`crate::parser::tokens`, `Self`, `Env`) goes through the repo when it is relative to the crate or one of
/// its parts names a type or module of the repo; `Vec`, `std::thread` and `serde_json` do not.
fn path_in_repo(path: &str, types: &HashSet<&str>, modules: &HashSet<&str>) -> bool {
    let path = path.find('<').map_or(path, |i| &path[..i]);
    path.split("::").any(|s| {
        matches!(s, "crate" | "self" | "super" | "Self") || types.contains(s) || modules.contains(s)
    })
}

/// Languages that can call each other's code by name: a guess never links two files of different ones.
fn language_of(file: &str) -> &str {
    let ext = file.rsplit_once('.').map_or("", |(_, e)| e);
    match ext {
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts" | "vue" | "svelte" => "js",
        "java" | "kt" | "kts" | "scala" => "jvm",
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" => "c",
        other => other,
    }
}

fn file_of(id: &str) -> &str {
    id.find('#').map_or(id, |i| &id[..i])
}

pub(crate) use ctxhub_core::posix::{dirname, join_posix};

/// The path without its extension: `.ts`, `.d.ts`, `.mjs`, `.tsx`... and any other single extension.
fn without_ext(path: &str) -> &str {
    let name_start = path.rfind('/').map_or(0, |i| i + 1);
    let name = &path[name_start..];
    let stem = name
        .strip_suffix(".ts")
        .filter(|s| s.ends_with(".d"))
        .map(|s| &s[..s.len() - 2]);
    match (stem, name.rfind('.')) {
        (Some(s), _) => &path[..name_start + s.len()],
        (None, Some(dot)) if dot > 0 => &path[..name_start + dot],
        _ => path,
    }
}

/// The types a possibly qualified name can mean: those matching on a namespace boundary, else all of them.
pub fn qualified_matches<'a>(types: Vec<&'a GSymbol>, type_name: &str) -> Vec<&'a GSymbol> {
    if !type_name.contains('.') {
        return types;
    }
    let qualified: Vec<&GSymbol> = types
        .iter()
        .copied()
        .filter(|t| {
            let full = format!("{}.{}", t.module, t.qualified);
            full == type_name
                || full.ends_with(&format!(".{type_name}"))
                || t.qualified == type_name
        })
        .collect();
    if qualified.is_empty() {
        types
    } else {
        qualified
    }
}

/// Types named `a.b.Name` in a parsed language: those whose folder, or folder and file stem, end in `a/b`, or whose
/// qualified name ends in it (an outer class), else the same for the longest tail of the qualifier. A plain name keeps
/// all; a qualifier no type matches gives None, so a
/// call on `billing.Service` never goes to a `Service` of another package.
pub fn package_matches<'a>(types: Vec<&'a GSymbol>, type_name: &str) -> Option<Vec<&'a GSymbol>> {
    let mut segs: Vec<String> = type_name.split('.').map(str::to_lowercase).collect();
    segs.pop();
    if segs.is_empty() {
        return Some(types);
    }
    // the longest tail of the qualifier some type's path carries: `App\Models\User` in `src/Models/User.php`
    for start in 0..segs.len() {
        let want = &segs[start..];
        let ends = |parts: &[String]| {
            parts.len() >= want.len() && parts[parts.len() - want.len()..] == *want
        };
        let hits: Vec<&GSymbol> = types
            .iter()
            .copied()
            .filter(|t| {
                let mut parts: Vec<String> = t
                    .file
                    .to_lowercase()
                    .split('/')
                    .map(str::to_string)
                    .collect();
                let name = parts.pop().unwrap_or_default();
                let mut with_stem = parts.clone();
                with_stem.push(name.split('.').next().unwrap_or("").to_string());
                let owner = t.qualified.rsplit_once('.').map(|(o, _)| o.to_lowercase());
                ends(&parts)
                    || ends(&with_stem)
                    || owner.is_some_and(|o| o.ends_with(&want.join(".")))
            })
            .collect();
        if !hits.is_empty() {
            return Some(hits);
        }
    }
    None
}

/// The single type left after keeping those in a visible module, an imported file or `from_file`; None otherwise.
pub fn visible_type<'a>(
    types: &[&'a GSymbol],
    visible_modules: &[String],
    imported_files: &[String],
    from_file: Option<&str>,
) -> Option<&'a GSymbol> {
    let mut narrowed = types.iter().copied().filter(|t| {
        visible_modules.contains(&t.module)
            || imported_files.contains(&t.file)
            || Some(t.file.as_str()) == from_file
    });
    let first = narrowed.next()?;
    narrowed.next().is_none().then_some(first)
}

/// FxHash: the edge-dedup set takes one lookup per edge, so a fast non-cryptographic hash matters.
#[derive(Default)]
struct FxHasher(u64);

impl Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut word = [0u8; 8];
            word[..chunk.len()].copy_from_slice(chunk);
            self.0 = (self.0.rotate_left(5) ^ u64::from_le_bytes(word))
                .wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

type FastSet<T> = HashSet<T, BuildHasherDefault<FxHasher>>;

/// The ${"`"}(dst, reason)${"`"} hits of a call, or why none; lists are shared so equal results are not rebuilt.
type Hit<'a> = Result<Rc<Vec<(&'a str, &'static str)>>, &'static str>;

/// (file, name the file knows it by) pairs an import resolves to.
type ImportedFiles = Rc<Vec<(String, String)>>;

/// (type name, member, module, file)
type ReceiverKey = (String, String, Option<String>, String);

enum TypeFor<'a> {
    None,
    Ambiguous,
    One(&'a GSymbol),
}

/// Turns raw calls into `calls` edges and the per-symbol count of calls that stayed unresolved.
pub fn resolve_edges(input: &ResolveInput) -> (Vec<GEdge>, Vec<GUnresolved>) {
    let ix = Index::new(input);
    let mut edges = Vec::new();
    let mut seen: FastSet<(&str, &str)> = FastSet::default();
    let mut unresolved: Vec<GUnresolved> = Vec::new();
    let mut emitted: FastSet<(&str, *const Vec<(&str, &'static str)>)> = FastSet::default();
    let mut unresolved_at: HashMap<(&str, &str), usize> = HashMap::new();
    for call in &input.raw_calls {
        match ix.resolve(call) {
            Err(cause) => {
                let at = *unresolved_at
                    .entry((call.from.as_str(), cause))
                    .or_insert_with(|| {
                        unresolved.push(GUnresolved {
                            symbol: call.from.clone(),
                            cause: cause.to_string(),
                            count: 0,
                        });
                        unresolved.len() - 1
                    });
                unresolved[at].count += 1;
            }
            Ok(hits) => {
                // a list the receiver cache also holds is the same list for every call that reuses it
                if Rc::strong_count(&hits) > 1
                    && !emitted.insert((call.from.as_str(), Rc::as_ptr(&hits)))
                {
                    continue;
                }
                for &(dst, reason) in hits.iter() {
                    if !seen.insert((call.from.as_str(), dst)) {
                        continue;
                    }
                    let confidence = if reason == "name-unique-guess" {
                        "low"
                    } else {
                        "high"
                    };
                    edges.push(GEdge {
                        src: call.from.clone(),
                        dst: dst.to_string(),
                        kind: "calls".to_string(),
                        confidence: confidence.to_string(),
                        reason: reason.to_string(),
                    });
                }
            }
        }
    }
    (edges, unresolved)
}

/// Graph symbols and facts of every parsed file, resolved together.
pub fn resolve(files: &ParsedFiles) -> (Vec<GEdge>, Vec<GUnresolved>) {
    resolve_edges(&input_of(files))
}

fn input_of(files: &ParsedFiles) -> ResolveInput {
    let mut input = ResolveInput::default();
    for cs in &files.cs {
        input.raw_calls.extend(cs.raw_calls.iter().cloned());
        for s in &cs.symbols {
            let module = cs
                .namespace
                .clone()
                .unwrap_or_else(|| dirname(&s.loc.file).to_string());
            input
                .usings
                .entry(s.loc.file.clone())
                .or_insert_with(|| cs.usings.clone());
            add_symbol(&mut input, s, module, true);
        }
    }
    for ts in &files.ts {
        input.raw_calls.extend(ts.raw_calls.iter().cloned());
        input.imports.extend(ts.imports.iter().cloned());
        for s in &ts.symbols {
            add_symbol(&mut input, s, dirname(&s.loc.file).to_string(), false);
        }
    }
    // fields of every type the generic files declare, for receivers typed in another file (a Go struct)
    let mut fields: HashMap<&str, crate::bindings::Scope> = HashMap::new();
    for (_, facts) in &files.generic {
        for (owner, name, ty) in &facts.fields {
            fields.entry(owner.as_str()).or_default().add(name, ty);
        }
    }
    let repo_types: HashSet<&str> = files
        .generic
        .iter()
        .flat_map(|(_, f)| &f.symbols)
        .chain(files.cs.iter().flat_map(|f| &f.symbols))
        .chain(files.ts.iter().flat_map(|f| &f.symbols))
        .filter(|s| is_type(&s.kind))
        .map(|s| s.name.as_str())
        .collect();
    // file stems and folder names of the repo: the modules a path call (`tokens::tokenize`) can go through
    let repo_modules: HashSet<&str> = files
        .generic
        .iter()
        .flat_map(|(p, _)| {
            let (dirs, name) = p.rsplit_once('/').unwrap_or(("", p.as_str()));
            let stem = name.split('.').next().unwrap_or(name);
            dirs.split('/')
                .filter(|d| !d.is_empty())
                .chain(std::iter::once(stem))
        })
        .collect();
    for (path, facts) in &files.generic {
        input.generic_files.insert(path.clone());
        for s in &facts.symbols {
            add_symbol(&mut input, s, dirname(path).to_string(), false);
        }
        for c in &facts.calls {
            // only a type of the repo: an outside type (`List`) leaves the call to the other tiers
            let receiver_type = c
                .receiver_type
                .clone()
                .or_else(|| {
                    let (owner, field) = c.receiver_via.as_ref()?;
                    fields.get(owner.as_str())?.get(field).map(str::to_string)
                })
                .filter(|t| repo_types.contains(last_segment(t)));
            let receiver = c
                .receiver
                .as_deref()
                .map(|r| crate::bindings::normalize_receiver(r).unwrap_or_else(|| r.to_string()))
                // a path that names no type or module of the repo (`Vec::new`, `serde_json::from_str`) is a call out of
                // the repo: kept as its receiver, so no guess by name alone links it to the one repo symbol of that name
                .or_else(|| {
                    c.path
                        .as_deref()
                        .filter(|p| !path_in_repo(p, &repo_types, &repo_modules))
                        .map(|p| p.replace("::", "."))
                });
            input.raw_calls.push(RawCall {
                from: c.from.clone(),
                callee: c.callee.clone(),
                receiver,
                receiver_type,
                arg0_type: None,
                loc: Loc {
                    file: path.clone(),
                    line: c.line,
                    end_line: None,
                },
            });
        }
        for i in &facts.imports {
            input.imports.push(TsImport {
                file: path.clone(),
                spec: generic_spec(&i.module),
                names: i.names.clone(),
                ..TsImport::default()
            });
        }
    }
    input
}

/// The graph symbols of every C# and TS/JS file (C# module: its namespace, else its folder; TS: its folder).
pub fn graph_symbols(files: &ParsedFiles) -> Vec<GSymbol> {
    let mut out = Vec::new();
    for cs in &files.cs {
        for s in &cs.symbols {
            out.push(gsymbol(
                s,
                cs.namespace
                    .clone()
                    .unwrap_or_else(|| dirname(&s.loc.file).to_string()),
            ));
        }
    }
    for ts in &files.ts {
        out.extend(
            ts.symbols
                .iter()
                .map(|s| gsymbol(s, dirname(&s.loc.file).to_string())),
        );
    }
    out
}

pub fn gsymbol(s: &ctxhub_core::format::Symbol, module: String) -> GSymbol {
    let qualified = s
        .container
        .as_ref()
        .map_or_else(|| s.name.clone(), |c| format!("{c}.{}", s.name));
    GSymbol {
        id: s.id.clone(),
        kind: s.kind.clone(),
        name: s.name.clone(),
        qualified,
        file: s.loc.file.clone(),
        line: s.loc.line,
        end_line: s.loc.end_line.unwrap_or(s.loc.line),
        summary: None,
        module,
    }
}

fn add_symbol(
    input: &mut ResolveInput,
    s: &ctxhub_core::format::Symbol,
    module: String,
    csharp: bool,
) {
    input.symbols.push(gsymbol(s, module));
    if is_type(&s.kind) {
        let supers = supertypes_of(&s.signature, csharp);
        if !supers.is_empty() {
            input.supertypes.insert(s.id.clone(), supers);
        }
    }
}

/// A module name as the path it would have in the repo: `pkg.util` -> `pkg/util`, `..a.b` -> `../a/b`.
/// Names that already contain a `/` are paths and stay as written.
fn generic_spec(module: &str) -> String {
    if module.contains('/') {
        return module.to_string();
    }
    let dots = module.len() - module.trim_start_matches('.').len();
    let rest = module[dots..].replace("::", "/").replace(['.', '\\'], "/");
    match dots {
        0 => rest,
        1 => format!("./{rest}"),
        n => format!("{}{rest}", "../".repeat(n - 1)),
    }
}

/// Byte offset of `word` in `s` where no identifier character touches it.
fn word_at(s: &str, word: &str) -> Option<usize> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    s.match_indices(word).map(|(i, _)| i).find(|&i| {
        !s[..i].chars().next_back().is_some_and(is_word)
            && !s[i + word.len()..].chars().next().is_some_and(is_word)
    })
}

/// `Base`, `IFoo` from `class A : Base, IFoo` (C#) or `class A extends Base implements IFoo` (TypeScript).
fn supertypes_of(signature: &str, csharp: bool) -> Vec<String> {
    let mut clean = signature.to_string();
    for _ in 0..2 {
        clean = strip_angle_pairs(&clean);
    }
    let lists: Vec<String> = if csharp {
        let tail = clean
            .match_indices(':')
            .map(|(i, _)| &clean[i + 1..])
            .find(|t| !t.contains('{'));
        vec![tail.unwrap_or("").to_string()]
    } else {
        let implements = word_at(&clean, "implements");
        let extends = word_at(&clean, "extends").map(|i| {
            let from = i + "extends".len();
            let to = implements.filter(|&m| m >= from).unwrap_or(clean.len());
            clean[from..to].to_string()
        });
        let implements = implements.map(|i| clean[i + "implements".len()..].to_string());
        vec![extends.unwrap_or_default(), implements.unwrap_or_default()]
    };
    lists
        .iter()
        .flat_map(|l| l.split(','))
        .map(|n| {
            let n = n.trim();
            let cut = word_at(n, "where").filter(|&i| i > 0).unwrap_or(n.len());
            n[..cut].trim().to_string()
        })
        .filter(|n| {
            !n.is_empty()
                && n.chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.'))
        })
        .collect()
}

/// Removes every `<...>` with no angle bracket inside (innermost generic arguments).
fn strip_angle_pairs(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut open: Option<usize> = None;
    for c in s.chars() {
        match c {
            '<' => {
                open = Some(out.len());
                out.push(c);
            }
            '>' if open.is_some() => out.truncate(open.take().unwrap_or(0)),
            _ => out.push(c),
        }
    }
    out
}

fn owned(files: Option<&Vec<&str>>) -> Vec<String> {
    files.into_iter().flatten().map(|f| f.to_string()).collect()
}

struct Index<'a> {
    input: &'a ResolveInput,
    by_id: HashMap<&'a str, &'a GSymbol>,
    by_name: HashMap<&'a str, Vec<&'a GSymbol>>,
    imports_by_file: HashMap<&'a str, Vec<&'a TsImport>>,
    /// interface symbol id -> classes whose supertype names resolve to it
    impls_by_id: HashMap<&'a str, Vec<&'a GSymbol>>,
    /// file path without extension -> files, in first-seen order
    bare_order: Vec<String>,
    by_bare_path: HashMap<String, Vec<&'a str>>,
    supertype_cache: RefCell<HashMap<&'a str, Vec<&'a GSymbol>>>,
    import_cache: RefCell<HashMap<(String, String), ImportedFiles>>,
    alias_cache: RefCell<HashMap<(bool, String), Vec<String>>>,
    /// (type name, member, module, file) -> result of ${"`"}by_receiver_type${"`"}
    receiver_cache: RefCell<HashMap<ReceiverKey, Hit<'a>>>,
    /// (interface id, member) -> that member on up to MAX_FANOUT implementations
    fanout_cache: RefCell<HashMap<(&'a str, String), Vec<&'a str>>>,
}

impl<'a> Index<'a> {
    fn new(input: &'a ResolveInput) -> Self {
        let mut ix = Index {
            input,
            by_id: HashMap::new(),
            by_name: HashMap::new(),
            imports_by_file: HashMap::new(),
            impls_by_id: HashMap::new(),
            bare_order: Vec::new(),
            by_bare_path: HashMap::new(),
            supertype_cache: RefCell::default(),
            import_cache: RefCell::default(),
            alias_cache: RefCell::default(),
            receiver_cache: RefCell::default(),
            fanout_cache: RefCell::default(),
        };
        let mut files: Vec<&str> = Vec::new();
        let mut seen_files: HashSet<&str> = HashSet::new();
        for s in &input.symbols {
            ix.by_id.insert(&s.id, s);
            ix.by_name.entry(&s.name).or_default().push(s);
            if seen_files.insert(&s.file) {
                files.push(&s.file);
            }
        }
        for imp in &input.imports {
            ix.imports_by_file.entry(&imp.file).or_default().push(imp);
            if seen_files.insert(&imp.file) {
                files.push(&imp.file);
            }
        }
        for file in files {
            let bare = without_ext(file);
            let list = ix.by_bare_path.entry(bare.to_string()).or_default();
            if list.is_empty() {
                ix.bare_order.push(bare.to_string());
            }
            list.push(file);
        }
        let mut impls: Vec<(&str, &GSymbol)> = Vec::new();
        for imp in input
            .symbols
            .iter()
            .filter(|s| s.kind == "class" && input.supertypes.contains_key(&s.id))
        {
            let imp = ix.by_id[imp.id.as_str()];
            for sup in ix.supertypes_of(imp) {
                if sup.kind == "interface" {
                    impls.push((&sup.id, imp));
                }
            }
        }
        for (iface, imp) in impls {
            ix.impls_by_id.entry(iface).or_default().push(imp);
        }
        ix
    }

    fn named(&self, name: &str) -> &[&'a GSymbol] {
        self.by_name.get(name).map_or(&[], Vec::as_slice)
    }

    fn types(&self, name: &str) -> Vec<&'a GSymbol> {
        self.named(name)
            .iter()
            .copied()
            .filter(|s| is_type(&s.kind))
            .collect()
    }

    /// `name` declared in `owner`; else the one `Owner.name` of the owner's module, else of the repo (a Go method
    /// in another file of the package, a Rust `impl` in another module).
    fn member_id(&self, owner: &GSymbol, name: &str) -> Option<&'a GSymbol> {
        if let Some(own) = self.by_id.get(format!("{}.{name}", owner.id).as_str()) {
            return Some(own);
        }
        if !self.input.generic_files.contains(&owner.file) {
            return None;
        }
        let qualified = format!("{}.{name}", owner.name);
        let all: Vec<&'a GSymbol> = self
            .named(name)
            .iter()
            .copied()
            .filter(|s| s.qualified == qualified && self.input.generic_files.contains(&s.file))
            .collect();
        let near: Vec<&'a GSymbol> = all
            .iter()
            .copied()
            .filter(|s| s.module == owner.module)
            .collect();
        match (near.as_slice(), all.as_slice()) {
            ([one], _) | ([], [one]) => Some(one),
            _ => None,
        }
    }

    /// The class or interface a member is declared in, found by its qualified name in the same file.
    fn owner_of(&self, sym: &GSymbol) -> Option<&'a GSymbol> {
        let dot = sym.qualified.rfind('.')?;
        let owner = self
            .by_id
            .get(format!("{}#{}", sym.file, &sym.qualified[..dot]).as_str())?;
        is_type(&owner.kind).then_some(*owner)
    }

    fn visible_modules(&self, module: Option<&str>, file: &str) -> Vec<String> {
        let mut modules: Vec<String> = module.map(str::to_string).into_iter().collect();
        modules.extend(self.input.usings.get(file).into_iter().flatten().cloned());
        modules
    }

    /// The one type `type_name` means where `module`/`file` use it: a single same-named type, or the
    /// single one left after keeping types in visible namespaces or imported files.
    fn type_for(&self, type_name: &str, module: Option<&str>, file: &str) -> TypeFor<'a> {
        let types = if self.input.generic_files.contains(file) {
            match package_matches(self.types(last_segment(type_name)), type_name) {
                Some(t) => t,
                None => return TypeFor::Ambiguous,
            }
        } else {
            qualified_matches(self.types(last_segment(type_name)), type_name)
        };
        match types.as_slice() {
            [] => TypeFor::None,
            [one] => TypeFor::One(one),
            _ => {
                let imported: Vec<String> = self
                    .imported_files(file, &types[0].name)
                    .iter()
                    .map(|(f, _)| f.clone())
                    .collect();
                visible_type(&types, &self.visible_modules(module, file), &imported, None)
                    .map_or(TypeFor::Ambiguous, TypeFor::One)
            }
        }
    }

    /// Supertypes of a type that resolve to exactly one symbol from the type's own module and file.
    fn supertypes_of(&self, ty: &'a GSymbol) -> Vec<&'a GSymbol> {
        if let Some(cached) = self.supertype_cache.borrow().get(ty.id.as_str()) {
            return cached.clone();
        }
        let mut found = Vec::new();
        for sup in self.input.supertypes.get(&ty.id).into_iter().flatten() {
            if let TypeFor::One(t) = self.type_for(sup, Some(&ty.module), &ty.file) {
                if t.id != ty.id {
                    found.push(t);
                }
            }
        }
        self.supertype_cache
            .borrow_mut()
            .insert(&ty.id, found.clone());
        found
    }

    /// `name` declared on a supertype of `owner` (never on `owner` itself).
    fn inherited_member(&self, owner: &'a GSymbol, name: &str) -> Option<&'a GSymbol> {
        let mut visited: HashSet<&str> = HashSet::from([owner.id.as_str()]);
        self.supertypes_of(owner)
            .into_iter()
            .find_map(|t| self.member_of(t, name, &mut visited))
    }

    /// The member `name` of a type, looked up on the type then its supertypes.
    fn member_of(
        &self,
        ty: &'a GSymbol,
        name: &str,
        visited: &mut HashSet<&'a str>,
    ) -> Option<&'a GSymbol> {
        if !visited.insert(&ty.id) {
            return None;
        }
        self.member_id(ty, name).or_else(|| {
            self.supertypes_of(ty)
                .into_iter()
                .find_map(|t| self.member_of(t, name, visited))
        })
    }

    fn by_receiver_type(
        &self,
        type_name: &str,
        name: &str,
        from: Option<&GSymbol>,
        file: &str,
    ) -> Hit<'a> {
        let module = from.map(|f| f.module.as_str());
        let key = (
            type_name.to_string(),
            name.to_string(),
            module.map(str::to_string),
            file.to_string(),
        );
        if let Some(hit) = self.receiver_cache.borrow().get(&key) {
            return hit.clone();
        }
        let hit = self.receiver_type_hit(type_name, name, module, file);
        self.receiver_cache.borrow_mut().insert(key, hit.clone());
        hit
    }

    fn receiver_type_hit(
        &self,
        type_name: &str,
        name: &str,
        module: Option<&str>,
        file: &str,
    ) -> Hit<'a> {
        let ty = match self.type_for(type_name, module, file) {
            TypeFor::None => return Err("external"),
            TypeFor::Ambiguous => return Err("unknown-receiver"),
            TypeFor::One(t) => t,
        };
        let mut out = Vec::new();
        if let Some(own) = self.member_of(ty, name, &mut HashSet::new()) {
            out.push((own.id.as_str(), "receiver-type"));
        }
        if ty.kind == "interface" {
            out.extend(
                self.fanout(ty, name)
                    .into_iter()
                    .map(|id| (id, "interface-fanout")),
            );
        }
        if out.is_empty() {
            // a repo type with no such member the index knows (a Go interface, a trait default): the guess may still find it
            if self.input.generic_files.contains(file) {
                Err("unknown-receiver")
            } else {
                Err("external")
            }
        } else {
            Ok(Rc::new(out))
        }
    }

    /// `name` on the implementations of interface `ty`, at most MAX_FANOUT of them.
    fn fanout(&self, ty: &'a GSymbol, name: &str) -> Vec<&'a str> {
        let key = (ty.id.as_str(), name.to_string());
        if let Some(cached) = self.fanout_cache.borrow().get(&key) {
            return cached.clone();
        }
        let found: Vec<&'a str> = self
            .impls_by_id
            .get(ty.id.as_str())
            .into_iter()
            .flatten()
            .take(MAX_FANOUT)
            .filter_map(|imp| self.member_of(imp, name, &mut HashSet::new()))
            .map(|m| m.id.as_str())
            .collect();
        self.fanout_cache.borrow_mut().insert(key, found.clone());
        found
    }

    fn resolve(&self, call: &RawCall) -> Hit<'a> {
        let name = last_segment(&call.callee);
        let from = self.by_id.get(call.from.as_str()).copied();
        let file = from.map_or_else(|| file_of(&call.from), |f| f.file.as_str());
        let recv = call.receiver.as_deref();
        if call.receiver_type.is_none() && recv.is_some_and(|r| !is_plain_receiver(r)) {
            return Err("dynamic");
        }

        if recv.is_none_or(is_self) {
            let owner = from.and_then(|f| self.owner_of(f));
            let is_base = matches!(recv, Some("base" | "super"));
            if let Some(member) = owner
                .filter(|_| !is_base)
                .and_then(|o| self.member_id(o, name))
            {
                return Ok(Rc::new(vec![(member.id.as_str(), "same-class")]));
            }
            if let Some(inherited) = owner
                .and_then(|o| self.inherited_member(o, name))
                .filter(|i| i.id != call.from)
            {
                return Ok(Rc::new(vec![(inherited.id.as_str(), "receiver-type")]));
            }
            if recv.is_none() {
                let local: Vec<(&str, &'static str)> = self
                    .named(name)
                    .iter()
                    .filter(|s| s.file == file && s.id != call.from)
                    .map(|s| (s.id.as_str(), "same-file"))
                    .collect();
                if !local.is_empty() {
                    return Ok(Rc::new(local));
                }
            }
        }

        if let Some(ty) = &call.receiver_type {
            let typed = self.by_receiver_type(ty, name, from, file);
            // a type the index does not hold as such (a Go struct field, a Java interface): one method of that name
            return match typed {
                Err("unknown-receiver") => self
                    .unique_guess(name, &call.from, file)
                    .ok_or("unknown-receiver"),
                other => other,
            };
        }

        let key = recv.map_or(name, |r| r.split('.').next().unwrap_or(r));
        let imported = self.imported_files(file, key);
        if !imported.is_empty() {
            let found: Vec<(&str, &'static str)> = imported
                .iter()
                .flat_map(|(f, local)| {
                    let wanted = if recv.is_none() { local.as_str() } else { name };
                    self.named(wanted).iter().filter(move |s| s.file == *f)
                })
                .map(|s| (s.id.as_str(), "import-resolved"))
                .collect();
            if !found.is_empty() {
                return Ok(Rc::new(found));
            }
        }

        if let Some(r) = recv.filter(|r| !is_self(r)) {
            let visible = self.visible_modules(from.map(|f| f.module.as_str()), file);
            let members: Vec<(&str, &'static str)> = self
                .types(last_segment(r))
                .into_iter()
                .filter(|t| visible.contains(&t.module))
                .filter_map(|t| self.member_id(t, name))
                .map(|m| (m.id.as_str(), "using-visible"))
                .collect();
            // a receiver whose type is unknown (`h.svc.ProcessOrder`, `svc.processOrder`, a Go package
            // `logic.CheckRules`): when one symbol of the repo has the name, that is the callee (a guess, marked so)
            return if members.is_empty() {
                self.unique_guess(name, &call.from, file)
                    .ok_or("unknown-receiver")
            } else {
                Ok(Rc::new(members))
            };
        }

        if recv.is_none() {
            let all: Vec<&GSymbol> = self
                .named(name)
                .iter()
                .copied()
                .filter(|s| s.id != call.from)
                .filter(|s| language_of(&s.file) == language_of(file))
                .collect();
            match all.as_slice() {
                [one] => return Ok(Rc::new(vec![(one.id.as_str(), "name-unique-guess")])),
                [] => return Err("external"),
                _ => {}
            }
        }
        Err("unknown-receiver")
    }

    /// The one symbol named `name` other than the caller, as a guess, for a call through a receiver in a language
    /// whose parser keeps no receiver type (Go, Java, Scala, Python): there a call across files has no other link.
    /// Languages with receiver types (C#, TS, Kotlin, ...) keep an unknown receiver unresolved.
    fn unique_guess(
        &self,
        name: &str,
        caller: &str,
        file: &str,
    ) -> Option<Rc<Vec<(&'a str, &'static str)>>> {
        const UNTYPED: &[&str] = &[".go", ".java", ".scala", ".py"];
        if !UNTYPED.iter().any(|e| file.ends_with(e)) {
            return None;
        }
        let all: Vec<&'a GSymbol> = self
            .named(name)
            .iter()
            .copied()
            .filter(|s| s.id != caller && language_of(&s.file) == language_of(file))
            .collect();
        match all.as_slice() {
            [one] => Some(Rc::new(vec![(one.id.as_str(), "name-unique-guess")])),
            _ => None,
        }
    }

    /// Files an import in `file` brings `name` from, each with the name it has there, following
    /// re-exports (`export { a } from`, `export { b as c } from`, `export * from`) through barrels up to
    /// MAX_REEXPORT_DEPTH hops, cycle-safe.
    fn imported_files(&self, file: &str, name: &str) -> ImportedFiles {
        let cache_key = (file.to_string(), name.to_string());
        if let Some(cached) = self.import_cache.borrow().get(&cache_key) {
            return cached.clone();
        }
        let mut out: Vec<(String, String)> = Vec::new();
        let mut out_files: HashSet<String> = HashSet::new();
        let mut visited: HashSet<(String, String)> = HashSet::from([cache_key.clone()]);
        let mut frontier = vec![cache_key.clone()];
        let mut depth = 0;
        while depth <= MAX_REEXPORT_DEPTH && !frontier.is_empty() {
            let mut next = Vec::new();
            for (f, n) in &frontier {
                for imp in self.imports_by_file.get(f.as_str()).into_iter().flatten() {
                    let aliased = if depth > 0 {
                        imp.aliases.as_ref().and_then(|a| a.get(n))
                    } else {
                        None
                    };
                    let local = aliased.unwrap_or(n);
                    let forwards = aliased.is_some()
                        || imp.names.contains(n)
                        || imp.default.as_ref() == Some(n)
                        || (depth > 0 && imp.names.iter().any(|x| x == "*"));
                    if !forwards {
                        continue;
                    }
                    for target in self.files_for(f, &imp.spec) {
                        if !visited.insert((target.clone(), local.clone())) {
                            continue;
                        }
                        if out_files.insert(target.clone()) {
                            out.push((target.clone(), local.clone()));
                        }
                        next.push((target, local.clone()));
                    }
                }
            }
            frontier = next;
            depth += 1;
        }
        let out = Rc::new(out);
        self.import_cache
            .borrow_mut()
            .insert(cache_key, out.clone());
        out
    }

    /// Files an import spec points at; relative specs by exact path, aliases by path suffix. Cached.
    fn files_for(&self, importer: &str, spec: &str) -> Vec<String> {
        if spec.starts_with('.') {
            let target = join_posix(dirname(importer), spec);
            let mut files = owned(self.by_bare_path.get(&target));
            files.extend(owned(self.by_bare_path.get(&format!("{target}/index"))));
            return files;
        }
        let generic = self.input.generic_files.contains(importer);
        let cache_key = (generic, spec.to_string());
        if let Some(cached) = self.alias_cache.borrow().get(&cache_key) {
            return cached.clone();
        }
        let tail = ["@/", "~/", "#/"]
            .iter()
            .find_map(|p| spec.strip_prefix(p))
            .unwrap_or(spec);
        let mut found = Vec::new();
        // a bare package name (`express`) is no path, except in languages that import modules by name
        if tail != spec || spec.contains('/') || generic {
            for bare in &self.bare_order {
                let hit = bare == tail
                    || bare.ends_with(&format!("/{tail}"))
                    || bare.ends_with(&format!("/{tail}/index"))
                    || (generic && bare.ends_with(&format!("/{tail}/__init__")));
                if hit {
                    found.extend(owned(self.by_bare_path.get(bare)));
                }
            }
        }
        self.alias_cache
            .borrow_mut()
            .insert(cache_key, found.clone());
        found
    }
}
