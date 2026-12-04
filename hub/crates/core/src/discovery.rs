//! The discovery graph: code, docs and their links, clustered into communities. Port of engine/graph/discovery.ts.
//! Clustering is a deterministic Louvain over the undirected weighted graph; a Graphify `graph.json` is
//! normalized into the same shape.

use crate::format::{
    DiscoveryCommunity, DiscoveryEdge, DiscoveryGraph, DiscoveryNode, DocChunk, Graph,
};
use crate::posix::{dirname, join_posix};
use crate::secrets::{redact_lines, scan_secrets};
use anyhow::{bail, Result};
use regex::Regex;
use serde_json::{Number, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

const DEFAULT_HUB_THRESHOLD: u32 = 50;
const VALID_KINDS: [&str; 6] = [
    "code", "document", "section", "endpoint", "entity", "external",
];
const VALID_CONFIDENCE: [&str; 3] = ["EXTRACTED", "INFERRED", "AMBIGUOUS"];

static MD_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[[^\]]+\]\(([^)#\s]+)(?:#([^)\s]+))?\)").unwrap());
static INLINE_CODE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"`([A-Za-z_][A-Za-z0-9_.]{2,80})`").unwrap());
static EXTERNAL_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(https?:|mailto:|#)").unwrap());
static DOC_FILE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\.(md|mdx|txt)$").unwrap());
static LOCATION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^L?(\d+)").unwrap());

fn slugify(s: &str) -> String {
    let folded: String = s
        .nfkd()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .collect::<String>()
        .to_lowercase();
    let slug: String = folded
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if slug.is_empty() {
        "section".into()
    } else {
        slug
    }
}

fn round3(n: f64) -> f64 {
    (n * 1000.0).round() / 1000.0
}

/// A JSON number the way JavaScript writes it: whole values without a fraction.
fn js_number(n: f64) -> Number {
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        Number::from(n as i64)
    } else {
        Number::from_f64(n).unwrap_or_else(|| Number::from(0))
    }
}

pub fn compute_hub_threshold(degrees: &[u32]) -> u32 {
    if degrees.is_empty() {
        return DEFAULT_HUB_THRESHOLD;
    }
    let mut sorted = degrees.to_vec();
    sorted.sort_unstable();
    let idx = (sorted.len() - 1).min((0.99 * (sorted.len() - 1) as f64).floor() as usize);
    DEFAULT_HUB_THRESHOLD.max(sorted[idx])
}

#[derive(Debug, Clone, PartialEq)]
pub struct WeightedEdge {
    pub src: String,
    pub dst: String,
    pub weight: Option<f64>,
}

fn valid_weight(w: Option<f64>) -> Option<f64> {
    w.filter(|w| w.is_finite() && *w > 0.0)
}

/// Neighbours of a node in insertion order (summing floats in a fixed order keeps runs identical).
#[derive(Default)]
struct Adj {
    items: Vec<(usize, f64)>,
    pos: HashMap<usize, usize>,
}

impl Adj {
    fn add(&mut self, k: usize, w: f64) {
        match self.pos.get(&k) {
            Some(&i) => self.items[i].1 += w,
            None => {
                self.pos.insert(k, self.items.len());
                self.items.push((k, w));
            }
        }
    }

    fn degree(&self, self_weight: f64) -> f64 {
        self.items.iter().fold(self_weight, |s, (_, w)| s + w)
    }
}

/// Deterministic Louvain community detection over an undirected weighted graph.
/// Maps node id to a dense community index (0..K-1, largest community first).
pub fn cluster_louvain(node_ids: &[String], edges: &[WeightedEdge]) -> BTreeMap<String, u32> {
    cluster_louvain_at(node_ids, edges, 1.0)
}

