//! The hub data format: serde types with the JSON field names of engine/types.ts and
//! engine/graph/*.ts, the top-level field table of src/format.ts, and the index validator.
use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};
use std::collections::BTreeMap;

pub const FORMAT_VERSION: &str = "1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Loc {
    pub file: String,
    pub line: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Symbol {
    pub id: String,
    pub kind: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    pub signature: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default)]
    pub attributes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attr_args: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    pub loc: Loc,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Call {
    pub from: String,
    pub to: String,
    pub resolution: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Feature {
    pub code: String,
    pub module: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Endpoint {
    pub verb: String,
    pub route: String,
    pub controller: String,
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sends: Option<String>,
    pub feature: String,
    pub loc: Loc,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Handler {
    pub request: String,
    pub handler: String,
    pub kind: String,
    pub feature: String,
    pub loc: Loc,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Service {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface: Option<String>,
    pub class: String,
    #[serde(default)]
    pub deps: Vec<String>,
    #[serde(default)]
    pub methods: Vec<String>,
    pub module: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    pub loc: Loc,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prop {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entity {
    pub table: String,
    pub module: String,
    #[serde(default)]
    pub props: Vec<Prop>,
    pub loc: Loc,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Migration {
    pub date: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    pub name: String,
    #[serde(default)]
    pub statements: Vec<String>,
    pub loc: Loc,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub code: String,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestFile {
    pub file: String,
    pub module: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Commit {
    pub hash: String,
    pub date: String,
    pub author: String,
    pub message: String,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub jira: Vec<String>,
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocChunk {
    pub file: String,
    pub heading: String,
    pub text: String,
    #[serde(default)]
    pub features: Vec<String>,
    pub loc: Loc,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Warning {
    pub file: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GFile {
    pub path: String,
    pub language: String,
    pub hash: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GSymbol {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub qualified: String,
    pub file: String,
    pub line: u32,
    pub end_line: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub module: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GEdge {
    pub src: String,
    pub dst: String,
    pub kind: String,
    pub confidence: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GRoute {
    pub verb: String,
    pub path: String,
    pub handler: String,
    pub framework: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GEntity {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
    pub file: String,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GFlow {
    pub id: String,
    pub label: String,
    pub entry: String,
    pub terminal: String,
    pub kind: String,
    #[serde(default)]
    pub steps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GUnresolved {
    pub symbol: String,
    pub cause: String,
    pub count: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GContract {
    pub role: String,
    pub verb: String,
    pub path: String,
    pub symbol: String,
}

/// Code graph; every list reads as empty when absent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Graph {
    #[serde(default)]
    pub files: Vec<GFile>,
    #[serde(default)]
    pub symbols: Vec<GSymbol>,
    #[serde(default)]
    pub edges: Vec<GEdge>,
    #[serde(default)]
    pub routes: Vec<GRoute>,
    #[serde(default)]
    pub entities: Vec<GEntity>,
    #[serde(default)]
    pub flows: Vec<GFlow>,
    #[serde(default)]
    pub unresolved: Vec<GUnresolved>,
    #[serde(default)]
    pub contracts: Vec<GContract>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiscoveryNode {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub community: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub degree: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiscoveryEdge {
    pub src: String,
    pub dst: String,
    pub relation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<String>,
    /// A JSON number kept as written (1 stays 1, not 1.0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<Number>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiscoveryCommunity {
    pub id: u32,
    pub label: String,
    pub cohesion: Number,
    pub node_count: u32,
    #[serde(default)]
    pub top_nodes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiscoveryGraph {
    pub version: u32,
    pub producer: String,
    pub hub_threshold: Number,
    pub nodes: Vec<DiscoveryNode>,
    pub edges: Vec<DiscoveryEdge>,
    pub communities: Vec<DiscoveryCommunity>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexJson {
    pub engine_version: String,
    pub repo: String,
    pub branch: String,
    pub commit: String,
    #[serde(default)]
    pub ancestors: Vec<String>,
    #[serde(default)]
    pub indexed_at: String,
    #[serde(default)]
    pub conventions: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub features: Vec<Feature>,
    #[serde(default)]
    pub endpoints: Vec<Endpoint>,
    #[serde(default)]
    pub handlers: Vec<Handler>,
    #[serde(default)]
    pub services: Vec<Service>,
    #[serde(default)]
    pub entities: Vec<Entity>,
    #[serde(default)]
    pub migrations: Vec<Migration>,
    #[serde(default)]
    pub reports: Vec<Report>,
    #[serde(default)]
    pub tests: Vec<TestFile>,
    #[serde(default)]
    pub symbols: Vec<Symbol>,
    #[serde(default)]
    pub calls: Vec<Call>,
    #[serde(default)]
    pub commits: Vec<Commit>,
    #[serde(default)]
    pub docs: Vec<DocChunk>,
    #[serde(default)]
    pub warnings: Vec<Warning>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph: Option<Graph>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discovery_graph: Option<DiscoveryGraph>,
}

/// A top-level field of one kind of data; `required` means the validator refuses a payload without it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Field {
    pub name: &'static str,
    pub required: bool,
}

const fn req(name: &'static str) -> Field {
    Field {
        name,
        required: true,
    }
}
const fn opt(name: &'static str) -> Field {
    Field {
        name,
        required: false,
    }
}

static FIELDS: [(&str, &[Field]); 6] = [
    (
        "index",
        &[
            req("engine_version"),
            req("repo"),
            req("branch"),
            req("commit"),
            req("ancestors"),
            opt("indexed_at"),
            opt("conventions"),
            opt("files"),
            opt("features"),
            opt("endpoints"),
            opt("handlers"),
            opt("services"),
            opt("entities"),
            opt("migrations"),
            opt("reports"),
            opt("tests"),
            opt("symbols"),
            opt("calls"),
            opt("commits"),
            opt("docs"),
            opt("warnings"),
        ],
    ),
    (
        "work-note",
        &[
            req("project"),
            req("repo"),
            req("branch"),
            req("commit"),
            req("session_id"),
            req("auto"),
            req("dirty"),
            opt("refs"),
            opt("sections"),
            opt("agent"),
        ],
    ),
    (
        "session-note",
        &[
            req("project"),
            req("repo"),
            req("branch"),
            req("commit"),
            req("text"),
        ],
    ),
    (
        "knowledge",
        &[
            req("project"),
            req("kind"),
            req("title"),
            req("body"),
            opt("repo"),
            opt("key"),
            opt("refs"),
            opt("supersedes"),
            opt("status"),
            opt("agent"),
        ],
    ),
    (
        "repo",
        &[
            req("project"),
            req("repo"),
            req("conventions"),
            req("default_branch"),
            req("exclude"),
            opt("origin"),
            opt("local_path"),
            opt("feature_regex"),
            opt("move"),
        ],
    ),
    (
        "document",
        &[
            req("project"),
            req("filename"),
            req("content"),
            opt("encoding"),
            opt("note"),
        ],
    ),
];

/// The top-level fields of each kind of data the hub accepts, in declaration order.
pub fn fields() -> &'static [(&'static str, &'static [Field])] {
    &FIELDS
}

fn is_str(v: &Value, key: &str) -> bool {
    v.get(key).is_some_and(Value::is_string)
}

fn is_num(v: &Value, key: &str) -> bool {
    v.get(key).is_some_and(Value::is_number)
}

fn is_loc(v: Option<&Value>) -> bool {
    v.is_some_and(|l| l.is_object() && is_str(l, "file") && is_num(l, "line"))
}

/// A missing list reads as empty; a present one must hold objects with the required string fields (and `loc`).
fn valid_list(
    x: &Value,
    key: &str,
    required: &[&str],
    has_loc: bool,
    each: impl Fn(&Value) -> bool,
) -> bool {
    match x.get(key) {
        None => true,
        Some(Value::Array(list)) => list.iter().all(|r| {
            r.is_object()
                && required.iter().all(|f| is_str(r, f))
                && (!has_loc || is_loc(r.get("loc")))
                && each(r)
        }),
        Some(_) => false,
    }
}

fn strings(v: Option<&Value>) -> bool {
    v.is_some_and(|a| a.as_array().is_some_and(|a| a.iter().all(Value::is_string)))
}

fn valid_graph(g: &Value) -> bool {
    if !g.is_object() {
        return false;
    }
    let l = |key, req: &[&str], each: &dyn Fn(&Value) -> bool| valid_list(g, key, req, false, each);
    l("files", &["path", "language", "hash"], &|_| true)
        && l(
            "symbols",
            &["id", "kind", "name", "qualified", "file", "module"],
            &|r| is_num(r, "line") && is_num(r, "end_line"),
        )
        && l(
            "edges",
            &["src", "dst", "kind", "confidence", "reason"],
            &|_| true,
        )
        && l("routes", &["verb", "path", "handler", "framework"], &|_| {
            true
        })
        && l("entities", &["id", "name", "file"], &|r| is_num(r, "line"))
        && l(
            "flows",
            &["id", "label", "entry", "terminal", "kind"],
            &|r| strings(r.get("steps")),
        )
        && l("unresolved", &["symbol", "cause"], &|r| is_num(r, "count"))
        && l("contracts", &["role", "verb", "path", "symbol"], &|_| true)
}

fn valid_discovery_graph(d: &Value) -> bool {
    let kinds = [
        "code", "document", "section", "endpoint", "entity", "external",
    ];
    let confidences = ["EXTRACTED", "INFERRED", "AMBIGUOUS"];
    let non_empty = |r: &Value, k: &str| {
        r.get(k)
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
    };
    let uint = |r: &Value, k: &str| r.get(k).is_some_and(Value::is_u64);
    let Some(o) = d.as_object() else { return false };
    let (Some(nodes), Some(edges), Some(communities)) = (
        o.get("nodes").and_then(Value::as_array),
        o.get("edges").and_then(Value::as_array),
        o.get("communities").and_then(Value::as_array),
    ) else {
        return false;
    };
    o.get("version").and_then(Value::as_u64) == Some(1)
        && matches!(
            o.get("producer").and_then(Value::as_str),
            Some("ctxhub-louvain" | "graphify-v1")
        )
        && o.get("hub_threshold")
            .and_then(Value::as_f64)
            .is_some_and(|t| t >= 1.0)
        && nodes.iter().all(|n| {
            n.is_object()
                && non_empty(n, "id")
                && non_empty(n, "label")
                && n.get("file").is_none_or(Value::is_string)
                && n.get("line")
                    .is_none_or(|l| l.as_u64().is_some_and(|l| l >= 1))
                && n.get("kind")
                    .is_none_or(|k| k.as_str().is_some_and(|k| kinds.contains(&k)))
                && uint(n, "community")
                && n.get("degree").is_none_or(Value::is_u64)
        })
        && edges.iter().all(|e| {
            e.is_object()
                && non_empty(e, "src")
                && non_empty(e, "dst")
                && non_empty(e, "relation")
                && e.get("confidence")
                    .is_none_or(|c| c.as_str().is_some_and(|c| confidences.contains(&c)))
                && e.get("weight")
                    .is_none_or(|w| w.as_f64().is_some_and(|w| w > 0.0))
        })
        && communities.iter().all(Value::is_object)
}

/// Checks the shape the server relies on (same rules as `isValidIndex` in src/ingest-rows.ts): header strings,
/// `ancestors` and `files` as strings, every list an array of objects with its required fields and `loc`,
/// optional graph and discovery graph. A missing list is valid and reads as empty.
pub fn is_valid_index(v: &Value) -> bool {
    if !v.is_object() {
        return false;
    }
    let nonempty = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
    };
    if !nonempty("engine_version")
        || !nonempty("repo")
        || !is_str(v, "branch")
        || !is_str(v, "commit")
    {
        return false;
    }
    // Only the index of a folder (no git) has an empty branch and commit: both empty, and no commits.
    let (branch, commit) = (v["branch"].as_str().unwrap(), v["commit"].as_str().unwrap());
    if branch.is_empty() || commit.is_empty() {
        let no_commits = v
            .get("commits")
            .is_none_or(|c| c.as_array().is_some_and(Vec::is_empty));
        if !(branch.is_empty() && commit.is_empty() && no_commits) {
            return false;
        }
    }
    if !strings(v.get("ancestors")) || v.get("files").is_some_and(|f| !strings(Some(f))) {
        return false;
    }
    let ok = |key, req: &[&str], loc| valid_list(v, key, req, loc, |_| true);
    ok("features", &["code"], false)
        && ok("endpoints", &[], true)
        && ok("handlers", &[], true)
        && ok("services", &[], true)
        && ok("entities", &[], true)
        && ok("migrations", &[], true)
        && ok("reports", &[], false)
        && ok("tests", &[], false)
        && ok("symbols", &["id", "kind", "name"], true)
        && ok("calls", &["from", "to"], false)
        && ok("commits", &["hash"], false)
        && ok("docs", &["text"], true)
        && ok("warnings", &[], false)
        && v.get("graph").is_none_or(valid_graph)
        && v.get("discovery_graph").is_none_or(valid_discovery_graph)
}
