//! Ingest of an [IndexJson] into the unified graph: every list of the index becomes nodes (kind, key below), the calls,
//! graph edges, routes and flows become edges, docs and the summary become chunks, commits feed commit_fts.
//! Mirrors src/ingest.ts, ingest-rows.ts and ingest-graph.ts; the submission wrapper (ancestry, payload files, secrets,
//! engine version) is not here: the caller has already recorded the submission.
//!
//! | source                      | node kind   | key                                  | rows kept in attrs                       |
//! |-----------------------------|-------------|--------------------------------------|------------------------------------------|
//! | files, graph.files          | file        | path                                 | language goes to lang                    |
//! | symbols + graph.symbols     | symbol      | symbol id (merged when both list it) | symbol_kind, signature, body, container… |
//! | endpoints                   | endpoint    | VERB route controller.method         | verb, route, controller, method, sends   |
//! | handlers                    | handler     | handler|request                      | kind, body                               |
//! | services                    | service     | class                                | interface, deps, methods                 |
//! | entities / graph.entities   | entity      | table:<table> / graph entity id      | props / table                            |
//! | migrations, reports, tests  | migration, report, test | date|name, code|file, file | statements                             |
//! | features                    | feature     | code                                 | files                                    |
//! | commits                     | commit      | hash                                 | date, author, message, features, jira…   |
//! | graph.routes                | route       | VERB path handler                    | verb, path, handler, framework           |
//! | graph.flows                 | flow        | flow id                              | entry, terminal, kind, steps             |
//! | graph.contracts             | contract    | role verb path symbol                | role, verb, path, symbol                 |
//!
//! Edges: contains (file -> symbol), calls (index calls), the graph's own edges under their own kinds (calls, injects,
//! uses_entity, handles_route: symbol -> route named "VERB path", ...), step (flow -> symbol, weight = position) and
//! contract_link (consumer -> provider, across repos).
use crate::migrate::DISCOVERY_KEY_PREFIX;
use crate::Store;
use anyhow::{bail, Result};
use ctxhub_core::format::{Graph, IndexJson};
use ctxhub_core::text::{fold_text, split_identifier};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{DefaultHasher, Hasher};

/// What one ingest did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct IngestReport {
    /// Files whose rows were added, changed or removed (nodes without a file do not count).
    pub files_changed: usize,
    /// Nodes the index describes (discovery nodes are not counted: see [crate::ingest_discovery]).
    pub nodes: usize,
    /// Edges written (every edge of the repo-branch is rebuilt on each ingest).
    pub edges: usize,
    /// Rows dropped because an earlier row of the same list had the same (kind, key); the first is kept.
    pub deduped: usize,
    /// Calls and graph edges dropped because an end names no node of the index.
    pub skipped_edges: usize,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct IngestOptions<'a> {
    /// The discovery graph of this repo-branch was converted already (migration): leave the discovery nodes alone and ignore the payload's.
    pub skip_discovery: bool,
    /// Text of summary.md; replaces the repo-branch's summary chunk. None leaves the summary chunk as it is.
    pub summary: Option<&'a str>,
}

/// Ingests with the default options (payload discovery graph included, summary chunk untouched).
pub fn ingest_index(
    store: &Store,
    project_id: i64,
    submission_id: i64,
    idx: &IndexJson,
) -> Result<IngestReport> {
    ingest_index_with(
        store,
        project_id,
        submission_id,
        idx,
        IngestOptions::default(),
    )
}

/// One transaction: nodes are synced per file (a node whose file digest is unchanged keeps its row and id), edges and
/// repo-doc chunks are rebuilt, the contracts of the project are linked again.
pub fn ingest_index_with(
    store: &Store,
    project_id: i64,
    submission_id: i64,
    idx: &IndexJson,
    opts: IngestOptions,
) -> Result<IngestReport> {
    store.write(|c| {
        let tx = c.transaction()?;
        let owner: Option<i64> = tx
            .query_row(
                "SELECT project_id FROM submissions WHERE id = ?1",
                [submission_id],
                |r| r.get(0),
            )
            .optional()?;
        if owner != Some(project_id) {
            bail!("submission {submission_id} is not in project {project_id}");
        }
        let report = ingest_tx(&tx, project_id, submission_id, idx, opts)?;
        tx.commit()?;
        Ok(report)
    })
}

pub(crate) fn rsk_of(project_id: i64, repo: &str, branch: &str) -> String {
    format!("{project_id}|{repo}|{branch}")
}

/// Bounds of every rsk of a project, for `rsk >= ?lo AND rsk < ?hi` (`}` follows `|`). `rsk LIKE 'p|%'` reads the same rows, but
/// SQLite's LIKE ignores case, so it never uses an index on rsk and walked the whole table.
pub(crate) fn project_rsk_bounds(project_id: i64) -> (String, String) {
    (format!("{project_id}|"), format!("{project_id}}}"))
}

#[derive(Default)]
struct Spec {
    kind: &'static str,
    key: String,
    name: String,
    qualified: Option<String>,
    file: Option<String>,
    line: Option<i64>,
    end_line: Option<i64>,
    lang: Option<String>,
    feature: Option<String>,
    module: Option<String>,
    attrs: Map<String, Value>,
    /// Text for node_fts.text (or commit_fts.message).
    text: String,
}