/// `cluster_louvain` at a modularity resolution: above 1.0 gives more, smaller communities.
pub fn cluster_louvain_at(
    node_ids: &[String],
    edges: &[WeightedEdge],
    resolution: f64,
) -> BTreeMap<String, u32> {
    let mut unique: Vec<&String> = node_ids
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    unique.sort();
    let n0 = unique.len();
    let mut result = BTreeMap::new();
    if n0 == 0 {
        return result;
    }
    let index: HashMap<&str, usize> = unique
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();

    let mut num_nodes = n0;
    let mut adj: Vec<Adj> = (0..n0).map(|_| Adj::default()).collect();
    let mut self_weight = vec![0.0f64; n0];
    // each original node -> its current super-node
    let mut orig_to_super: Vec<usize> = (0..n0).collect();

    for e in edges {
        let (Some(&u), Some(&v)) = (index.get(e.src.as_str()), index.get(e.dst.as_str())) else {
            continue;
        };
        let w = valid_weight(e.weight).unwrap_or(1.0);
        if u == v {
            self_weight[u] += w;
        } else {
            adj[u].add(v, w);
            adj[v].add(u, w);
        }
    }

    let two_m: f64 = (0..num_nodes).map(|i| adj[i].degree(self_weight[i])).sum();
    if two_m <= 0.0 {
        return unique
            .iter()
            .enumerate()
            .map(|(i, id)| ((*id).clone(), i as u32))
            .collect();
    }

    for _level in 0..10 {
        let k: Vec<f64> = (0..num_nodes)
            .map(|i| adj[i].degree(self_weight[i]))
            .collect();
        let mut comm: Vec<usize> = (0..num_nodes).collect();
        let mut tot = k.clone();

        let mut moved_any = false;
        for _pass in 0..20 {
            let mut moved_in_pass = false;
            for i in 0..num_nodes {
                let (c_old, ki) = (comm[i], k[i]);
                if ki == 0.0 {
                    continue;
                }
                tot[c_old] -= ki;
                let mut neigh: HashMap<usize, f64> = HashMap::new();
                for &(j, w) in &adj[i].items {
                    *neigh.entry(comm[j]).or_insert(0.0) += w;
                }
                let score_of = |c: usize, tot: &[f64]| {
                    neigh.get(&c).copied().unwrap_or(0.0) - resolution * ki * tot[c] / two_m
                };
                let mut c_best = c_old;
                let mut best_score = score_of(c_old, &tot);
                let mut candidates: Vec<usize> = neigh.keys().copied().collect();
                candidates.sort_unstable();
                for c in candidates {
                    if c == c_old {
                        continue;
                    }
                    let s = score_of(c, &tot);
                    if s > best_score + 1e-12 || ((s - best_score).abs() <= 1e-12 && c < c_best) {
                        best_score = s;
                        c_best = c;
                    }
                }
                comm[i] = c_best;
                tot[c_best] += ki;
                if c_best != c_old {
                    moved_in_pass = true;
                    moved_any = true;
                }
            }
            if !moved_in_pass {
                break;
            }
        }
        if !moved_any {
            break;
        }

        // renumber communities densely for contraction
        let mut seen: HashMap<usize, usize> = HashMap::new();
        let mut next_super = vec![0usize; num_nodes];
        for i in 0..num_nodes {
            let len = seen.len();
            next_super[i] = *seen.entry(comm[i]).or_insert(len);
        }
        let next_count = seen.len();
        for s in orig_to_super.iter_mut() {
            *s = next_super[*s];
        }
        if next_count == num_nodes {
            break;
        }

        let mut next_adj: Vec<Adj> = (0..next_count).map(|_| Adj::default()).collect();
        let mut next_self = vec![0.0f64; next_count];
        for u in 0..num_nodes {
            let cu = next_super[u];
            next_self[cu] += self_weight[u];
            for &(v, w) in &adj[u].items {
                let cv = next_super[v];
                if cu == cv {
                    next_self[cu] += w;
                } else {
                    next_adj[cu].add(cv, w);
                }
            }
        }
        adj = next_adj;
        self_weight = next_self;
        num_nodes = next_count;
    }

    // group by final community; largest first, then smallest node id
    let mut members: BTreeMap<usize, Vec<&String>> = BTreeMap::new();
    for (orig, id) in unique.iter().enumerate() {
        members.entry(orig_to_super[orig]).or_default().push(id);
    }
    let mut ordered: Vec<Vec<&String>> = members.into_values().collect();
    ordered.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a[0].cmp(b[0])));
    for (cid, group) in ordered.iter().enumerate() {
        for id in group {
            result.insert((*id).clone(), cid as u32);
        }
    }
    result
}

