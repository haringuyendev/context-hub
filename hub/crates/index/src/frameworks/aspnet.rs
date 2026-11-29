//! ASP.NET: attribute-routed controllers and minimal API `MapGet`... calls. Port of engine/graph/entry-aspnet.ts.

use super::hisserver::his_server_routes;
use super::{is_cs_path, Framework, Repo};
use crate::conventions::{base_list, normalize_attr, split_top_level};
use crate::resolve::ParsedFiles;
use crate::route_path::{join, line_at, normalize, Arg};
use ctxhub_core::format::{GRoute, GSymbol, Symbol};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

static HTTP_VERB: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^Http(Get|Post|Put|Delete|Patch)$").unwrap());
static CONTROLLER_BASE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(^|\.)Controller(Base)?$").unwrap());
static MAP_CALL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b([A-Za-z_]\w*)\.Map(Get|Post|Put|Delete|Patch)\(\s*").unwrap());
static MAP_GROUP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\b([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\.MapGroup\(\s*"((?:[^"\\])*)""#).unwrap()
});
static STRING_LITERAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^\s*@?"((?:[^"\\]|\\.|"")*)""#).unwrap());
static ATTRIBUTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([\w.]+)\s*(?:\(([\s\S]*)\))?$").unwrap());
static NAMED_ARG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\w+\s*=[^=]").unwrap());
static REST_AFTER_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*,\s*([\s\S]{0,200})").unwrap());
static METHOD_GROUP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([A-Za-z_][\w.]*)\s*[,)]").unwrap());
static DETECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(ControllerBase|ApiController)\b|\.Map(Get|Post|Put|Delete|Patch)\(").unwrap()
});

struct Attr {
    name: String,
    arg: Arg,
}

/// The attribute lists written at `from` (e.g. `[Route("x")] [HttpGet]`), up to the first thing that is not one.
fn attributes_at(text: &str, from: usize) -> Vec<Attr> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = from;
    loop {
        while bytes.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if bytes.get(i) != Some(&b'[') {
            return out;
        }
        let Some(end) = closing_bracket(bytes, i) else {
            return out;
        };
        for part in split_top_level(&text[i + 1..end]) {
            if let Some(hit) = ATTRIBUTE.captures(part.trim()) {
                out.push(Attr {
                    name: normalize_attr(&hit[1]).to_string(),
                    arg: first_arg(hit.get(2).map(|m| m.as_str())),
                });
            }
        }
        i = end + 1;
    }
}

