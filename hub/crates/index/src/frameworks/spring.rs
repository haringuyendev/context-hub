//! Spring MVC and Spring Boot: the routes of `@RestController`/`@Controller` classes (`@RequestMapping` on the class,
//! `@GetMapping`...`@PatchMapping` or `@RequestMapping(method = ...)` on the methods), and the edges injection and
//! Spring Data give: a call through an injected field or constructor parameter goes to the method of that type, a JPA
//! repository belongs to the entity it manages. Read from the annotations and source text of the parsed symbols.

use super::java::{
    has, imports_package, java_entities, java_files, simple_type, split_commas, supertypes,
    Annotation, JavaFile, Super,
};
use super::python::dedupe;
use super::{route_edges, Framework};
use crate::resolve::ParsedFiles;
use crate::route_path::{join, normalize};
use ctxhub_core::format::{GEdge, GRoute, Symbol};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

const CONTROLLERS: [&str; 2] = ["RestController", "Controller"];
const MAPPINGS: [(&str, &str); 5] = [
    ("GetMapping", "GET"),
    ("PostMapping", "POST"),
    ("PutMapping", "PUT"),
    ("DeleteMapping", "DELETE"),
    ("PatchMapping", "PATCH"),
];
const REPOSITORIES: [&str; 8] = [
    "Repository",
    "CrudRepository",
    "ListCrudRepository",
    "PagingAndSortingRepository",
    "ListPagingAndSortingRepository",
    "JpaRepository",
    "MongoRepository",
    "ReactiveCrudRepository",
];
const INJECT_MARKS: [&str; 3] = ["Autowired", "Inject", "Resource"];
const CONSTRUCTOR_MARKS: [&str; 2] = ["RequiredArgsConstructor", "AllArgsConstructor"];
const MAX_IMPLEMENTATIONS: usize = 32;
const NOT_A_TYPE: [&str; 7] = ["return", "throw", "new", "else", "case", "yield", "package"];

static REQUEST_VERB: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(GET|POST|PUT|DELETE|PATCH|HEAD|OPTIONS|TRACE)\b").unwrap());
static FIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^[ \t]*((?:@[\w.]+(?:\([^)\n]*\))?[ \t]*)*)((?:(?:private|protected|public|static|final|transient|volatile)[ \t]+)*)([A-Za-z_][\w.]*(?:<[^;=(){}]*>)?)[ \t]+(\w+)[ \t]*(?:=[^;]*)?;")
        .unwrap()
});
static ANNOTATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"@[\w.]+(?:\([^)]*\))?").unwrap());

pub struct Spring;

impl Framework for Spring {
    fn id(&self) -> &'static str {
        "spring"
    }

    fn detect(&self, files: &ParsedFiles) -> bool {
        imports_package(files, "org.springframework")
    }

    fn routes(&self, files: &ParsedFiles) -> Vec<GRoute> {
        let mut routes = Vec::new();
        for file in java_files(files) {
            for cls in file.facts.symbols.iter().filter(|s| s.kind == "class") {
                let notes = file.annotations(cls);
                if !has(&notes, &CONTROLLERS) {
                    continue;
                }
                let prefixes = notes
                    .iter()
                    .find(|a| a.name == "RequestMapping")
                    .map(|a| a.paths().unwrap_or_default())
                    .unwrap_or_else(|| vec![String::new()]);
                let prefixes = if prefixes.is_empty() {
                    vec![String::new()]
                } else {
                    prefixes
                };
                for method in file.facts.symbols.iter().filter(|m| is_member(m, cls)) {
                    for note in file.annotations(method) {
                        let (Some(verbs), Some(paths)) = (verbs_of(&note), note.paths()) else {
                            continue;
                        };
                        for (prefix, path) in prefixes
                            .iter()
                            .flat_map(|p| paths.iter().map(move |q| (p, q)))
                        {
                            for verb in &verbs {
                                routes.push(GRoute {
                                    verb: verb.clone(),
                                    path: normalize(&join(&[
                                        &placeholders(prefix),
                                        &placeholders(path),
                                    ])),
                                    handler: method.id.clone(),
                                    framework: "spring".into(),
                                });
                            }
                        }
                    }
                }
            }
        }
        dedupe(routes)
    }

    fn edges(&self, files: &ParsedFiles) -> Vec<GEdge> {
        let mut edges = route_edges(&self.routes(files));
        edges.extend(injection_edges(files));
        edges
    }
}