fn community_summary(
    id: u32,
    members: &[&DiscoveryNode],
    internal_pairs: usize,
) -> DiscoveryCommunity {
    let n = members.len();
    let cohesion = if n <= 1 {
        1.0
    } else {
        round3((2 * internal_pairs) as f64 / (n * (n - 1)) as f64).min(1.0)
    };

    let degree = |m: &DiscoveryNode| m.degree.unwrap_or(0);
    let mut ranked: Vec<&DiscoveryNode> = members
        .iter()
        .copied()
        .filter(|m| m.kind.as_deref() != Some("external"))
        .collect();
    ranked.sort_by(|a, b| {
        degree(b)
            .cmp(&degree(a))
            .then_with(|| a.label.cmp(&b.label))
            .then_with(|| a.id.cmp(&b.id))
    });
    let top: Vec<&DiscoveryNode> = if ranked.is_empty() {
        let mut all = members.to_vec();
        all.sort_by(|a, b| degree(b).cmp(&degree(a)).then_with(|| a.id.cmp(&b.id)));
        all
    } else {
        ranked.clone()
    };
    let top_nodes = top.iter().take(5).map(|m| m.id.clone()).collect();

    // a readable label: the dominant directory segment plus the top one or two node labels
    let mut dir_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for m in &ranked {
        let Some(file) = &m.file else { continue };
        let parts: Vec<&str> = file.split('/').filter(|p| !p.is_empty()).collect();
        if parts.len() > 1 {
            let seg = if parts[0] == "src" || parts[0] == "Features" {
                parts[1]
            } else {
                parts[0]
            };
            *dir_counts.entry(seg).or_insert(0) += 1;
        }
    }
    let top_dir = dir_counts
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(d, c)| (*d, *c));
    let mut label_names: Vec<&str> = Vec::new();
    for m in &top {
        if !label_names.contains(&m.label.as_str()) {
            label_names.push(&m.label);
        }
        if label_names.len() == 2 {
            break;
        }
    }
    let names = if label_names.is_empty() {
        format!("community-{id}")
    } else {
        label_names.join(", ")
    };
    let raw_label = match top_dir {
        Some((dir, count))
            if count >= 2.max(ranked.len().div_ceil(2))
                && !names.to_lowercase().contains(&dir.to_lowercase()) =>
        {
            format!("{dir}: {names}")
        }
        _ => names,
    };
    let label = if raw_label.chars().count() > 80 {
        format!("{}...", raw_label.chars().take(77).collect::<String>())
    } else {
        raw_label
    };

    DiscoveryCommunity {
        id,
        label,
        cohesion: js_number(cohesion),
        node_count: n as u32,
        top_nodes,
    }
}

#[derive(Debug, Clone, Default)]
struct RawNode {
    id: String,
    label: String,
    file: Option<String>,
    line: Option<u32>,
    kind: Option<String>,
    community: Option<u32>,
    degree: Option<u32>,
}

#[derive(Debug, Clone)]
struct RawEdge {
    src: String,
    dst: String,
    relation: String,
    confidence: Option<String>,
    weight: Option<f64>,
}

