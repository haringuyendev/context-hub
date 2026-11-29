//! Django: `path()`, `re_path()` and `url()` entries of `urlpatterns`, the `include("app.urls")` prefixes above them, and the view each
//! entry names: a function (verbs from `@require_GET`, `@require_http_methods`, `@api_view`, else ANY) or a class-based
//! view's `get`/`post`... methods. Routes are read from source text and the parsed symbols.

use super::python::{
    balanced, decorated, imports_package, module_stem, py_files, py_normalize, quoted, str_lit,
    Args, Decorated, PyFile,
};
use super::text::dedupe;
use super::Framework;
use crate::resolve::{dirname, ParsedFiles};
use crate::route_path::join;
use ctxhub_core::format::{GRoute, Symbol};
use regex::Regex;
use std::sync::LazyLock;

const MAX_DEPTH: usize = 8;
const VIEW_METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];

static ENTRY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)(?:^|[^\w.])(path|re_path|url)[ \t]*\(").unwrap());
static INCLUDE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^include\s*\(\s*\(?\s*["']([^"']+)["']"#).unwrap());
static AS_VIEW: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^([\w.]+)\.as_view\b").unwrap());
static PLAIN_REF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\w.]+$").unwrap());
static NAMED_GROUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(\?P<\w+>[^)]*\)").unwrap());

enum Target {
    Include(String),
    View(String),
}

struct Entry<'a> {
    file: &'a PyFile<'a>,
    route: String,
    target: Target,
}

/// `^items/(?P<id>\d+)/$` as `items/{}/`.
fn regex_route(raw: &str) -> String {
    NAMED_GROUP
        .replace_all(raw.trim_start_matches('^').trim_end_matches('$'), "{}")
        .into_owned()
}

