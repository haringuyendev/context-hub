//! axum: `Router::new().route("/p/{id}", get(h).post(g))`, the prefixes `.nest("/api", router)` adds (`.merge(router)` adds none), where the
//! router is a variable, a function that builds one or an inline `Router::new()`. Both `:id` and `{id}` parameters are read. Routes come from the
//! source text and the parsed symbols.

use super::rust::{
    chains, lit, method_calls, routes, rs_files, uses_crate, Call, Item, RsFile, Syntax, Target,
    VERBS,
};
use super::Framework;
use crate::resolve::ParsedFiles;
use ctxhub_core::format::GRoute;
use regex::Regex;
use std::sync::LazyLock;

static ROUTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bRouter\s*(?:::\s*<[^>]*>)?\s*::\s*(?:new|default)\s*\(").unwrap()
});
static PARAM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(\w+)\s*:\s*(?:&\s*(?:mut\s+)?)?Router\b").unwrap());
static FILTER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bMethodFilter\s*::\s*([A-Z]+)").unwrap());

pub struct Axum;

impl Framework for Axum {
    fn id(&self) -> &'static str {
        "axum"
    }

    fn detect(&self, files: &ParsedFiles) -> bool {
        uses_crate(files, "axum")
    }

    fn routes(&self, files: &ParsedFiles) -> Vec<GRoute> {
        let rs = rs_files(files);
        let syntax = Syntax {
            framework: "axum",
            ctors: &[(&ROUTER, false)],
            params: &PARAM,
            items,
        };
        routes(
            &rs,
            &chains(&rs, &syntax),
            &Default::default(),
            syntax.framework,
        )
    }
}

fn items(call: &Call, f: &RsFile) -> Vec<Item> {
    let arg = |i: usize| call.args.get(i).copied();
    match call.name.as_str() {
        "route" => {
            let (Some(path), Some(methods)) = (arg(0).and_then(|r| lit(&f.code, r)), arg(1)) else {
                return Vec::new();
            };
            let handlers = verbs_of(f, methods);
            if handlers.is_empty() {
                Vec::new()
            } else {
                vec![Item::Route { path, handlers }]
            }
        }
        "nest" => match (arg(0).and_then(|r| lit(&f.code, r)), arg(1)) {
            (Some(prefix), Some(target)) => vec![Item::Mount {
                prefix: Some(prefix),
                target: Target::of(&f.code, target),
            }],
            _ => Vec::new(),
        },
        "merge" => arg(0)
            .map(|target| {
                vec![Item::Mount {
                    prefix: None,
                    target: Target::of(&f.code, target),
                }]
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// `get(a).post(b)`, `routing::any(c)`, `on(MethodFilter::GET, d)` as (verb, handler) pairs; a closure is no handler to name.
fn verbs_of(f: &RsFile, range: (usize, usize)) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for call in method_calls(&f.skel, range) {
        let text = |i: usize| {
            call.args
                .get(i)
                .map(|&(a, b)| f.code[a..b].trim().to_string())
        };
        let (verb, handler) = match call.name.as_str() {
            name if VERBS.contains(&name) => (name.to_uppercase(), text(0)),
            "any" => ("ANY".to_string(), text(0)),
            "on" => match text(0).and_then(|m| FILTER.captures(&m).map(|c| c[1].to_string())) {
                Some(verb) => (verb, text(1)),
                None => continue,
            },
            _ => continue,
        };
        if let Some(h) = handler.filter(|h| !h.starts_with('|') && !h.starts_with("move")) {
            out.push((verb, h));
        }
    }
    out
}