#[derive(Default)]
struct Nodes {
    list: Vec<Spec>,
    index: HashMap<(&'static str, String), usize>,
    /// Graph symbol id -> the index symbol node it was merged into (their ids differ; see build_nodes).
    alias: HashMap<String, usize>,
    deduped: usize,
}

impl Nodes {
    /// Adds a node; a second node with the same (kind, key) is dropped and counted.
    fn add(&mut self, s: Spec) -> usize {
        if let Some(&i) = self.index.get(&(s.kind, s.key.clone())) {
            self.deduped += 1;
            return i;
        }
        self.list.push(s);
        let i = self.list.len() - 1;
        self.index
            .insert((self.list[i].kind, self.list[i].key.clone()), i);
        i
    }
    fn get(&self, kind: &'static str, key: &str) -> Option<usize> {
        let found = self.index.get(&(kind, key.to_string())).copied();
        if kind == "symbol" {
            found.or_else(|| self.alias.get(key).copied())
        } else {
            found
        }
    }
}

struct EdgeSpec {
    src: usize,
    dst: usize,
    kind: String,
    confidence: String,
    reason: Option<String>,
    weight: f64,
}

/// Like Connection::execute but the statement is prepared once per connection: the ingest runs these per row.
pub(crate) fn run(c: &Connection, sql: &str, params: impl rusqlite::Params) -> Result<usize> {
    Ok(c.prepare_cached(sql)?.execute(params)?)
}

fn put(m: &mut Map<String, Value>, k: &str, v: Value) {
    m.insert(k.to_string(), v);
}

fn put_opt(m: &mut Map<String, Value>, k: &str, v: &Option<String>) {
    if let Some(v) = v {
        put(m, k, json!(v));
    }
}

fn nonempty<T>(v: &[T]) -> bool {
    !v.is_empty()
}

fn loc_parts(l: &ctxhub_core::format::Loc) -> (Option<String>, Option<i64>, Option<i64>) {
    (
        Some(l.file.clone()),
        Some(l.line as i64),
        l.end_line.map(|e| e as i64),
    )
}

/// The file a symbol-like id ("path#Qualified" or a bare path) belongs to.
fn file_of_id(id: &str) -> String {
    id.split('#').next().unwrap_or(id).to_string()
}

fn build_nodes(idx: &IndexJson) -> (Nodes, Vec<EdgeSpec>, usize) {
    let mut n = Nodes::default();
    let mut edges: Vec<EdgeSpec> = Vec::new();
    let graph = idx.graph.as_ref();
    let langs: HashMap<&str, &str> = graph
        .map(|g| {
            g.files
                .iter()
                .map(|f| (f.path.as_str(), f.language.as_str()))
                .collect()
        })
        .unwrap_or_default();
    let hashes: HashMap<&str, &str> = graph
        .map(|g| {
            g.files
                .iter()
                .map(|f| (f.path.as_str(), f.hash.as_str()))
                .collect()
        })
        .unwrap_or_default();

    let mut paths: Vec<&str> = idx.files.iter().map(String::as_str).collect();
    paths.extend(
        graph
            .into_iter()
            .flat_map(|g| g.files.iter().map(|f| f.path.as_str())),
    );
    let mut seen_paths: HashSet<&str> = HashSet::new();
    for p in paths.into_iter().filter(|p| seen_paths.insert(p)) {
        let mut attrs = Map::new();
        if let Some(h) = hashes.get(p) {
            put(&mut attrs, "source_hash", json!(h));
        }
        n.add(Spec {
            kind: "file",
            key: p.into(),
            name: p.into(),
            file: Some(p.into()),
            lang: langs.get(p).map(|s| s.to_string()),
            attrs,
            ..Spec::default()
        });
    }

    for s in &idx.symbols {
        let mut attrs = Map::new();
        put(&mut attrs, "symbol_kind", json!(s.kind));
        put(&mut attrs, "signature", json!(s.signature));
        put_opt(&mut attrs, "container", &s.container);
        put_opt(&mut attrs, "body", &s.body);
        if nonempty(&s.attributes) {
            put(&mut attrs, "attributes", json!(s.attributes));
        }
        if let Some(a) = &s.attr_args {
            put(&mut attrs, "attr_args", json!(a));
        }
        let qualified = s
            .container
            .as_ref()
            .map_or_else(|| s.name.clone(), |c| format!("{c}.{}", s.name));
        let (file, line, end_line) = loc_parts(&s.loc);
        let lang = file
            .as_deref()
            .and_then(|f| langs.get(f))
            .map(|l| l.to_string());
        let text = format!("{} {}", s.signature, s.body.as_deref().unwrap_or(""));
        n.add(Spec {
            kind: "symbol",
            key: s.id.clone(),
            name: s.name.clone(),
            qualified: Some(qualified),
            file,
            line,
            end_line,
            lang,
            feature: s.feature.clone(),
            module: s.module.clone(),
            attrs,
            text,
        });
    }

    let Some(g) = graph else {
        return finish(n, edges, idx);
    };
    let from_index: HashSet<String> = idx.symbols.iter().map(|s| s.id.clone()).collect();
    let mut by_qualified: HashMap<String, Vec<String>> = HashMap::new();
    let mut id_file: HashMap<&str, &str> = HashMap::new();
    for s in &idx.symbols {
        let q = s
            .container
            .as_ref()
            .map_or_else(|| s.name.clone(), |c| format!("{c}.{}", s.name));
        by_qualified.entry(q).or_default().push(s.id.clone());
        id_file.insert(&s.id, &s.loc.file);
    }
    let mut graph_seen: HashSet<&str> = HashSet::new();
    for s in &g.symbols {
        if !graph_seen.insert(&s.id) {
            n.deduped += 1;
            continue;
        }
        // A graph symbol whose id is not an index symbol's still is that symbol when the index lists one of its qualified name: the one
        // in the same file, else the only one. Its edges, flows and routes then attach to the index node, with no second node of the name.
        let merged = n
            .get("symbol", &s.id)
            .filter(|_| from_index.contains(&s.id))
            .or_else(|| {
                let ids = by_qualified.get(s.qualified.as_str())?;
                let at = |id: &String| n.get("symbol", id);
                let same_file = ids
                    .iter()
                    .filter(|id| id_file.get(id.as_str()) == Some(&s.file.as_str()))
                    .collect::<Vec<_>>();
                let pick = if same_file.len() == 1 {
                    same_file[0]
                } else if ids.len() == 1 {
                    &ids[0]
                } else {
                    return None;
                };
                let i = at(pick)?;
                n.alias.insert(s.id.clone(), i);
                Some(i)
            });
        match merged {
            Some(i) => {
                // The index row has the signature and body, the graph row the qualified name and summary.
                let spec = &mut n.list[i];
                spec.qualified = Some(s.qualified.clone());
                spec.end_line = Some(s.end_line as i64);
                spec.module.get_or_insert_with(|| s.module.clone());
                if let Some(sum) = &s.summary {
                    put(&mut spec.attrs, "summary", json!(sum));
                    spec.text.push(' ');
                    spec.text.push_str(sum);
                }
            }
            None => {
                let mut attrs = Map::new();
                put(&mut attrs, "symbol_kind", json!(s.kind));
                let text = s.summary.clone().unwrap_or_default();
                put_opt(&mut attrs, "summary", &s.summary);
                n.add(Spec {
                    kind: "symbol",
                    key: s.id.clone(),
                    name: s.name.clone(),
                    qualified: Some(s.qualified.clone()),
                    file: Some(s.file.clone()),
                    line: Some(s.line as i64),
                    end_line: Some(s.end_line as i64),
                    lang: langs.get(s.file.as_str()).map(|l| l.to_string()),
                    module: Some(s.module.clone()),
                    attrs,
                    text,
                    ..Spec::default()
                });
            }
        }
    }
    for e in &g.entities {
        let mut attrs = Map::new();
        put_opt(&mut attrs, "table", &e.table);
        n.add(Spec {
            kind: "entity",
            key: e.id.clone(),
            name: e.name.clone(),
            file: Some(e.file.clone()),
            line: Some(e.line as i64),
            lang: langs.get(e.file.as_str()).map(|l| l.to_string()),
            attrs,
            text: e.table.clone().unwrap_or_default(),
            ..Spec::default()
        });
    }
    // a route belongs to the feature of its handler's file, so a feature of any framework counts its endpoints
    let feature_of_file: HashMap<&str, &str> = idx
        .symbols
        .iter()
        .filter_map(|s| s.feature.as_deref().map(|f| (s.loc.file.as_str(), f)))
        .collect();
    graph_extras(&mut n, &mut edges, g, &feature_of_file);
    finish(n, edges, idx)
}

/// Routes, flows, contracts and the unresolved counts of the graph (after its symbols and entities are nodes).
fn graph_extras(
    n: &mut Nodes,
    edges: &mut Vec<EdgeSpec>,
    g: &Graph,
    feature_of_file: &HashMap<&str, &str>,
) {
    let by_id = |n: &Nodes, id: &str| n.get("symbol", id).or_else(|| n.get("entity", id));
    for r in &g.routes {
        let name = format!("{} {}", r.verb, r.path);
        let mut attrs = Map::new();
        put(&mut attrs, "verb", json!(r.verb));
        put(&mut attrs, "path", json!(r.path));
        put(&mut attrs, "handler", json!(r.handler));
        put(&mut attrs, "framework", json!(r.framework));
        n.add(Spec {
            kind: "route",
            key: format!("{name} {}", r.handler),
            name: name.clone(),
            file: Some(file_of_id(&r.handler)),
            // a route a test sets up (`app.get(...)` in a spec) is no endpoint of the feature
            feature: Some(file_of_id(&r.handler))
                .filter(|f| !ctxhub_core::features::is_test_path(f))
                .and_then(|f| feature_of_file.get(f.as_str()).map(|x| x.to_string())),
            attrs,
            text: r.path.clone(),
            ..Spec::default()
        });
    }
    for f in &g.flows {
        let mut attrs = Map::new();
        put(&mut attrs, "entry", json!(f.entry));
        put(&mut attrs, "terminal", json!(f.terminal));
        put(&mut attrs, "kind", json!(f.kind));
        put(&mut attrs, "steps", json!(f.steps));
        let flow = n.add(Spec {
            kind: "flow",
            key: f.id.clone(),
            name: f.label.clone(),
            file: Some(file_of_id(&f.entry)),
            attrs,
            ..Spec::default()
        });
        for (i, s) in f.steps.iter().enumerate() {
            if let Some(dst) = n.get("symbol", s) {
                edges.push(EdgeSpec {
                    src: flow,
                    dst,
                    kind: "step".into(),
                    confidence: "high".into(),
                    reason: None,
                    weight: i as f64,
                });
            }
        }
    }
    for c in &g.contracts {
        let name = format!("{} {}", c.verb, c.path);
        let mut attrs = Map::new();
        for (k, v) in [
            ("role", &c.role),
            ("verb", &c.verb),
            ("path", &c.path),
            ("symbol", &c.symbol),
        ] {
            put(&mut attrs, k, json!(v));
        }
        n.add(Spec {
            kind: "contract",
            key: format!("{} {name} {}", c.role, c.symbol),
            name,
            file: Some(file_of_id(&c.symbol)),
            attrs,
            text: c.path.clone(),
            ..Spec::default()
        });
    }
    // Calls the graph could not resolve stay on the caller.
    let mut unresolved: BTreeMap<usize, Vec<Value>> = BTreeMap::new();
    for u in &g.unresolved {
        if let Some(i) = by_id(n, &u.symbol) {
            unresolved
                .entry(i)
                .or_default()
                .push(json!({ "cause": u.cause, "count": u.count }));
        }
    }
    for (i, list) in unresolved {
        put(&mut n.list[i].attrs, "unresolved", Value::Array(list));
    }
}

/// The index lists that are not part of the graph, then the edges between nodes.
fn finish(
    mut n: Nodes,
    mut edges: Vec<EdgeSpec>,
    idx: &IndexJson,
) -> (Nodes, Vec<EdgeSpec>, usize) {
    for f in &idx.features {
        let mut attrs = Map::new();
        put(&mut attrs, "files", json!(f.files));
        n.add(Spec {
            kind: "feature",
            key: f.code.clone(),
            name: f.name.clone().unwrap_or_else(|| f.code.clone()),
            qualified: Some(f.code.clone()),
            module: Some(f.module.clone()),
            feature: Some(f.code.clone()),
            attrs,
            ..Spec::default()
        });
    }
    for e in &idx.endpoints {
        let mut attrs = Map::new();
        for (k, v) in [
            ("verb", &e.verb),
            ("route", &e.route),
            ("controller", &e.controller),
            ("method", &e.method),
        ] {
            put(&mut attrs, k, json!(v));
        }
        put_opt(&mut attrs, "sends", &e.sends);
        let (file, line, end_line) = loc_parts(&e.loc);
        n.add(Spec {
            kind: "endpoint",
            key: format!("{} {} {}.{}", e.verb, e.route, e.controller, e.method),
            name: format!("{} {}", e.verb, e.route),
            qualified: Some(format!("{}.{}", e.controller, e.method)),
            file,
            line,
            end_line,
            feature: Some(e.feature.clone()),
            attrs,
            text: format!("{} {}", e.route, e.sends.as_deref().unwrap_or("")),
            ..Spec::default()
        });
    }
    for h in &idx.handlers {
        let mut attrs = Map::new();
        put(&mut attrs, "kind", json!(h.kind));
        put_opt(&mut attrs, "body", &h.body);
        let (file, line, end_line) = loc_parts(&h.loc);
        n.add(Spec {
            kind: "handler",
            key: format!("{}|{}", h.handler, h.request),
            name: h.handler.clone(),
            qualified: Some(h.request.clone()),
            file,
            line,
            end_line,
            feature: Some(h.feature.clone()),
            attrs,
            text: format!("{} {}", h.request, h.body.as_deref().unwrap_or("")),
            ..Spec::default()
        });
    }
    for s in &idx.services {
        let mut attrs = Map::new();
        put_opt(&mut attrs, "interface", &s.interface);
        put(&mut attrs, "deps", json!(s.deps));
        put(&mut attrs, "methods", json!(s.methods));
        let (file, line, end_line) = loc_parts(&s.loc);
        n.add(Spec {
            kind: "service",
            key: s.class.clone(),
            name: s.class.clone(),
            qualified: s.interface.clone(),
            file,
            line,
            end_line,
            feature: s.feature.clone(),
            module: Some(s.module.clone()),
            attrs,
            text: s.methods.join(" "),
            ..Spec::default()
        });
    }
    for e in &idx.entities {
        let mut attrs = Map::new();
        put(&mut attrs, "props", json!(e.props));
        let (file, line, end_line) = loc_parts(&e.loc);
        let text = e
            .props
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        n.add(Spec {
            kind: "entity",
            key: format!("table:{}", e.table),
            name: e.table.clone(),
            file,
            line,
            end_line,
            module: Some(e.module.clone()),
            attrs,
            text,
            ..Spec::default()
        });
    }
    for m in &idx.migrations {
        let mut attrs = Map::new();
        put(&mut attrs, "date", json!(m.date));
        put(&mut attrs, "statements", json!(m.statements));
        let (file, line, end_line) = loc_parts(&m.loc);
        n.add(Spec {
            kind: "migration",
            key: format!("{}|{}", m.date, m.name),
            name: m.name.clone(),
            file,
            line,
            end_line,
            feature: m.feature.clone(),
            module: m.module.clone(),
            attrs,
            text: m.statements.join(" "),
            ..Spec::default()
        });
    }
    for r in &idx.reports {
        n.add(Spec {
            kind: "report",
            key: format!("{}|{}", r.code, r.file),
            name: r.code.clone(),
            file: Some(r.file.clone()),
            ..Spec::default()
        });
    }
    for t in &idx.tests {
        n.add(Spec {
            kind: "test",
            key: t.file.clone(),
            name: t.file.clone(),
            file: Some(t.file.clone()),
            feature: t.feature.clone(),
            module: Some(t.module.clone()),
            ..Spec::default()
        });
    }
    for c in &idx.commits {
        let mut attrs = Map::new();
        put(&mut attrs, "date", json!(c.date));
        put(&mut attrs, "author", json!(c.author));
        put(&mut attrs, "message", json!(c.message));
        put(&mut attrs, "features", json!(c.features));
        put(&mut attrs, "jira", json!(c.jira));
        put(&mut attrs, "files", json!(c.files));
        let title = c.message.lines().next().unwrap_or("").to_string();
        n.add(Spec {
            kind: "commit",
            key: c.hash.clone(),
            name: title,
            attrs,
            text: c.message.clone(),
            ..Spec::default()
        });
    }

    // Edges from the nodes just made.
    let contains: Vec<(usize, usize)> = n
        .list
        .iter()
        .enumerate()
        .filter(|(_, s)| s.kind == "symbol")
        .filter_map(|(i, s)| Some((n.get("file", s.file.as_deref()?)?, i)))
        .collect();
    for (src, dst) in contains {
        edges.push(EdgeSpec {
            src,
            dst,
            kind: "contains".into(),
            confidence: "high".into(),
            reason: None,
            weight: 1.0,
        });
    }
    let mut skipped = 0;
    // A graph entity shares its id with the class symbol: an edge that names an entity ends at the entity node.
    // A route is addressed by its name "VERB path" (graph edges of kind handles_route end at one).
    let route_by_name: HashMap<&str, usize> = n
        .list
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, s)| s.kind == "route")
        .map(|(i, s)| (s.name.as_str(), i))
        .collect();
    let addressable = |n: &Nodes, id: &str, entity_first: bool| {
        let (symbol, entity) = (n.get("symbol", id), n.get("entity", id));
        (if entity_first {
            entity.or(symbol)
        } else {
            symbol.or(entity)
        })
        .or_else(|| route_by_name.get(id).copied())
    };
    if let Some(g) = &idx.graph {
        for e in &g.edges {
            match (
                addressable(&n, &e.src, false),
                addressable(&n, &e.dst, e.kind == "uses_entity"),
            ) {
                (Some(src), Some(dst)) => edges.push(EdgeSpec {
                    src,
                    dst,
                    kind: e.kind.clone(),
                    confidence: e.confidence.clone(),
                    reason: Some(e.reason.clone()),
                    weight: 1.0,
                }),
                _ => skipped += 1,
            }
        }
    }
    for c in &idx.calls {
        match (
            addressable(&n, &c.from, false),
            addressable(&n, &c.to, false),
        ) {
            (Some(src), Some(dst)) => edges.push(EdgeSpec {
                src,
                dst,
                kind: "calls".into(),
                confidence: c.resolution.clone(),
                reason: None,
                weight: 1.0,
            }),
            _ => skipped += 1,
        }
    }
    (n, edges, skipped)
}