fn closing_bracket(text: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0;
    let mut i = open;
    while i < text.len() {
        match text[i] {
            b'"' => {
                i += 1;
                while i < text.len() && text[i] != b'"' {
                    i += if text[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn first_arg(args: Option<&str>) -> Arg {
    let Some(args) = args.filter(|a| !a.trim().is_empty()) else {
        return Arg::Absent;
    };
    if let Some(lit) = STRING_LITERAL.captures(args) {
        return Arg::Lit(lit[1].to_string());
    }
    // `Name = "x"` only: no positional route
    if NAMED_ARG.is_match(args) {
        Arg::Absent
    } else {
        Arg::Dynamic
    }
}

fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect()
}

fn controller_routes(repo: &Repo, taken: &HashSet<String>) -> Vec<GRoute> {
    let mut routes = Vec::new();
    for file in repo.cs_paths() {
        let text = repo.read(file);
        let starts = line_starts(text);
        let attrs = |s: &Symbol| {
            attributes_at(
                text,
                starts
                    .get((s.loc.line as usize).wrapping_sub(1))
                    .copied()
                    .unwrap_or(0),
            )
        };
        let symbols = repo.symbols_in(file);
        for cls in symbols.iter().filter(|s| s.kind == "class") {
            let class_attrs = attrs(cls);
            let is_controller = class_attrs.iter().any(|a| a.name == "ApiController")
                || base_list(&cls.signature)
                    .iter()
                    .any(|b| CONTROLLER_BASE.is_match(b));
            if !is_controller {
                continue;
            }
            let class_route = class_attrs.iter().find(|a| a.name == "Route");
            if class_route.is_some_and(|a| a.arg == Arg::Dynamic) {
                continue;
            }
            let short = cls.name.strip_suffix("Controller").unwrap_or(&cls.name);
            let cls_path = cls
                .container
                .as_ref()
                .map_or_else(|| cls.name.clone(), |c| format!("{c}.{}", cls.name));
            for m in symbols
                .iter()
                .filter(|s| s.kind == "method" && s.container.as_deref() == Some(cls_path.as_str()))
            {
                let method_attrs = attrs(m);
                let own = method_attrs.iter().find(|a| a.name == "Route");
                for http in method_attrs.iter().filter(|a| HTTP_VERB.is_match(&a.name)) {
                    let method_route = if http.arg == Arg::Absent {
                        own.map_or(&Arg::Absent, |a| &a.arg)
                    } else {
                        &http.arg
                    };
                    if *method_route == Arg::Dynamic || taken.contains(&m.id) {
                        continue;
                    }
                    let template = match method_route.lit() {
                        Some(r) if r.starts_with('/') || r.starts_with("~/") => {
                            r.trim_start_matches('~')[1..].to_string()
                        }
                        method => join(&[
                            class_route.and_then(|a| a.arg.lit()).unwrap_or(""),
                            method.unwrap_or(""),
                        ]),
                    };
                    routes.push(GRoute {
                        verb: HTTP_VERB
                            .captures(&http.name)
                            .map(|c| c[1].to_uppercase())
                            .unwrap_or_default(),
                        path: normalize(
                            &template
                                .replace("[controller]", short)
                                .replace("[action]", &m.name),
                        ),
                        handler: m.id.clone(),
                        framework: "aspnet".into(),
                    });
                }
            }
        }
    }
    routes
}

fn minimal_api_routes(repo: &Repo) -> Vec<GRoute> {
    let mut routes = Vec::new();
    let methods: Vec<&GSymbol> = repo
        .symbols
        .iter()
        .filter(|s| s.kind == "method" || s.kind == "ctor")
        .collect();
    for file in repo.cs_paths() {
        let text = repo.read(file);
        let groups: HashMap<&str, (&str, &str)> = MAP_GROUP
            .captures_iter(text)
            .map(|g| {
                (
                    g.get(1).unwrap().as_str(),
                    (g.get(2).unwrap().as_str(), g.get(3).unwrap().as_str()),
                )
            })
            .collect();
        for call in MAP_CALL.captures_iter(text) {
            let whole = call.get(0).unwrap();
            let after_path = whole.end();
            let window = &text[after_path..floor_boundary(text, after_path + 400)];
            let Some(lit) = STRING_LITERAL.captures(window) else {
                continue;
            };
            if text[after_path..].starts_with('$') {
                continue;
            }
            let after_lit = &text[after_path + lit.get(0).unwrap().end()..];
            let Some(rest) = REST_AFTER_PATH
                .captures(after_lit)
                .map(|c| c.get(1).unwrap().as_str())
            else {
                continue;
            };
            let Some(handler) = handler_of(rest, &methods, file, line_at(text, whole.start()))
            else {
                continue;
            };
            routes.push(GRoute {
                verb: call[2].to_uppercase(),
                path: normalize(&join(&[&prefix_of(&groups, &call[1], 0), &lit[1]])),
                handler,
                framework: "aspnet".into(),
            });
        }
    }
    routes
}

fn prefix_of(groups: &HashMap<&str, (&str, &str)>, name: &str, depth: usize) -> String {
    match groups.get(name) {
        Some((parent, prefix)) if depth < 8 => {
            join(&[&prefix_of(groups, parent, depth + 1), prefix])
        }
        _ => String::new(),
    }
}

/// The largest char boundary of `text` that is at most `index`.
fn floor_boundary(text: &str, index: usize) -> usize {
    let mut i = index.min(text.len());
    while !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// A method group (`Handlers.Get`) is that method; a lambda belongs to the method that maps it.
fn handler_of(expr: &str, methods: &[&GSymbol], file: &str, line: u32) -> Option<String> {
    if let Some(group) = METHOD_GROUP
        .captures(expr)
        .map(|c| c.get(1).unwrap().as_str())
    {
        let name = group.rsplit('.').next().unwrap_or(group);
        let hits: Vec<&&GSymbol> = methods
            .iter()
            .filter(|m| {
                m.name == name
                    && (m.qualified == group || m.qualified.ends_with(&format!(".{group}")))
            })
            .collect();
        let here: Vec<&&GSymbol> = hits.iter().copied().filter(|m| m.file == file).collect();
        let pool = if here.len() == 1 { here } else { hits };
        return (pool.len() == 1).then(|| pool[0].id.clone());
    }
    methods
        .iter()
        .filter(|m| m.file == file && m.line <= line && line <= m.end_line)
        .min_by_key(|m| m.end_line - m.line)
        .map(|m| m.id.clone())
}

pub struct Aspnet;

impl Framework for Aspnet {
    fn id(&self) -> &'static str {
        "aspnet"
    }

    fn detect(&self, files: &ParsedFiles) -> bool {
        files
            .sources
            .iter()
            .any(|(f, text)| is_cs_path(f) && DETECT.is_match(text))
    }

    fn routes(&self, files: &ParsedFiles) -> Vec<GRoute> {
        let repo = Repo::new(files);
        let covered: HashSet<String> = his_server_routes(&repo)
            .into_iter()
            .map(|r| r.handler)
            .collect();
        let mut routes = controller_routes(&repo, &covered);
        routes.extend(minimal_api_routes(&repo));
        routes
    }
}