/// A method declared in `cls`, not in a class nested inside it.
fn is_member(method: &Symbol, cls: &Symbol) -> bool {
    method.kind == "method"
        && method.container.as_deref() == Some(cls.name.as_str())
        && method.loc.file == cls.loc.file
        && method.loc.line >= cls.loc.line
        && method.loc.line <= cls.loc.end_line.unwrap_or(u32::MAX)
}

/// The HTTP verbs a mapping annotation stands for; None when the annotation is not a mapping.
fn verbs_of(note: &Annotation) -> Option<Vec<String>> {
    if let Some((_, verb)) = MAPPINGS.iter().find(|(name, _)| *name == note.name) {
        return Some(vec![verb.to_string()]);
    }
    if note.name != "RequestMapping" {
        return None;
    }
    let mut verbs: Vec<String> = note
        .args
        .kw("method")
        .map(|m| {
            REQUEST_VERB
                .find_iter(m)
                .map(|v| v.as_str().to_string())
                .collect()
        })
        .unwrap_or_default();
    if verbs.is_empty() {
        verbs.push("ANY".into());
    }
    Some(verbs)
}

/// `/users/{id:[0-9]{3}}` as `/users/{}`: a variable may hold a regex with braces of its own.
fn placeholders(path: &str) -> String {
    let (mut out, mut depth) = (String::new(), 0usize);
    for c in path.chars() {
        match c {
            '{' => {
                if depth == 0 {
                    out.push_str("{}");
                }
                depth += 1;
            }
            '}' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// One class or interface of the repo, what it extends and the methods it declares.
struct Type<'a> {
    symbol: &'a Symbol,
    supers: Vec<Super>,
    methods: Vec<&'a Symbol>,
}

/// How a class got hold of a field or constructor parameter: its type, and why it counts as injected.
struct Held {
    type_name: String,
    /// `autowired`, `ctor-param`, or None for a field that is only typed.
    injected: Option<&'static str>,
}

/// The edges injection and Spring Data imply, for the Java files of the repo: `calls` from a method to the method it
/// reaches through a typed field or constructor parameter (an interface fans out to its implementations; a Spring Data
/// method the repository inherits goes to the repository itself), `injects` from a class to the type it receives, and
/// `uses_entity` from a repository interface to the entity it manages. A type name two classes share gives no edge.
pub fn injection_edges(files: &ParsedFiles) -> Vec<GEdge> {
    let java = java_files(files);
    let mut types: Vec<Type> = Vec::new();
    for file in &java {
        let supers = supertypes(file.text);
        for s in file
            .facts
            .symbols
            .iter()
            .filter(|s| matches!(s.kind.as_str(), "class" | "interface"))
        {
            let methods = file
                .facts
                .symbols
                .iter()
                .filter(|m| is_member(m, s))
                .collect();
            types.push(Type {
                symbol: s,
                supers: supers.get(&s.name).cloned().unwrap_or_default(),
                methods,
            });
        }
    }
    let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, t) in types.iter().enumerate() {
        by_name.entry(t.symbol.name.as_str()).or_default().push(i);
    }
    let unique = |name: &str| match by_name.get(name).map(Vec::as_slice) {
        Some([one]) => Some(*one),
        _ => None,
    };
    let entities = java_entities(files);
    let edge = |src: &str, dst: &str, kind: &str, reason: &str| GEdge {
        src: src.into(),
        dst: dst.into(),
        kind: kind.into(),
        confidence: "high".into(),
        reason: reason.into(),
    };
    let mut edges: Vec<GEdge> = Vec::new();

    for t in types.iter().filter(|t| is_repository(t)) {
        let repo = t
            .supers
            .iter()
            .find(|s| REPOSITORIES.contains(&s.name.as_str()))
            .unwrap();
        let managed = simple_type(split_commas(&repo.args).first().copied().unwrap_or(""));
        let mut named = entities.iter().filter(|e| e.name == managed);
        if let (Some(entity), None) = (named.next(), named.next()) {
            edges.push(edge(
                &t.symbol.id,
                &entity.id,
                "uses_entity",
                "spring-data-repository",
            ));
        }
    }

    for file in &java {
        let lines: Vec<&str> = file.text.split('\n').collect();
        for cls in file.facts.symbols.iter().filter(|s| s.kind == "class") {
            let held = held_by(file, cls, &lines);
            for h in held.values() {
                if let (Some(reason), Some(target)) = (h.injected, unique(&h.type_name)) {
                    edges.push(edge(&cls.id, &types[target].symbol.id, "injects", reason));
                }
            }
            let own = format!("{}.", cls.id);
            for call in file.facts.calls.iter().filter(|c| c.from.starts_with(&own)) {
                let Some(receiver) = call.receiver.as_deref() else {
                    continue;
                };
                let Some(target) = held
                    .get(receiver.strip_prefix("this.").unwrap_or(receiver))
                    .and_then(|h| unique(&h.type_name))
                else {
                    continue;
                };
                let reached = reached_methods(&types, target, &call.callee);
                if reached.is_empty() && is_repository(&types[target]) {
                    edges.push(edge(
                        &call.from,
                        &types[target].symbol.id,
                        "calls",
                        "spring-data",
                    ));
                }
                edges.extend(
                    reached
                        .into_iter()
                        .map(|id| edge(&call.from, id, "calls", "spring-injection")),
                );
            }
        }
    }
    let mut seen = HashSet::new();
    edges.retain(|e| seen.insert((e.src.clone(), e.dst.clone(), e.kind.clone())));
    edges
}

fn is_repository(t: &Type) -> bool {
    t.symbol.kind == "interface"
        && t.supers
            .iter()
            .any(|s| REPOSITORIES.contains(&s.name.as_str()))
}

/// Ids of the methods called `name` that `target` declares or, when it is an interface, its implementations declare.
fn reached_methods<'a>(types: &[Type<'a>], target: usize, name: &str) -> Vec<&'a str> {
    let declared = |t: &Type<'a>| {
        t.methods
            .iter()
            .filter(|m| m.name == name)
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>()
    };
    let mut found = declared(&types[target]);
    if types[target].symbol.kind == "interface" {
        let wanted = types[target].symbol.name.as_str();
        let implementations = types
            .iter()
            .filter(|t| t.symbol.kind == "class" && t.supers.iter().any(|s| s.name == wanted))
            .take(MAX_IMPLEMENTATIONS);
        for t in implementations {
            found.extend(declared(t));
        }
    }
    found
}