/// Two SipHash lanes (std's DefaultHasher, fixed keys) as a 128-bit change detector. Not a security hash, and its output may
/// differ between Rust releases: the only effect is that the first ingest after an upgrade rewrites every node.
struct Digest(DefaultHasher, DefaultHasher);

impl Digest {
    fn new() -> Digest {
        let mut b = DefaultHasher::new();
        b.write_u8(1);
        Digest(DefaultHasher::new(), b)
    }
    fn update(&mut self, bytes: &[u8]) {
        self.0.write(bytes);
        self.1.write(bytes);
    }
    fn part(&mut self, s: &str) {
        self.update(&(s.len() as u64).to_le_bytes());
        self.update(s.as_bytes());
    }
    fn finish(&self) -> u128 {
        (u128::from(self.0.finish()) << 64) | u128::from(self.1.finish())
    }
}

/// Digest of one node row; `attrs` is its attrs as written to the table.
fn row_digest(s: &Spec, attrs: &str) -> u128 {
    let mut h = Digest::new();
    let opt = |o: Option<&str>| o.map_or_else(|| "\u{0}".to_string(), |v| format!("\u{1}{v}"));
    for part in [
        s.kind,
        &s.key,
        &s.name,
        &opt(s.qualified.as_deref()),
        &opt(s.file.as_deref()),
        &opt(s.lang.as_deref()),
        &opt(s.feature.as_deref()),
        &opt(s.module.as_deref()),
        attrs,
        &s.text,
    ] {
        h.part(part);
    }
    h.part(&format!("{:?}{:?}", s.line, s.end_line));
    h.finish()
}

