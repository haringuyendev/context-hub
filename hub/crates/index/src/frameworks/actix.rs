//! actix-web: the route macros (`#[get("/p/{id}")]`, `#[route("/p", method = "GET")]`) on handlers, mounted by `.service(handler)` under the
//! `web::scope("/api")` prefixes above, and the builders `web::resource("/p").route(web::get().to(h))`, `App::route("/p", ..)`,
//! `.configure(f)`. Routes come from the source text and the parsed symbols.

use super::rust::{
    chains, lit, method_calls, routes, rs_files, split_top, uses_crate, Attrs, Call, Item, RsFile,
    Syntax, Target, VERBS,
};
use super::Framework;
use crate::resolve::ParsedFiles;
use crate::route_path::line_at;
use ctxhub_core::format::GRoute;
use regex::Regex;
use std::sync::LazyLock;

static APP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bApp\s*::\s*new\s*\(").unwrap());
static SCOPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bweb\s*::\s*scope\s*\(").unwrap());
static RESOURCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bweb\s*::\s*resource\s*\(").unwrap());
static PARAM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(\w+)\s*:\s*&\s*(?:mut\s+)?(?:\w+\s*::\s*)*ServiceConfig\b").unwrap()
});
static MACRO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"#\[\s*(?:(?:actix_web|actix_web_codegen)\s*::\s*)?(get|post|put|patch|delete|head|options|trace|connect|route)\s*\(").unwrap()
});
static FN_AFTER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bfn\s+(\w+)").unwrap());
static METHOD_KW: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\bmethod\s*=\s*"([A-Za-z]+)""#).unwrap());
static PATH_KW: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\bpath\s*=\s*"([^"]*)""#).unwrap());
static HTTP_METHOD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bMethod\s*::\s*([A-Z]+)").unwrap());

pub struct Actix;

impl Framework for Actix {
    fn id(&self) -> &'static str {
        "actix"
    }

    fn detect(&self, files: &ParsedFiles) -> bool {
        uses_crate(files, "actix_web")
    }

    fn routes(&self, files: &ParsedFiles) -> Vec<GRoute> {
        let rs = rs_files(files);
        let syntax = Syntax {
            framework: "actix",
            ctors: &[(&APP, false), (&SCOPE, true), (&RESOURCE, true)],
            params: &PARAM,
            items,
        };
        routes(&rs, &chains(&rs, &syntax), &macros(&rs), syntax.framework)
    }
}

/// The handlers that carry a route macro, with the (verb, path) pairs it gives.
fn macros(files: &[RsFile]) -> Attrs {
    let mut out = Attrs::new();
    for f in files {
        for m in MACRO.captures_iter(&f.skel) {
            let open = m.get(0).unwrap().end() - 1;
            let Some(close) = super::rust::close_of(&f.skel, open) else {
                continue;
            };
            let args = split_top(&f.skel, open + 1, close, false);
            let path = args.first().and_then(|r| lit(&f.code, *r)).or_else(|| {
                PATH_KW
                    .captures(&f.code[open..close])
                    .map(|c| c[1].to_string())
            });
            let Some(path) = path else { continue };
            let name = &m[1];
            let verbs: Vec<String> = if name == "route" {
                METHOD_KW
                    .captures_iter(&f.code[open..close])
                    .map(|c| c[1].to_uppercase())
                    .collect()
            } else {
                vec![name.to_uppercase()]
            };
            let Some(def) = FN_AFTER.captures_at(&f.skel, close) else {
                continue;
            };
            let line = line_at(&f.code, def.get(1).unwrap().start());
            let Some(symbol) = f.facts.symbols.iter().find(|s| {
                matches!(s.kind.as_str(), "function" | "method")
                    && s.name == def[1]
                    && s.loc.line == line
            }) else {
                continue;
            };
            let list = out.entry(symbol.id.clone()).or_default();
            for verb in verbs {
                list.push((verb, path.clone()));
            }
        }
    }
    out
}

fn items(call: &Call, f: &RsFile) -> Vec<Item> {
    let arg = |i: usize| call.args.get(i).copied();
    match call.name.as_str() {
        "service" | "configure" => arg(0)
            .map(|target| {
                vec![Item::Mount {
                    prefix: None,
                    target: Target::of(&f.code, target),
                }]
            })
            .unwrap_or_default(),
        "route" => {
            // App::route(path, method) and Resource::route(method)
            let (path, methods) = match call.args.len() {
                1 => (Some(String::new()), arg(0)),
                _ => (arg(0).and_then(|r| lit(&f.code, r)), arg(1)),
            };
            match (path, methods) {
                (Some(path), Some(methods)) => verbs_of(f, methods)
                    .map(|handlers| vec![Item::Route { path, handlers }])
                    .unwrap_or_default(),
                _ => Vec::new(),
            }
        }
        "to" => arg(0)
            .map(|h| {
                vec![Item::Route {
                    path: String::new(),
                    handlers: vec![("ANY".to_string(), f.code[h.0..h.1].trim().to_string())],
                }]
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// `web::get().to(h)`, `web::route().to(h)`, `web::method(Method::PUT).to(h)` as one (verb, handler) pair; a closure is no handler to name.
fn verbs_of(f: &RsFile, range: (usize, usize)) -> Option<Vec<(String, String)>> {
    let calls = method_calls(&f.skel, range);
    let first = calls.first()?;
    let verb = match first.name.as_str() {
        name if VERBS.contains(&name) => name.to_uppercase(),
        "route" => "ANY".to_string(),
        "method" => first
            .args
            .first()
            .and_then(|&(a, b)| HTTP_METHOD.captures(&f.code[a..b]))
            .map(|c| c[1].to_string())?,
        _ => return None,
    };
    let to = calls.iter().find(|c| c.name == "to")?;
    let (a, b) = *to.args.first()?;
    let handler = f.code[a..b].trim();
    (!handler.starts_with('|') && !handler.starts_with("move"))
        .then(|| vec![(verb, handler.to_string())])
}