/// The fields of a class and the parameters of its constructor, by name. Method bodies are left out, so a local
/// variable is not mistaken for a field.
fn held_by(file: &JavaFile, cls: &Symbol, lines: &[&str]) -> HashMap<String, Held> {
    let (from, to) = (
        cls.loc.line as usize - 1,
        cls.loc.end_line.unwrap_or(cls.loc.line) as usize,
    );
    let in_method = |n: usize| {
        file.facts.symbols.iter().any(|m| {
            is_member(m, cls)
                && m.loc.line as usize <= n
                && n <= m.loc.end_line.unwrap_or(m.loc.line) as usize
        })
    };
    let members: Vec<&str> = (from..to.min(lines.len()))
        .filter(|&i| !in_method(i + 1))
        .map(|i| lines[i])
        .collect();
    let text = members.join("\n");
    let lombok = has(&file.annotations(cls), &CONSTRUCTOR_MARKS);
    let mut held = HashMap::new();
    for field in FIELD.captures_iter(&text) {
        if NOT_A_TYPE.contains(&&field[3]) {
            continue;
        }
        let marks: Vec<String> = ANNOTATION
            .find_iter(&field[1])
            .map(|a| {
                a.as_str()[1..]
                    .split('(')
                    .next()
                    .unwrap_or("")
                    .rsplit('.')
                    .next()
                    .unwrap_or("")
                    .to_string()
            })
            .collect();
        let injected = if marks.iter().any(|m| INJECT_MARKS.contains(&m.as_str())) {
            Some("autowired")
        } else if lombok && field[2].contains("final") {
            Some("ctor-param")
        } else {
            None
        };
        held.insert(
            field[4].to_string(),
            Held {
                type_name: simple_type(&field[3]),
                injected,
            },
        );
    }
    let ctor = Regex::new(&format!(
        r"(?:^|[^\w.])({})[ \t]*\(([^)]*)\)[ \t]*(?:throws[^{{]*)?\{{",
        regex::escape(&cls.name)
    ))
    .unwrap();
    for hit in ctor.captures_iter(&text) {
        if text[..hit.get(1).unwrap().start()]
            .trim_end()
            .ends_with("new")
        {
            continue;
        }
        let params = ANNOTATION.replace_all(&hit[2], "");
        for param in split_commas(&params)
            .into_iter()
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            let param = param.strip_prefix("final ").unwrap_or(param).trim();
            if let Some((ty, name)) = param.rsplit_once(char::is_whitespace) {
                held.insert(
                    name.trim().to_string(),
                    Held {
                        type_name: simple_type(ty),
                        injected: Some("ctor-param"),
                    },
                );
            }
        }
    }
    held
}
