//! The full index build: walk, parse every file once (in parallel, through the parse cache), run the framework
//! passes over the parsed files, then assemble. Port of engine/build.ts and engine/graph/build.ts.

use crate::assemble::{assemble, Collected, Meta};
use crate::cache::ParseCache;
use crate::calls::resolve_calls;
use crate::contracts::contracts;
use crate::conventions::{
    extract_endpoints, extract_entities, extract_handlers, extract_migration, extract_report,
    extract_services, extract_test,
};
use crate::csharp::CsFile;
use crate::discovery::{build_discovery, normalize_graphify_json};
use crate::docs::{chunk_markdown, feature_names_from_catalog, first_summary_comment};
use crate::entities::entity_graph;
use crate::features::feature_of_path;
use crate::flows::{flows_with_calls, FlowCall};
use crate::folder::{list_folder_files, FOLDER_MAX_FILES};
use crate::frameworks::{
    self,
    actix::Actix,
    axum::Axum,
    di::Di,
    mediatr::Mediatr,
    rust_services::call_edges as rust_call_edges,
    spring::{injection_edges, Spring},
    Framework,
};
use crate::generic::{collect_generic, list_tracked};
use crate::git::{git_info, git_lenient, GitInfo};
use crate::lang::{self, LangSpec};
use crate::resolve::{dirname, graph_symbols, gsymbol, resolve, ParsedFiles};
use crate::tags::{FileFacts, SkipReason};
use crate::typescript::TsFile;
use crate::walk::walk;
use anyhow::{Context, Result};
use ctxhub_core::config::{
    configured_repo_name, load_repo_config, workdir_of, Conventions, CtxhubConfig,
};
use ctxhub_core::format::{GEdge, GFile, GRoute, Graph, IndexJson, Warning};
use rayon::prelude::*;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Instant;

/// Stamped on every index; a cache entry made by another engine version is never read.
pub const ENGINE_VERSION: &str = concat!("rust-", env!("CARGO_PKG_VERSION"));

#[derive(Debug, Clone)]
pub struct BuildOptions {
    pub repo: PathBuf,
    /// Parse every file again instead of reading the cache.
    pub full: bool,
    /// A Graphify `graph.json` (or a discovery graph) to use instead of the built-in clustering.
    pub graph_json: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy)]
pub struct BuildStats {
    /// Files the his-server, generic or folder conventions indexed (the same count as `engine/build.ts`).
    pub files: usize,
    pub ms: u128,
}

static CONTROLLERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(^|/)Controllers/").unwrap());
static TESTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(^|/)HIS\.Tests/").unwrap());

fn is_doc(file: &str) -> bool {
    file.starts_with("docs/") && file.ends_with(".md")
}

/// Index one repository with the parse cache under its workdir. Fails with `SecretFoundError` when the output would carry a secret.
pub fn build_index(opts: &BuildOptions) -> Result<IndexJson> {
    let root = std::path::absolute(&opts.repo)
        .with_context(|| format!("bad repo path {}", opts.repo.display()))?;
    let cache = ParseCache::open(&workdir_of(&root), ENGINE_VERSION, opts.full)?;
    Ok(build_with_cache(opts, &cache)?.0)
}