/// node.file_hash: for a node with a file, the digest of every row that file owns (so a change in any of them marks the
/// file changed); for a node without one, the digest of its own row.
fn file_hashes(nodes: &Nodes, attrs: &[String]) -> Vec<String> {
    let rows: Vec<u128> = nodes
        .list
        .iter()
        .zip(attrs)
        .map(|(s, a)| row_digest(s, a))
        .collect();
    let mut by_file: BTreeMap<&str, Vec<u128>> = BTreeMap::new();
    for (s, r) in nodes.list.iter().zip(&rows) {
        if let Some(f) = &s.file {
            by_file.entry(f).or_default().push(*r);
        }
    }
    let digest: HashMap<&str, String> = by_file
        .into_iter()
        .map(|(f, mut rs)| {
            rs.sort_unstable();
            let mut h = Digest::new();
            rs.iter().for_each(|r| h.update(&r.to_le_bytes()));
            (f, format!("{:032x}", h.finish()))
        })
        .collect();
    nodes
        .list
        .iter()
        .zip(&rows)
        .map(|(s, r)| {
            s.file
                .as_deref()
                .map_or_else(|| format!("{r:032x}"), |f| digest[f].clone())
        })
        .collect()
}

/// Kinds with a row in node_fts; files get a trigram row only and commits their commit_fts row.
fn writes_node_fts(kind: &str) -> bool {
    !matches!(kind, "file" | "commit")
}

