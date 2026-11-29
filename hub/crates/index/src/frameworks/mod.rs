//! Framework layer: routes and graph edges that a web framework's conventions imply, read from
//! `ParsedFiles` (parsed symbols plus the source text to scan). Port of engine/graph/entry*.ts and di.ts.
//! A framework detects itself, lists the routes it serves and the edges it adds; decorator, annotation and
//! macro based frameworks implement the same trait.

use crate::csharp::{CsFile, RawCall};
use crate::resolve::{graph_symbols, ParsedFiles};
use crate::route_path::route_key;
use crate::typescript::{TsFile, TsImport};
use ctxhub_core::format::{GEdge, GRoute, GSymbol, Symbol};
use std::collections::{BTreeMap, BTreeSet, HashSet};

pub mod actix;
pub mod aspnet;
pub mod axum;
pub mod di;
pub mod django;
pub mod express;
pub mod fastapi;
pub mod flask;
pub mod hisserver;
pub(crate) mod java;
pub mod mediatr;
pub mod nest;
pub mod next;
pub(crate) mod python;
pub(crate) mod rust;
pub mod rust_services;
pub mod spring;
pub(crate) mod text;

pub trait Framework {
    fn id(&self) -> &'static str;
    fn detect(&self, files: &ParsedFiles) -> bool;
    fn routes(&self, files: &ParsedFiles) -> Vec<GRoute>;
    /// Edges this framework adds; the route frameworks give one `handles_route` edge per route.
    fn edges(&self, files: &ParsedFiles) -> Vec<GEdge> {
        route_edges(&self.routes(files))
    }
}

/// The route frameworks in the order they run: his-server, ASP.NET, NestJS, Express, Next.js.
/// The DI pass is not a route framework; use `di::Di`.
pub fn all() -> Vec<Box<dyn Framework>> {
    vec![
        Box::new(hisserver::HisServer),
        Box::new(aspnet::Aspnet),
        Box::new(nest::Nest),
        Box::new(express::Express),
        Box::new(next::Next),
    ]
}

/// Every route framework the indexer runs: the five of `all()`, then the Python ones (FastAPI, Flask, Django), Spring, then the Rust ones (axum, actix-web).
pub fn every() -> Vec<Box<dyn Framework>> {
    let mut frameworks = all();
    frameworks.extend([
        Box::new(fastapi::FastApi) as Box<dyn Framework>,
        Box::new(flask::Flask),
        Box::new(django::Django),
        Box::new(spring::Spring),
        Box::new(axum::Axum),
        Box::new(actix::Actix),
    ]);
    frameworks
}

/// One `handles_route` edge per route, from its handler symbol to the route key `"<VERB> <path>"`.
pub fn route_edges(routes: &[GRoute]) -> Vec<GEdge> {
    let mut seen = HashSet::new();
    routes
        .iter()
        .filter(|r| seen.insert((r.handler.clone(), route_key(r))))
        .map(|r| GEdge {
            src: r.handler.clone(),
            dst: route_key(r),
            kind: "handles_route".into(),
            confidence: "high".into(),
            reason: "convention".into(),
        })
        .collect()
}

pub(crate) fn is_cs_path(path: &str) -> bool {
    path.ends_with(".cs")
}

pub(crate) fn is_ts_path(path: &str) -> bool {
    let Some(dot) = path.rfind('.') else {
        return false;
    };
    matches!(
        &path[dot..],
        ".ts" | ".tsx" | ".js" | ".jsx" | ".mjs" | ".cjs" | ".mts" | ".cts"
    )
}

/// What the passes read: the parsed files keyed by path, the source text, and the graph symbols.
pub(crate) struct Repo<'a> {
    pub files: &'a ParsedFiles,
    pub symbols: Vec<GSymbol>,
    /// Every C# and TS/JS path, parsed or at least present in `sources`.
    pub paths: BTreeSet<&'a str>,
    cs: BTreeMap<&'a str, &'a CsFile>,
    ts: BTreeMap<&'a str, &'a TsFile>,
    ids: HashSet<&'a str>,
}

impl<'a> Repo<'a> {
    pub fn new(files: &'a ParsedFiles) -> Self {
        let mut cs = BTreeMap::new();
        for f in &files.cs {
            if let Some(s) = f.symbols.first() {
                cs.insert(s.loc.file.as_str(), f);
            }
        }
        let mut ts = BTreeMap::new();
        for f in &files.ts {
            let path = f
                .symbols
                .first()
                .map(|s| s.loc.file.as_str())
                .or_else(|| f.imports.first().map(|i| i.file.as_str()));
            if let Some(p) = path {
                ts.insert(p, f);
            }
        }
        let mut paths: BTreeSet<&str> = files
            .sources
            .keys()
            .map(String::as_str)
            .filter(|p| is_cs_path(p) || is_ts_path(p))
            .collect();
        paths.extend(cs.keys().copied());
        paths.extend(ts.keys().copied());
        let ids = files
            .cs
            .iter()
            .flat_map(|f| &f.symbols)
            .chain(files.ts.iter().flat_map(|f| &f.symbols))
            .map(|s| s.id.as_str())
            .collect();
        Repo {
            files,
            symbols: graph_symbols(files),
            paths,
            cs,
            ts,
            ids,
        }
    }

    pub fn read(&self, path: &str) -> &'a str {
        self.files.sources.get(path).map_or("", String::as_str)
    }

    /// Every source path (parsed or not), for patterns over files such as `schema.prisma`.
    pub fn source_paths(&self) -> impl Iterator<Item = &'a str> {
        self.files.sources.keys().map(String::as_str)
    }

    pub fn cs_paths(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.paths.iter().copied().filter(|p| is_cs_path(p))
    }

    pub fn ts_paths(&self) -> impl Iterator<Item = &'a str> + '_ {
        self.paths.iter().copied().filter(|p| !is_cs_path(p))
    }

    pub fn symbols_in(&self, path: &str) -> &'a [Symbol] {
        match (self.cs.get(path), self.ts.get(path)) {
            (Some(f), _) => &f.symbols,
            (_, Some(f)) => &f.symbols,
            _ => &[],
        }
    }

    pub fn raw_calls_in(&self, path: &str) -> &'a [RawCall] {
        self.cs
            .get(path)
            .map(|f| f.raw_calls.as_slice())
            .unwrap_or_default()
    }

    pub fn imports_in(&self, path: &str) -> &'a [TsImport] {
        self.ts
            .get(path)
            .map(|f| f.imports.as_slice())
            .unwrap_or_default()
    }

    pub fn has_symbol(&self, id: &str) -> bool {
        self.ids.contains(id)
    }
}