fn entries<'a>(py: &'a [PyFile<'a>]) -> Vec<Entry<'a>> {
    let mut out = Vec::new();
    for file in py.iter().filter(|f| f.text.contains("urlpatterns")) {
        for hit in ENTRY.captures_iter(file.text) {
            let Some((inner, _)) = balanced(file.text, hit.get(0).unwrap().end() - 1) else {
                continue;
            };
            let args = Args::parse(inner);
            let Some(route) = args.pos.first().and_then(|r| str_lit(r)) else {
                continue;
            };
            let Some(view) = args
                .pos
                .get(1)
                .map(String::as_str)
                .or_else(|| args.kw("view"))
            else {
                continue;
            };
            let route = if &hit[1] == "path" {
                route
            } else {
                regex_route(&route)
            };
            let target = match INCLUDE.captures(view) {
                Some(inc) => Target::Include(inc[1].to_string()),
                None if view.starts_with("include") => continue,
                None => Target::View(view.to_string()),
            };
            out.push(Entry {
                file,
                route,
                target,
            });
        }
    }
    out
}

/// The urls file an `include("items.urls")` names, when exactly one file has that module path.
fn included_file<'a>(py: &'a [PyFile<'a>], module: &str) -> Option<&'a str> {
    let rel = format!("{}.py", module.replace('.', "/"));
    let tail = format!("/{rel}");
    let found: Vec<&str> = py
        .iter()
        .map(|f| f.path)
        .filter(|p| *p == rel || p.ends_with(&tail))
        .collect();
    (found.len() == 1).then(|| found[0])
}

/// Prefixes a urls file is reached through: its includers' prefixes plus the include route; a root file has "".
fn prefixes(
    entries: &[Entry],
    includes: &[(usize, &str)],
    file: &str,
    depth: usize,
) -> Vec<String> {
    let above: Vec<usize> = includes
        .iter()
        .filter(|(_, target)| *target == file)
        .map(|(i, _)| *i)
        .collect();
    if above.is_empty() || depth >= MAX_DEPTH {
        return vec![String::new()];
    }
    above
        .iter()
        .flat_map(|&i| {
            prefixes(entries, includes, entries[i].file.path, depth + 1)
                .into_iter()
                .map(move |p| join(&[&p, &entries[i].route]))
        })
        .collect()
}

fn module_path(path: &str) -> String {
    path.strip_suffix(".py").unwrap_or(path).replace('/', ".")
}

/// Whether the urls file imports the module of `candidate` (`from items import views`, `from items.views import f`).
fn imported(urls: &PyFile, candidate: &str, qualifier: Option<&str>) -> bool {
    let module = module_path(candidate);
    urls.facts.imports.iter().any(|imp| {
        let m = imp.module.trim_start_matches('.');
        let full = match qualifier {
            Some(q) if imp.names.iter().any(|n| n == q) => format!("{m}.{q}"),
            Some(_) => return false,
            None => m.to_string(),
        };
        !full.is_empty() && (module == full || module.ends_with(&format!(".{full}")))
    })
}

/// The one candidate a reference points at: narrowed by its module qualifier, then by the urls file's imports, then its folder.
fn pick<'a>(
    mut pool: Vec<(&'a PyFile<'a>, &'a Symbol)>,
    qualifier: Option<&str>,
    urls: &PyFile,
) -> Option<(&'a PyFile<'a>, &'a Symbol)> {
    if let Some(q) = qualifier {
        pool.retain(|(f, _)| module_stem(f.path) == q);
    }
    let by_import = |p: &(&PyFile, &Symbol)| imported(urls, p.0.path, qualifier);
    let by_folder = |p: &(&PyFile, &Symbol)| dirname(p.0.path) == dirname(urls.path);
    for narrow in [
        &by_import as &dyn Fn(&(&PyFile, &Symbol)) -> bool,
        &by_folder,
    ] {
        if pool.len() > 1 {
            let kept: Vec<_> = pool.iter().copied().filter(|p| narrow(p)).collect();
            if !kept.is_empty() {
                pool = kept;
            }
        }
    }
    (pool.len() == 1).then(|| pool[0])
}

fn verbs_of(symbol: &Symbol, decorators: &[Decorated]) -> Vec<String> {
    let mut verbs = Vec::new();
    for d in decorators.iter().filter(|d| d.symbol.id == symbol.id) {
        match d.name.rsplit('.').next().unwrap_or("") {
            "require_GET" | "require_safe" => verbs.push("GET".to_string()),
            "require_POST" => verbs.push("POST".to_string()),
            "require_http_methods" | "api_view" => verbs.extend(
                d.args
                    .pos
                    .first()
                    .map(|l| quoted(l))
                    .unwrap_or_default()
                    .iter()
                    .map(|m| m.to_uppercase()),
            ),
            _ => {}
        }
    }
    if verbs.is_empty() {
        verbs.push("ANY".into());
    }
    verbs
}

/// (handler id, verb) pairs of a view expression: `views.read`, `read`, `ItemView.as_view()`.
fn handlers(
    view: &str,
    urls: &PyFile,
    py: &[PyFile],
    decorators: &[Decorated],
) -> Vec<(String, String)> {
    let view = view.trim();
    let split = |r: &str| match r.rsplit_once('.') {
        Some((q, n)) => (q.rsplit('.').next().map(str::to_string), n.to_string()),
        None => (None, r.to_string()),
    };
    if let Some(cls) = AS_VIEW.captures(view) {
        let (qualifier, name) = split(&cls[1]);
        let pool = py
            .iter()
            .flat_map(|f| f.facts.symbols.iter().map(move |s| (f, s)))
            .filter(|(_, s)| s.kind == "class" && s.name == name)
            .collect();
        let Some((file, class)) = pick(pool, qualifier.as_deref(), urls) else {
            return vec![];
        };
        return file
            .facts
            .symbols
            .iter()
            .filter(|s| {
                s.kind == "method"
                    && s.container.as_deref() == Some(class.name.as_str())
                    && VIEW_METHODS.contains(&s.name.as_str())
            })
            .map(|s| (s.id.clone(), s.name.to_uppercase()))
            .collect();
    }
    if !PLAIN_REF.is_match(view) {
        return vec![];
    }
    let (qualifier, name) = split(view);
    let pool = py
        .iter()
        .flat_map(|f| f.facts.symbols.iter().map(move |s| (f, s)))
        .filter(|(_, s)| s.kind == "function" && s.container.is_none() && s.name == name)
        .collect();
    match pick(pool, qualifier.as_deref(), urls) {
        Some((_, func)) => verbs_of(func, decorators)
            .into_iter()
            .map(|v| (func.id.clone(), v))
            .collect(),
        None => vec![],
    }
}

pub struct Django;

impl Framework for Django {
    fn id(&self) -> &'static str {
        "django"
    }

    fn detect(&self, files: &ParsedFiles) -> bool {
        imports_package(files, "django")
    }

    fn routes(&self, files: &ParsedFiles) -> Vec<GRoute> {
        let py = py_files(files);
        let entries = entries(&py);
        let decorators: Vec<Decorated> = py.iter().flat_map(decorated).collect();
        let includes: Vec<(usize, &str)> = entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| match &e.target {
                Target::Include(module) => included_file(&py, module)
                    .filter(|t| *t != e.file.path)
                    .map(|t| (i, t)),
                Target::View(_) => None,
            })
            .collect();
        let mut routes = Vec::new();
        for e in &entries {
            let Target::View(view) = &e.target else {
                continue;
            };
            let found = handlers(view, e.file, &py, &decorators);
            for prefix in prefixes(&entries, &includes, e.file.path, 0) {
                for (handler, verb) in &found {
                    routes.push(GRoute {
                        verb: verb.clone(),
                        path: py_normalize(&join(&[&prefix, &e.route])),
                        handler: handler.clone(),
                        framework: "django".into(),
                    });
                }
            }
        }
        dedupe(routes)
    }
}