fn words(s: &str) -> String {
    let split = split_identifier(s).join(" ");
    fold_text(&format!("{s} {split}"))
}

fn write_fts(tx: &Transaction, id: i64, s: &Spec) -> Result<()> {
    if s.kind == "commit" {
        run(
            tx,
            "INSERT INTO commit_fts(rowid, message) VALUES (?1, ?2)",
            params![id, fold_text(&s.text)],
        )?;
        return Ok(());
    }
    if writes_node_fts(s.kind) {
        let qualified = s.qualified.as_deref().map(words).unwrap_or_default();
        run(
            tx,
            "INSERT INTO node_fts(rowid, name, qualified, text) VALUES (?1, ?2, ?3, ?4)",
            params![id, words(&s.name), qualified, fold_text(&s.text)],
        )?;
    }
    run(
        tx,
        "INSERT INTO node_trigram(rowid, name, file) VALUES (?1, ?2, ?3)",
        params![
            id,
            fold_text(&s.name),
            fold_text(s.file.as_deref().unwrap_or(""))
        ],
    )?;
    // The kind-scoped tables the search reads (see schema.rs): a symbol the index lists carries a signature.
    let indexed_symbol = s.kind == "symbol" && s.attrs.contains_key("signature");
    if indexed_symbol || s.kind == "feature" {
        let table = if s.kind == "feature" {
            "feature_fts"
        } else {
            "symbol_fts"
        };
        let qualified = s.qualified.as_deref().map(words).unwrap_or_default();
        run(
            tx,
            &format!("INSERT INTO {table}(rowid, name, qualified, text) VALUES (?1, ?2, ?3, ?4)"),
            params![id, words(&s.name), qualified, fold_text(&s.text)],
        )?;
    }
    if indexed_symbol || s.kind == "file" {
        let text = if s.kind == "file" {
            s.file.as_deref().unwrap_or("")
        } else {
            &s.name
        };
        run(
            tx,
            "INSERT INTO path_trigram(rowid, text) VALUES (?1, ?2)",
            params![id, fold_text(text)],
        )?;
    }
    Ok(())
}