#[derive(Clone, Copy)]
enum Kind {
    Cs,
    Ts,
    Other(&'static LangSpec),
}

fn kind_of(path: &str) -> Option<Kind> {
    if !crate::walk::is_indexable(path) {
        return None;
    }
    let lang = lang::for_path(path)?;
    Some(match lang.id {
        "csharp" => Kind::Cs,
        "typescript" | "tsx" | "javascript" => Kind::Ts,
        _ => Kind::Other(lang),
    })
}

enum Facts {
    Cs(CsFile),
    Ts(TsFile),
    Other(Result<FileFacts, SkipReason>),
}

struct Parsed {
    path: String,
    language: &'static str,
    /// sha256, first 16 hex chars, of the file's bytes.
    hash: String,
    /// Source text of every file that parsed (empty for one that was skipped).
    text: String,
    /// Set when the file could not be read (it is then parsed as empty).
    unreadable: bool,
    facts: Facts,
}

fn sha16(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn parse_file(root: &Path, cache: &ParseCache, path: &str, kind: Kind) -> Parsed {
    let read = std::fs::read(root.join(path));
    let unreadable = read.is_err();
    let bytes = read.unwrap_or_default();
    let hash = sha16(&bytes);
    let source = || String::from_utf8_lossy(&bytes).into_owned();
    match kind {
        Kind::Cs => {
            let text = source();
            let facts = Facts::Cs(cache.csharp(path, &text));
            Parsed {
                path: path.into(),
                language: "csharp",
                hash,
                text,
                unreadable,
                facts,
            }
        }
        Kind::Ts => {
            let text = source();
            let facts = Facts::Ts(cache.typescript(path, &text));
            Parsed {
                path: path.into(),
                language: "typescript",
                hash,
                text,
                unreadable,
                facts,
            }
        }
        Kind::Other(lang) => {
            let facts = Facts::Other(cache.generic(lang, path, &bytes));
            // the framework passes scan the text of every parsed file, whatever its language
            let text = if matches!(facts, Facts::Other(Ok(_))) {
                source()
            } else {
                String::new()
            };
            Parsed {
                path: path.into(),
                language: lang.id,
                hash,
                text,
                unreadable,
                facts,
            }
        }
    }
}

fn skip_reason(r: &SkipReason) -> &'static str {
    match r {
        SkipReason::TooLarge => "too_large",
        SkipReason::NotUtf8 => "not_utf8",
        SkipReason::ParseFailed => "parse_error",
    }
}

fn read_text(root: &Path, file: &str) -> String {
    String::from_utf8_lossy(&std::fs::read(root.join(file)).unwrap_or_default()).into_owned()
}

/// Tracked files and git metadata; nothing when `root` is not a git work tree.
fn repo_git(
    root: &Path,
    cfg: &CtxhubConfig,
) -> Result<(Option<BTreeSet<String>>, Option<GitInfo>)> {
    if git_lenient(root, &["rev-parse", "--is-inside-work-tree"])
        .1
        .trim()
        != "true"
    {
        return Ok((None, None));
    }
    let tracked = git_lenient(root, &["ls-files", "-z"])
        .1
        .split('\0')
        .filter(|f| !f.is_empty())
        .map(String::from)
        .collect();
    let has_head = git_lenient(root, &["rev-parse", "--verify", "--quiet", "HEAD"]).0;
    Ok((
        Some(tracked),
        if has_head {
            Some(git_info(root, cfg)?)
        } else {
            None
        },
    ))
}

/// Index one repository, reading and filling `cache`; also returns what was counted.
pub fn build_with_cache(
    opts: &BuildOptions,
    cache: &ParseCache,
) -> Result<(IndexJson, BuildStats)> {
    let started = Instant::now();
    let root = std::path::absolute(&opts.repo)
        .with_context(|| format!("bad repo path {}", opts.repo.display()))?;
    let cfg = load_repo_config(&root)?;
    // a folder has no git: no process is started for it
    let (tracked, info) = if cfg.conventions == Conventions::Folder {
        (None, None)
    } else {
        repo_git(&root, &cfg)?
    };

    // the engine's own state is never indexed, whatever the hub's exclude list says
    let mut walk_cfg = cfg.clone();
    walk_cfg.exclude.push(".ctxhub/**".into());

    let mut c = Collected::default();
    let listed: Vec<String>;
    let mut walked: Vec<String> = Vec::new();
    match cfg.conventions {
        Conventions::Folder => {
            let found = list_folder_files(&root, &walk_cfg.exclude, FOLDER_MAX_FILES);
            let (files, docs) = collect_generic(&root, &cfg, &found.into_iter().collect());
            c.files = files.clone();
            c.docs = docs;
            listed = files;
        }
        Conventions::Generic => {
            let set = match &tracked {
                Some(t) => t.clone(),
                None => walk(&root, &walk_cfg, true)?.into_iter().collect(),
            };
            let (files, docs) = collect_generic(&root, &cfg, &set);
            c.files = files.clone();
            c.docs = docs;
            listed = files;
        }
        Conventions::HisServer => {
            walked = walk(&root, &cfg, false)?
                .into_iter()
                .filter(|f| tracked.as_ref().is_none_or(|t| t.contains(f)))
                .collect();
            listed = match &tracked {
                Some(t) => list_tracked(&root, &cfg, t),
                None => walk(&root, &walk_cfg, true)?,
            };
        }
    }

    let mut files = ParsedFiles::default();
    let mut graph_files: Vec<GFile> = Vec::new();
    let mut cs_at: HashMap<String, usize> = HashMap::new();
    if cfg.conventions != Conventions::Folder {
        // every source file is parsed once, in parallel, whatever its language
        let todo: Vec<(&String, Kind)> = listed
            .iter()
            .filter_map(|f| kind_of(f).map(|k| (f, k)))
            .collect();
        let parsed: Vec<Parsed> = todo
            .par_iter()
            .map(|(f, k)| parse_file(&root, cache, f, *k))
            .collect();
        for p in parsed {
            if p.unreadable {
                c.warnings.push(Warning {
                    file: p.path.clone(),
                    reason: "unreadable".into(),
                });
            }
            let mut warn = |w: &Option<Warning>| c.warnings.extend(w.clone());
            graph_files.push(GFile {
                path: p.path.clone(),
                language: p.language.into(),
                hash: p.hash,
            });
            match p.facts {
                Facts::Cs(f) => {
                    warn(&f.warning);
                    cs_at.insert(p.path.clone(), files.cs.len());
                    files.cs.push(f);
                    files.sources.insert(p.path, p.text);
                }
                Facts::Ts(f) => {
                    warn(&f.warning);
                    files.ts.push(f);
                    files.sources.insert(p.path, p.text);
                }
                Facts::Other(Ok(facts)) => {
                    files.sources.insert(p.path.clone(), p.text);
                    files.generic.push((p.path, facts));
                }
                Facts::Other(Err(reason)) => c.warnings.push(Warning {
                    file: p.path,
                    reason: skip_reason(&reason).into(),
                }),
            }
        }
        for f in listed.iter().filter(|f| f.ends_with(".prisma")) {
            files.sources.insert(f.clone(), read_text(&root, f));
        }
        let mut seen = HashSet::new();
        c.warnings
            .retain(|w| seen.insert((w.file.clone(), w.reason.clone())));
    }

    if cfg.conventions == Conventions::HisServer {
        for cs in files.cs.iter_mut() {
            // the feature and module a file's path names are put on its symbols
            if let Some(first) = cs.symbols.first() {
                let place = feature_of_path(&first.loc.file, &cfg);
                for s in cs.symbols.iter_mut() {
                    s.feature = place.feature.clone().or(s.feature.take());
                    s.module = place.module.clone().or(s.module.take());
                }
            }
        }
        collect_his_server(&root, &cfg, &walked, &files, &cs_at, &mut c);
        c.calls = resolve_calls(&files.cs);
    }

    // every convention lists its symbols with signatures; the store's symbol queries need them
    c.symbols = files
        .cs
        .iter()
        .flat_map(|f| f.symbols.iter().cloned())
        .collect();
    c.symbols
        .extend(files.ts.iter().flat_map(|f| f.symbols.iter().cloned()));
    c.symbols.extend(
        files
            .generic
            .iter()
            .flat_map(|(_, f)| f.symbols.iter().cloned()),
    );

    let graph = (cfg.conventions != Conventions::Folder).then(|| build_graph(&files, graph_files));
    let discovery_graph = match &opts.graph_json {
        Some(path) => {
            let text = std::fs::read_to_string(path)
                .with_context(|| format!("cannot read {}", path.display()))?;
            let raw = serde_json::from_str(&text)
                .with_context(|| format!("invalid JSON in {}", path.display()))?;
            Some(normalize_graphify_json(&raw)?)
        }
        None => build_discovery(graph.as_ref(), &c.docs, &listed),
    };

    let stats_files = c.files.len();
    let meta = Meta {
        engine_version: ENGINE_VERSION.into(),
        // the enrolled name wins over the git-derived one
        repo: configured_repo_name(&root)?
            .or_else(|| info.as_ref().map(|i| i.repo.clone()))
            .unwrap_or_else(|| cfg.repo.clone()),
        branch: info.as_ref().map(|i| i.branch.clone()).unwrap_or_default(),
        commit: info.as_ref().map(|i| i.commit.clone()).unwrap_or_default(),
        ancestors: info
            .as_ref()
            .map(|i| i.ancestors.clone())
            .unwrap_or_default(),
        commits: info.map(|i| i.commits).unwrap_or_default(),
        files: listed,
        graph,
        discovery_graph,
    };
    let index = assemble(c, &cfg, meta)?;
    Ok((
        index,
        BuildStats {
            files: stats_files,
            ms: started.elapsed().as_millis(),
        },
    ))
}

/// C# / SQL / report / docs extraction following the his-server convention.
fn collect_his_server(
    root: &Path,
    cfg: &CtxhubConfig,
    walked: &[String],
    files: &ParsedFiles,
    cs_at: &HashMap<String, usize>,
    c: &mut Collected,
) {
    for file in walked {
        if file.ends_with(".cs") {
            let Some(&at) = cs_at.get(file) else { continue };
            let cs = &files.cs[at];
            let place = feature_of_path(file, cfg);
            c.endpoints
                .extend(extract_endpoints(file, &cs.symbols, &cs.raw_calls, cfg));
            c.handlers.extend(extract_handlers(file, &cs.symbols, cfg));
            c.services.extend(extract_services(file, &cs.symbols, cfg));
            c.entities.extend(extract_entities(file, &cs.symbols, cfg));
            if TESTS.is_match(file) {
                c.tests.push(extract_test(file, cfg));
            }
            if let Some(feature) = place
                .feature
                .filter(|f| CONTROLLERS.is_match(file) && !c.summary_names.contains_key(f))
            {
                if let Some(summary) = first_summary_comment(
                    files.sources.get(file).map_or("", String::as_str),
                    &cs.symbols,
                ) {
                    c.summary_names.insert(feature, summary);
                }
            }
        } else if file.ends_with(".sql") {
            let sql = read_text(root, file);
            c.migrations.push(extract_migration(file, &sql, cfg));
            c.sql_sources.insert(file.clone(), sql);
        } else if file.ends_with(".repx") {
            c.reports.push(extract_report(file));
        } else if is_doc(file) {
            let text = read_text(root, file);
            c.docs.extend(chunk_markdown(file, &text, cfg));
            // names from an earlier catalog win
            for (code, name) in feature_names_from_catalog(&text, cfg) {
                c.catalog_names.entry(code).or_insert(name);
            }
        } else {
            continue; // markdown outside docs/ and other languages are not indexed here
        }
        c.files.push(file.clone());
    }
}

/// The code graph of the parsed files: files, symbols, edges, routes, entities, flows, unresolved calls, HTTP contracts.
/// The framework passes read `ParsedFiles` through their own view, so each builds it again.
fn build_graph(files: &ParsedFiles, graph_files: Vec<GFile>) -> Graph {
    let mut symbols = graph_symbols(files);
    for (path, facts) in &files.generic {
        symbols.extend(
            facts
                .symbols
                .iter()
                .map(|s| gsymbol(s, dirname(path).to_string())),
        );
    }

    let (call_edges, unresolved) = resolve(files);
    let mut routes: Vec<GRoute> = Vec::new();
    for framework in frameworks::every() {
        if framework.detect(files) {
            routes.extend(framework.routes(files));
        }
    }
    let (entities, entity_edges) = entity_graph(files);
    let spring_edges = if Spring.detect(files) {
        injection_edges(files)
    } else {
        Vec::new()
    };
    // a handler reaches its service through a typed receiver, which the generic calls do not carry
    let rust_edges = if Axum.detect(files) || Actix.detect(files) {
        rust_call_edges(files)
    } else {
        Vec::new()
    };
    // MediatR hops must be in the graph before flows are walked, or a handler's flow stops at the Send call
    let edge_list: Vec<GEdge> = call_edges
        .into_iter()
        .chain(Mediatr.edges(files))
        .chain(frameworks::route_edges(&routes))
        .chain(Di.edges(files))
        .chain(spring_edges)
        .chain(rust_edges)
        .chain(entity_edges)
        .collect();
    let mut seen = HashSet::new();
    let mut edges: Vec<GEdge> = edge_list
        .into_iter()
        .filter(|e| {
            seen.insert((
                e.src.clone(),
                e.dst.clone(),
                e.kind.clone(),
                e.confidence.clone(),
                e.reason.clone(),
            ))
        })
        .collect();

    symbols.sort_by(|a, b| (&a.file, a.line, &a.id).cmp(&(&b.file, b.line, &b.id)));
    edges.sort_by(|a, b| {
        (&a.src, &a.dst, &a.kind, &a.reason).cmp(&(&b.src, &b.dst, &b.kind, &b.reason))
    });
    routes.sort_by(|a, b| (&a.path, &a.verb, &a.handler).cmp(&(&b.path, &b.verb, &b.handler)));
    let mut entities = entities;
    entities.sort_by(|a, b| a.id.cmp(&b.id));
    let mut unresolved = unresolved;
    unresolved.sort_by(|a, b| (&a.symbol, &a.cause).cmp(&(&b.symbol, &b.cause)));

    let mut graph = Graph {
        files: graph_files,
        symbols,
        edges,
        routes,
        entities,
        flows: Vec::new(),
        unresolved,
        contracts: Vec::new(),
    };
    let raw_calls: Vec<FlowCall> = files
        .cs
        .iter()
        .flat_map(|f| &f.raw_calls)
        .chain(files.ts.iter().flat_map(|f| &f.raw_calls))
        .map(FlowCall::from)
        .collect();
    graph.flows = flows_with_calls(&graph, &raw_calls);
    graph.contracts = contracts(files, &graph.routes);
    graph.contracts.sort_by(|a, b| {
        (&a.symbol, &a.role, &a.verb, &a.path).cmp(&(&b.symbol, &b.role, &b.verb, &b.path))
    });
    graph
}