fn finalize(
    producer: &str,
    node_list: Vec<RawNode>,
    edge_list: Vec<RawEdge>,
    preserve: bool,
    explicit_hub: Option<f64>,
) -> DiscoveryGraph {
    let mut node_map: BTreeMap<String, RawNode> = BTreeMap::new();
    for n in node_list.into_iter().filter(|n| !n.id.is_empty()) {
        node_map.entry(n.id.clone()).or_insert(n);
    }
    // missing endpoints of edges are made up, so no edge dangles
    for e in &edge_list {
        for id in [&e.src, &e.dst] {
            if id.is_empty() || node_map.contains_key(id) {
                continue;
            }
            let kind = if id.starts_with("route:") {
                "endpoint"
            } else if id.starts_with("entity:") {
                "entity"
            } else if id.starts_with("doc:") {
                "document"
            } else {
                "external"
            };
            let label = if kind == "endpoint" || kind == "entity" {
                id[id.find(':').map_or(0, |i| i + 1)..].to_string()
            } else {
                id.clone()
            };
            node_map.insert(
                id.clone(),
                RawNode {
                    id: id.clone(),
                    label,
                    kind: Some(kind.into()),
                    ..RawNode::default()
                },
            );
        }
    }

    // one edge per (src, dst, relation): the heaviest
    let mut seen: HashMap<(String, String, String), RawEdge> = HashMap::new();
    for e in edge_list
        .into_iter()
        .filter(|e| !e.src.is_empty() && !e.dst.is_empty())
    {
        let weight = valid_weight(e.weight).unwrap_or(1.0);
        let key = (e.src.clone(), e.dst.clone(), e.relation.clone());
        if seen
            .get(&key)
            .is_none_or(|prev| weight > prev.weight.unwrap_or(1.0))
        {
            seen.insert(
                key,
                RawEdge {
                    weight: (weight != 1.0).then_some(weight),
                    ..e
                },
            );
        }
    }
    let mut edges: Vec<RawEdge> = seen.into_values().collect();
    edges.sort_by(|a, b| {
        a.src
            .cmp(&b.src)
            .then_with(|| a.dst.cmp(&b.dst))
            .then_with(|| a.relation.cmp(&b.relation))
    });

    // undirected degree over unique neighbour edges (a self-loop counts 1)
    let mut degrees: HashMap<&str, u32> = node_map.keys().map(|k| (k.as_str(), 0)).collect();
    for e in &edges {
        *degrees.entry(&e.src).or_insert(0) += 1;
        if e.src != e.dst {
            *degrees.entry(&e.dst).or_insert(0) += 1;
        }
    }

    let louvain = if preserve && node_map.values().all(|n| n.community.is_some()) {
        None
    } else {
        let ids: Vec<String> = node_map.keys().cloned().collect();
        let weighted: Vec<WeightedEdge> = edges
            .iter()
            .map(|e| WeightedEdge {
                src: e.src.clone(),
                dst: e.dst.clone(),
                weight: e.weight,
            })
            .collect();
        Some(cluster_louvain(&ids, &weighted))
    };

    let nodes: Vec<DiscoveryNode> = node_map
        .values()
        .map(|n| DiscoveryNode {
            id: n.id.clone(),
            label: n.label.clone(),
            file: n.file.clone(),
            line: n.line,
            kind: n.kind.clone(),
            community: louvain
                .as_ref()
                .map_or_else(|| n.community.unwrap_or(0), |l| l[&n.id]),
            degree: Some(
                n.degree
                    .unwrap_or(0)
                    .max(degrees.get(n.id.as_str()).copied().unwrap_or(0)),
            ),
        })
        .collect();

    let community_of: HashMap<&str, u32> =
        nodes.iter().map(|n| (n.id.as_str(), n.community)).collect();
    let mut pairs: HashMap<u32, HashSet<(&str, &str)>> = HashMap::new();
    for e in edges.iter().filter(|e| e.src != e.dst) {
        if let (Some(a), Some(b)) = (
            community_of.get(e.src.as_str()),
            community_of.get(e.dst.as_str()),
        ) {
            if a == b {
                pairs.entry(*a).or_default().insert(if e.src < e.dst {
                    (&e.src, &e.dst)
                } else {
                    (&e.dst, &e.src)
                });
            }
        }
    }
    let mut by_comm: BTreeMap<u32, Vec<&DiscoveryNode>> = BTreeMap::new();
    for n in &nodes {
        by_comm.entry(n.community).or_default().push(n);
    }
    let communities = by_comm
        .iter()
        .map(|(cid, members)| {
            community_summary(*cid, members, pairs.get(cid).map_or(0, HashSet::len))
        })
        .collect();

    let computed = compute_hub_threshold(
        &nodes
            .iter()
            .map(|n| n.degree.unwrap_or(0))
            .collect::<Vec<_>>(),
    ) as f64;
    let hub_threshold = js_number(
        explicit_hub
            .filter(|h| h.is_finite() && *h >= 1.0)
            .unwrap_or(computed),
    );
    let edges = edges
        .into_iter()
        .map(|e| DiscoveryEdge {
            src: e.src,
            dst: e.dst,
            relation: e.relation,
            confidence: e.confidence,
            weight: e.weight.map(js_number),
        })
        .collect();
    DiscoveryGraph {
        version: 1,
        producer: producer.into(),
        hub_threshold,
        nodes,
        edges,
        communities,
    }
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn markdown_links_and_refs(
    doc_file: &str,
    text: &str,
    known_docs: &HashSet<String>,
    symbol_lookup: &HashMap<String, Vec<String>>,
    seen_links: &mut HashSet<String>,
    edges: &mut Vec<RawEdge>,
) {
    let from = format!("doc:{doc_file}");
    let dir = dirname(doc_file);
    let edge = |dst: String, relation: &str, confidence: &str, weight: f64| RawEdge {
        src: from.clone(),
        dst,
        relation: relation.into(),
        confidence: Some(confidence.into()),
        weight: Some(weight),
    };

    // markdown links: [text](target.md) or [text](target.md#anchor)
    for m in MD_LINK.captures_iter(text) {
        let target = &m[1];
        if EXTERNAL_LINK.is_match(target) || (dir == "." && target.starts_with('/')) {
            continue;
        }
        let resolved = if dir == "." {
            join_posix(".", target)
        } else {
            join_posix(dir, target)
        };
        if resolved.is_empty() || resolved.starts_with("../") {
            continue;
        }
        if known_docs.contains(&resolved) && resolved != doc_file {
            let to = format!("doc:{resolved}");
            if seen_links.insert(format!("{from}->{to}")) {
                edges.push(edge(to, "links_to", "EXTRACTED", 1.0));
            }
        }
    }

    // inline code naming codebase symbols uniquely (at most 3 candidates per name)
    let mut seen_refs = HashSet::new();
    for m in INLINE_CODE.captures_iter(text) {
        let key = m[1].to_lowercase();
        if !seen_refs.insert(key.clone()) {
            continue;
        }
        let Some(targets) = symbol_lookup
            .get(&key)
            .filter(|t| !t.is_empty() && t.len() <= 3)
        else {
            continue;
        };
        for dst in targets {
            edges.push(edge(dst.clone(), "documents", "INFERRED", 0.7));
        }
    }
}

/// The baseline discovery graph from the code graph plus markdown docs; `None` when there is nothing to show.
/// `files` are the repo's files: a markdown file with no chunk can still be the target of a link.
pub fn build_discovery(
    graph: Option<&Graph>,
    docs: &[DocChunk],
    files: &[String],
) -> Option<DiscoveryGraph> {
    let mut nodes: Vec<RawNode> = Vec::new();
    let mut edges: Vec<RawEdge> = Vec::new();
    let mut lookup: HashMap<String, Vec<String>> = HashMap::new();
    let mut register = |key: &str, id: &str| {
        let list = lookup.entry(key.to_lowercase()).or_default();
        if !list.iter().any(|i| i == id) {
            list.push(id.to_string());
        }
    };

    if let Some(g) = graph {
        for s in &g.symbols {
            nodes.push(RawNode {
                id: s.id.clone(),
                label: s.name.clone(),
                file: Some(s.file.clone()),
                line: Some(s.line),
                kind: Some("code".into()),
                ..RawNode::default()
            });
            register(&s.name, &s.id);
            if s.qualified != s.name {
                register(&s.qualified, &s.id);
            }
        }
        for e in &g.entities {
            nodes.push(RawNode {
                id: e.id.clone(),
                label: e.name.clone(),
                file: Some(e.file.clone()),
                line: Some(e.line),
                kind: Some("entity".into()),
                ..RawNode::default()
            });
            register(&e.name, &e.id);
        }
        for r in &g.routes {
            nodes.push(RawNode {
                id: format!("route:{}:{}", r.verb, r.path),
                label: format!("{} {}", r.verb, r.path),
                kind: Some("endpoint".into()),
                ..RawNode::default()
            });
        }
        for e in &g.edges {
            let high = e.confidence == "high";
            edges.push(RawEdge {
                src: e.src.clone(),
                dst: e.dst.clone(),
                relation: e.kind.clone(),
                confidence: Some(if high { "EXTRACTED" } else { "INFERRED" }.into()),
                weight: Some(if high { 1.0 } else { 0.6 }),
            });
        }
    }

    // each markdown file gets a document node plus a section node per heading
    let mut docs_by_file: BTreeMap<&str, Vec<&DocChunk>> = BTreeMap::new();
    for d in docs {
        docs_by_file.entry(&d.file).or_default().push(d);
    }
    let known_docs: HashSet<String> = docs_by_file
        .keys()
        .map(|k| k.to_string())
        .chain(files.iter().filter(|f| DOC_FILE.is_match(f)).cloned())
        .collect();
    let mut seen_links = HashSet::new();
    let mut used_sections = HashSet::new();

    for (doc_file, chunks) in &docs_by_file {
        let doc_id = format!("doc:{doc_file}");
        nodes.push(RawNode {
            id: doc_id.clone(),
            label: basename(doc_file).into(),
            file: Some(doc_file.to_string()),
            line: Some(1),
            kind: Some("document".into()),
            ..RawNode::default()
        });
        for chunk in chunks {
            let heading = chunk.heading.trim();
            if !heading.is_empty() && heading != basename(doc_file) {
                let secret = !scan_secrets(heading).is_empty();
                let safe = if secret {
                    redact_lines(heading, |rule| format!("[ctxhub: redacted {rule}]")).text
                } else {
                    heading.to_string()
                };
                let slug = if secret {
                    format!("sec-l{}", chunk.loc.line)
                } else {
                    slugify(heading)
                };
                let mut sec_id = format!("doc:{doc_file}#{slug}");
                if used_sections.contains(&sec_id) {
                    sec_id = format!("{sec_id}-l{}", chunk.loc.line);
                }
                used_sections.insert(sec_id.clone());
                nodes.push(RawNode {
                    id: sec_id.clone(),
                    label: safe,
                    file: Some(doc_file.to_string()),
                    line: Some(chunk.loc.line),
                    kind: Some("section".into()),
                    ..RawNode::default()
                });
                edges.push(RawEdge {
                    src: doc_id.clone(),
                    dst: sec_id,
                    relation: "defines".into(),
                    confidence: Some("EXTRACTED".into()),
                    weight: Some(1.0),
                });
            }
            markdown_links_and_refs(
                doc_file,
                &chunk.text,
                &known_docs,
                &lookup,
                &mut seen_links,
                &mut edges,
            );
        }
    }

    if nodes.is_empty() {
        return None;
    }
    Some(finalize("ctxhub-louvain", nodes, edges, false, None))
}

/// The discovery graph of a code graph and its docs (no repo file list; see `build_discovery`).
/// A graph with nothing in it gives a graph with no nodes.
pub fn discovery_from_graph(g: &Graph, docs: &[DocChunk]) -> DiscoveryGraph {
    build_discovery(Some(g), docs, &[])
        .unwrap_or_else(|| finalize("ctxhub-louvain", vec![], vec![], false, None))
}

fn str_of(v: Option<&Value>) -> Option<&str> {
    v.and_then(Value::as_str)
}

/// A JSON number that is a whole value (`42` and `42.0` alike).
fn int_of(v: Option<&Value>) -> Option<i64> {
    let n = v?.as_number()?;
    n.as_i64().or_else(|| {
        n.as_f64()
            .filter(|f| f.fract() == 0.0 && f.abs() < 9e15)
            .map(|f| f as i64)
    })
}

fn positive_weight(v: Option<&Value>) -> Option<f64> {
    valid_weight(v.and_then(Value::as_f64))
}

fn id_of(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn non_empty(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_string())
}

fn node_kind(v: Option<&Value>) -> Option<String> {
    str_of(v)
        .filter(|k| VALID_KINDS.contains(k))
        .map(String::from)
}

/// Normalizes a Graphify `graph.json` v1 (`--code-only` or full) or an existing discovery graph.
pub fn normalize_graphify_json(raw: &Value) -> Result<DiscoveryGraph> {
    let Some(obj) = raw.as_object() else {
        bail!("invalid_discovery_graph: expected JSON object")
    };
    let producer =
        str_of(obj.get("producer")).filter(|p| *p == "ctxhub-louvain" || *p == "graphify-v1");
    let list = |k: &str| obj.get(k).and_then(Value::as_array);

    // already in the normalized shape
    if let (Some(producer), true, Some(nodes), Some(edges)) = (
        producer,
        obj.get("version").and_then(Value::as_f64) == Some(1.0),
        list("nodes"),
        list("edges"),
    ) {
        let nodes = nodes
            .iter()
            .filter(|n| n.is_object())
            .filter_map(|n| {
                let id = str_of(n.get("id")).map(str::trim).unwrap_or("").to_string();
                if id.is_empty() {
                    return None;
                }
                let label = str_of(n.get("label"))
                    .and_then(non_empty)
                    .unwrap_or_else(|| id.clone());
                Some(RawNode {
                    label,
                    file: str_of(n.get("file")).and_then(non_empty),
                    line: int_of(n.get("line")).filter(|l| *l > 0).map(|l| l as u32),
                    kind: Some(node_kind(n.get("kind")).unwrap_or_else(|| "code".into())),
                    community: int_of(n.get("community"))
                        .filter(|c| *c >= 0)
                        .map(|c| c as u32),
                    degree: int_of(n.get("degree"))
                        .filter(|d| *d >= 0)
                        .map(|d| d as u32),
                    id,
                })
            })
            .collect();
        let edges = edges
            .iter()
            .filter(|e| e.is_object())
            .filter_map(|e| {
                let src = str_of(e.get("src"))
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                let dst = str_of(e.get("dst"))
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                let relation = str_of(e.get("relation"))
                    .map(str::trim)
                    .unwrap_or("")
                    .to_string();
                if src.is_empty() || dst.is_empty() || relation.is_empty() {
                    return None;
                }
                let confidence = str_of(e.get("confidence"))
                    .filter(|c| VALID_CONFIDENCE.contains(c))
                    .map(String::from);
                Some(RawEdge {
                    src,
                    dst,
                    relation,
                    confidence,
                    weight: positive_weight(e.get("weight")),
                })
            })
            .collect();
        return Ok(finalize(
            producer,
            nodes,
            edges,
            true,
            obj.get("hub_threshold").and_then(Value::as_f64),
        ));
    }

    // raw Graphify graph.json v1 (NetworkX node-link JSON: nodes + links/edges)
    let Some(raw_nodes) = list("nodes") else {
        bail!("invalid_discovery_graph: missing nodes array")
    };
    let raw_links = list("links")
        .or_else(|| list("edges"))
        .map(Vec::as_slice)
        .unwrap_or_default();

    let mut nodes = Vec::new();
    for n in raw_nodes.iter().filter(|n| n.is_object()) {
        let id = id_of(n.get("id"));
        if id.is_empty() {
            continue;
        }
        let label = str_of(n.get("label"))
            .or_else(|| str_of(n.get("name")))
            .and_then(non_empty)
            .unwrap_or_else(|| id.clone());
        let file = str_of(n.get("source_file"))
            .or_else(|| str_of(n.get("file")))
            .and_then(non_empty);
        let line = int_of(n.get("line")).filter(|l| *l > 0).or_else(|| {
            str_of(n.get("source_location"))
                .and_then(|loc| LOCATION.captures(loc.trim()))
                .and_then(|m| m[1].parse::<i64>().ok())
        });
        let file_type = str_of(n.get("file_type"))
            .map(|t| t.trim().to_lowercase())
            .unwrap_or_default();
        let kind = if file_type == "external"
            || str_of(n.get("kind")) == Some("external")
            || id.starts_with("ext:")
        {
            "external".to_string()
        } else if ["document", "paper", "markdown"].contains(&file_type.as_str()) {
            "document".to_string()
        } else {
            node_kind(n.get("kind")).unwrap_or_else(|| "code".into())
        };
        nodes.push(RawNode {
            id,
            label,
            file,
            line: line.filter(|l| *l > 0).map(|l| l as u32),
            kind: Some(kind),
            community: int_of(n.get("community"))
                .filter(|c| *c >= 0)
                .map(|c| c as u32),
            degree: None,
        });
    }

    let mut edges = Vec::new();
    for e in raw_links.iter().filter(|e| e.is_object()) {
        let first = |keys: [&str; 3]| keys.iter().find_map(|k| e.get(*k).filter(|v| !v.is_null()));
        // Graphify's undirected storage can reverse source/target during serialization.
        // When present as a pair, these attributes preserve the original direction.
        let (original_src, original_dst) = (id_of(e.get("_src")), id_of(e.get("_tgt")));
        let (src, dst) = if !original_src.is_empty() && !original_dst.is_empty() {
            (original_src, original_dst)
        } else {
            (
                id_of(first(["source", "src", "_src"])),
                id_of(first(["target", "dst", "_tgt"])),
            )
        };
        if src.is_empty() || dst.is_empty() {
            continue;
        }
        let relation = str_of(e.get("relation"))
            .or_else(|| str_of(e.get("kind")))
            .and_then(non_empty)
            .unwrap_or_else(|| "calls".into());
        let confidence =
            str_of(e.get("confidence")).and_then(|c| match c.trim().to_uppercase().as_str() {
                up if VALID_CONFIDENCE.contains(&up) => Some(up.to_string()),
                "HIGH" => Some("EXTRACTED".to_string()),
                "LOW" => Some("INFERRED".to_string()),
                _ => None,
            });
        edges.push(RawEdge {
            src,
            dst,
            relation,
            confidence,
            weight: positive_weight(e.get("weight")),
        });
    }
    Ok(finalize("graphify-v1", nodes, edges, true, None))
}