pub(crate) fn delete_fts(tx: &Transaction, id: i64) -> Result<()> {
    for t in [
        "node_fts",
        "node_trigram",
        "commit_fts",
        "symbol_fts",
        "feature_fts",
        "path_trigram",
    ] {
        run(tx, &format!("DELETE FROM {t} WHERE rowid = ?1"), [id])?;
    }
    Ok(())
}

struct Existing {
    id: i64,
    hash: Option<String>,
    file: Option<String>,
}

/// `CTXHUB_REQ_LOG=1`: the milliseconds one phase of an ingest took, on stderr (phase name and time only).
fn phase_log(name: &str, since: &mut std::time::Instant) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var("CTXHUB_REQ_LOG").is_ok_and(|v| !v.is_empty() && v != "0"))
    {
        eprintln!("ingest {name} {}ms", since.elapsed().as_millis());
    }
    *since = std::time::Instant::now();
}

pub(crate) fn ingest_tx(
    tx: &Transaction,
    project_id: i64,
    submission_id: i64,
    idx: &IndexJson,
    opts: IngestOptions,
) -> Result<IngestReport> {
    let mut clock = std::time::Instant::now();
    let rsk = rsk_of(project_id, &idx.repo, &idx.branch);
    let (nodes, edges, skipped_edges) = build_nodes(idx);
    let attrs_json: Vec<String> = nodes
        .list
        .iter()
        .map(|s| serde_json::to_string(&s.attrs))
        .collect::<Result<_, _>>()?;
    let hashes = file_hashes(&nodes, &attrs_json);
    phase_log("build_nodes", &mut clock);

    let mut existing: HashMap<(String, String), Existing> = HashMap::new();
    {
        let mut q = tx.prepare("SELECT id, kind, key, file_hash, file FROM node WHERE rsk = ?1 AND substr(key, 1, ?2) <> ?3 AND kind <> 'community'")?;
        let mut rows = q.query(params![
            rsk,
            DISCOVERY_KEY_PREFIX.len() as i64,
            DISCOVERY_KEY_PREFIX
        ])?;
        while let Some(r) = rows.next()? {
            existing.insert(
                (r.get(1)?, r.get(2)?),
                Existing {
                    id: r.get(0)?,
                    hash: r.get(3)?,
                    file: r.get(4)?,
                },
            );
        }
    }
    // Every edge of the index nodes is rebuilt: a kept node may point at a node that was just replaced or removed.
    run(tx,
        "DELETE FROM edge WHERE src IN (SELECT id FROM node WHERE rsk = ?1 AND substr(key, 1, ?2) <> ?3)
            OR dst IN (SELECT id FROM node WHERE rsk = ?1 AND substr(key, 1, ?2) <> ?3)",
        params![rsk, DISCOVERY_KEY_PREFIX.len() as i64, DISCOVERY_KEY_PREFIX],
    )?;

    let mut changed_files: HashSet<String> = HashSet::new();
    let mut ids = Vec::with_capacity(nodes.list.len());
    for ((s, hash), attrs) in nodes.list.iter().zip(&hashes).zip(&attrs_json) {
        match existing.remove(&(s.kind.to_string(), s.key.clone())) {
            Some(e) if e.hash.as_deref() == Some(hash) => ids.push(e.id),
            Some(e) => {
                run(tx,
                    "UPDATE node SET name=?2, qualified=?3, file=?4, line=?5, end_line=?6, lang=?7, feature=?8, module=?9, attrs=?10, file_hash=?11 WHERE id=?1",
                    params![e.id, s.name, s.qualified, s.file, s.line, s.end_line, s.lang, s.feature, s.module, attrs, hash],
                )?;
                delete_fts(tx, e.id)?;
                write_fts(tx, e.id, s)?;
                changed_files.extend(s.file.clone().into_iter().chain(e.file));
                ids.push(e.id);
            }
            None => {
                run(tx,
                    "INSERT INTO node(rsk, kind, key, name, qualified, file, line, end_line, lang, feature, module, attrs, file_hash)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                    params![rsk, s.kind, s.key, s.name, s.qualified, s.file, s.line, s.end_line, s.lang, s.feature, s.module, attrs, hash],
                )?;
                let id = tx.last_insert_rowid();
                write_fts(tx, id, s)?;
                changed_files.extend(s.file.clone());
                ids.push(id);
            }
        }
    }
    phase_log("nodes", &mut clock);
    let old_features: Vec<String> = existing
        .keys()
        .filter(|(kind, _)| kind == "feature")
        .map(|(_, key)| key.clone())
        .collect();
    for e in existing.into_values() {
        delete_fts(tx, e.id)?;
        run(tx, "DELETE FROM node WHERE id = ?1", [e.id])?;
        changed_files.extend(e.file);
    }

    let mut edge_rows = 0;
    {
        let mut ins = tx.prepare("INSERT OR IGNORE INTO edge(src, dst, kind, confidence, reason, weight) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
        for e in &edges {
            edge_rows += ins.execute(params![
                ids[e.src],
                ids[e.dst],
                e.kind,
                e.confidence,
                e.reason,
                e.weight
            ])?;
        }
    }

    phase_log("edges", &mut clock);
    replace_chunks(tx, &rsk, submission_id, idx, opts.summary)?;
    phase_log("chunks", &mut clock);
    relink_contracts(tx, project_id)?;
    phase_log("relink_contracts", &mut clock);
    // Before the discovery graph: its nodes are cleared and written again on every ingest and keep their row ids only while
    // they are the last rows of the table.
    crate::community::recompute_in(tx, &rsk)?;
    phase_log("community", &mut clock);
    crate::summary::recompute_in(tx, &rsk)?;
    phase_log("summary", &mut clock);
    if let (false, Some(dg)) = (opts.skip_discovery, &idx.discovery_graph) {
        crate::ingest_discovery::ingest_discovery_tx(tx, &rsk, dg)?;
    }
    phase_log("discovery", &mut clock);
    // The features this index brings, the ones it replaces and the ones its documents name: their search text is written again.
    let mut codes: Vec<String> = old_features;
    codes.extend(idx.features.iter().map(|f| f.code.clone()));
    codes.extend(idx.docs.iter().flat_map(|d| d.features.iter().cloned()));
    codes.sort();
    codes.dedup();
    if !codes.is_empty() {
        crate::feature_search::rebuild_feature_search(tx, project_id, Some(&codes))?;
    }
    Ok(IngestReport {
        files_changed: changed_files.len(),
        nodes: nodes.list.len(),
        edges: edge_rows,
        deduped: nodes.deduped,
        skipped_edges,
    })
}

/// One chunk and its FTS row (rowid = chunk id).
pub(crate) struct NewChunk<'a> {
    pub file: &'a str,
    pub heading: &'a str,
    pub text: &'a str,
    pub features: &'a [String],
    pub line: i64,
}

pub(crate) fn add_chunk(
    c: &Connection,
    rsk: &str,
    submission_id: i64,
    ch: &NewChunk,
    origin: &str,
) -> Result<()> {
    run(
        c,
        "INSERT INTO chunk(rsk, file, heading, text, features, line, origin, submission_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![rsk, ch.file, ch.heading, ch.text, json!(ch.features).to_string(), ch.line, origin, submission_id],
    )?;
    run(
        c,
        "INSERT INTO chunk_fts(rowid, text, heading) VALUES (?1, ?2, ?3)",
        params![c.last_insert_rowid(), ch.text, ch.heading],
    )?;
    Ok(())
}

/// The repo-doc chunks of this repo-branch are replaced by the index's docs; when a summary is given it is added as a
/// summary chunk of this submission (older submissions keep theirs; a second ingest of the same submission replaces it).
/// Note, document and knowledge chunks of the same rsk stay.
fn replace_chunks(
    tx: &Transaction,
    rsk: &str,
    submission_id: i64,
    idx: &IndexJson,
    summary: Option<&str>,
) -> Result<()> {
    run(tx, "DELETE FROM chunk_fts WHERE rowid IN (SELECT id FROM chunk WHERE rsk = ?1 AND origin = 'repo-doc')", [rsk])?;
    run(
        tx,
        "DELETE FROM chunk WHERE rsk = ?1 AND origin = 'repo-doc'",
        [rsk],
    )?;
    for d in &idx.docs {
        add_chunk(
            tx,
            rsk,
            submission_id,
            &NewChunk {
                file: &d.file,
                heading: &d.heading,
                text: &d.text,
                features: &d.features,
                line: d.loc.line as i64,
            },
            "repo-doc",
        )?;
    }
    if let Some(text) = summary {
        run(tx, "DELETE FROM chunk_fts WHERE rowid IN (SELECT id FROM chunk WHERE rsk = ?1 AND origin = 'summary' AND submission_id = ?2)", params![rsk, submission_id])?;
        run(
            tx,
            "DELETE FROM chunk WHERE rsk = ?1 AND origin = 'summary' AND submission_id = ?2",
            params![rsk, submission_id],
        )?;
        add_chunk(
            tx,
            rsk,
            submission_id,
            &NewChunk {
                file: "summary.md",
                heading: "",
                text,
                features: &[],
                line: 1,
            },
            "summary",
        )?;
    }
    Ok(())
}

/// Two paths split at `/` match when they have as many segments and each pair is equal or one side is `{}`.
fn segments_match(x: &[&str], y: &[&str]) -> bool {
    x.len() == y.len()
        && x.iter()
            .zip(y)
            .all(|(s, t)| s == t || *s == "{}" || *t == "{}")
}

/// Rebuilds the contract_link edges of one project: a consumer contract links to the provider contracts of other repos
/// with the same verb and path (reason "exact", confidence "high"); only when none matches exactly does it link by "{}"
/// segments (reason "param", confidence "low"). A repo never links to itself and nothing links across projects.
pub fn relink_contracts(c: &Connection, project_id: i64) -> Result<()> {
    let (lo, hi) = project_rsk_bounds(project_id);
    c.execute("DELETE FROM edge WHERE kind = 'contract_link' AND src IN (SELECT id FROM node WHERE kind = 'contract' AND rsk >= ?1 AND rsk < ?2)", [&lo, &hi])?;
    type Contract = (i64, String, String, String, String); // id, role, verb, path, repo
    let mut rows: Vec<Contract> = Vec::new();
    let mut q = c.prepare(
        "SELECT id, rsk, attrs FROM node WHERE kind = 'contract' AND rsk >= ?1 AND rsk < ?2 ORDER BY id",
    )?;
    let mut r = q.query([&lo, &hi])?;
    while let Some(row) = r.next()? {
        let attrs: Value = serde_json::from_str(&row.get::<_, String>(2)?).unwrap_or(Value::Null);
        let field = |k: &str| {
            attrs
                .get(k)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let rsk: String = row.get(1)?;
        let repo = rsk.split('|').nth(1).unwrap_or("").to_string();
        rows.push((
            row.get(0)?,
            field("role"),
            field("verb"),
            field("path"),
            repo,
        ));
    }
    // Providers by verb, then by exact path and by segment count: a consumer reads only the providers it can link to. Comparing every
    // consumer with every provider of the project (a Vec and two path splits per pair) took 8 s on a project with 13k contracts.
    let mut exact_of: HashMap<(&str, &str), Vec<&Contract>> = HashMap::new();
    type Shaped<'a> = Vec<(&'a Contract, Vec<&'a str>)>; // a provider and its path segments
    let mut by_shape: HashMap<(&str, usize), Shaped> = HashMap::new();
    for p in rows.iter().filter(|r| r.1 == "provider") {
        exact_of.entry((&p.2, &p.3)).or_default().push(p);
        let segs: Vec<&str> = p.3.split('/').collect();
        by_shape
            .entry((&p.2, segs.len()))
            .or_default()
            .push((p, segs));
    }
    let mut ins = c.prepare("INSERT OR IGNORE INTO edge(src, dst, kind, confidence, reason, weight) VALUES (?1, ?2, 'contract_link', ?3, ?4, 1.0)")?;
    for consumer in rows.iter().filter(|r| r.1 == "consumer") {
        let other_repo = |p: &Contract| p.4 != consumer.4;
        let exact: Vec<&Contract> = exact_of
            .get(&(consumer.2.as_str(), consumer.3.as_str()))
            .into_iter()
            .flatten()
            .copied()
            .filter(|p| other_repo(p))
            .collect();
        if exact.is_empty() {
            let segs: Vec<&str> = consumer.3.split('/').collect();
            for (p, p_segs) in by_shape
                .get(&(consumer.2.as_str(), segs.len()))
                .into_iter()
                .flatten()
            {
                if other_repo(p) && segments_match(p_segs, &segs) {
                    ins.execute(params![consumer.0, p.0, "low", "param"])?;
                }
            }
        } else {
            for p in exact {
                ins.execute(params![consumer.0, p.0, "high", "exact"])?;
            }
        }
    }
    Ok(())
}
