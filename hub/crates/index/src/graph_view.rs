//! Read-only views of the discovery graph in an existing local snapshot.

use anyhow::{bail, Context, Result};
use ctxhub_core::format::{DiscoveryEdge, DiscoveryGraph, DiscoveryNode};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};

pub enum View<'a> {
    Export {
        out: Option<PathBuf>,
        force: bool,
    },
    Path {
        from: &'a str,
        to: &'a str,
        undirected: bool,
    },
    Explain(&'a str),
    Report,
}

#[derive(Deserialize, Serialize)]
pub struct Snapshot {
    repo: String,
    branch: String,
    commit: String,
    discovery_graph: Option<DiscoveryGraph>,
}

impl Snapshot {
    pub fn read(index: &Path) -> Result<Self> {
        let file = File::open(index).with_context(|| {
            format!(
                "cannot open {}; run ctxhub index run first",
                index.display()
            )
        })?;
        let decoder = flate2::read::GzDecoder::new(file);
        serde_json::from_reader(BufReader::new(decoder))
            .with_context(|| format!("cannot read {}", index.display()))
    }

    pub fn render(&self, view: View<'_>, index: &Path) -> Result<String> {
        let graph = self
            .discovery_graph
            .as_ref()
            .context("index has no discovery graph; run ctxhub index run again")?;
        let graph = Graph::new(graph)?;
        match view {
            View::Export { out, force } => self.export(
                out.unwrap_or_else(|| index.with_file_name("graph.html")),
                index,
                force,
            ),
            View::Path {
                from,
                to,
                undirected,
            } => graph.path(from, to, undirected),
            View::Explain(symbol) => graph.explain(symbol),
            View::Report => Ok(graph.report(self)),
        }
    }

    fn export(&self, out: PathBuf, index: &Path, force: bool) -> Result<String> {
        let same_file = |a: &Path, b: &Path| match (a.canonicalize(), b.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        };
        if same_file(&out, index) {
            bail!(
                "{} is the index itself; choose another output path",
                out.display()
            );
        }
        const TEMPLATE: &str = include_str!("../assets/graph.html");
        const DATA: &str = "<!-- GRAPH_DATA -->";
        let (before, after) = TEMPLATE
            .split_once(DATA)
            .context("missing graph data slot")?;
        // Escape the character that can start an HTML end tag, even inside a JSON script element.
        let json = serde_json::to_string(self)?.replace('<', r"\u003c");
        let dir = out
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut tmp = tempfile::NamedTempFile::new_in(dir)
            .with_context(|| format!("cannot create a temporary file in {}", dir.display()))?;
        for part in [before, &json, after] {
            tmp.write_all(part.as_bytes())?;
        }
        if force {
            tmp.persist(&out)
                .with_context(|| format!("cannot write {}", out.display()))?;
        } else {
            tmp.persist_noclobber(&out).with_context(|| {
                format!(
                    "cannot write {}; it may already exist, add --force to replace it",
                    out.display()
                )
            })?;
        }
        Ok(format!("wrote {}\n", out.display()))
    }
}

#[derive(Clone, Copy)]
struct Hop {
    node: usize,
    edge: usize,
    reversed: bool,
}

struct Graph<'a> {
    data: &'a DiscoveryGraph,
    ids: HashMap<&'a str, usize>,
    neighbors: Vec<Vec<Hop>>,
}

impl<'a> Graph<'a> {
    fn new(data: &'a DiscoveryGraph) -> Result<Self> {
        if data.version != 1 {
            bail!("unsupported discovery graph version {}", data.version);
        }
        let ids: HashMap<_, _> = data
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect();
        if ids.len() != data.nodes.len() || ids.contains_key("") {
            bail!("discovery graph has invalid node IDs");
        }
        let mut neighbors = vec![Vec::new(); data.nodes.len()];
        for (edge, e) in data.edges.iter().enumerate() {
            let (Some(&src), Some(&dst)) = (ids.get(e.src.as_str()), ids.get(e.dst.as_str()))
            else {
                bail!("discovery graph contains an edge with an unknown endpoint");
            };
            neighbors[src].push(Hop {
                node: dst,
                edge,
                reversed: false,
            });
            if src != dst {
                neighbors[dst].push(Hop {
                    node: src,
                    edge,
                    reversed: true,
                });
            }
        }
        Ok(Self {
            data,
            ids,
            neighbors,
        })
    }

    fn resolve(&self, input: &str) -> Result<usize> {
        if let Some(&i) = self.ids.get(input) {
            return Ok(i);
        }
        let matches = |exact: bool| {
            self.data
                .nodes
                .iter()
                .enumerate()
                .filter(move |(_, n)| {
                    if exact {
                        n.label == input
                    } else {
                        n.label.eq_ignore_ascii_case(input)
                    }
                })
                .map(|(i, _)| i)
                .collect::<Vec<_>>()
        };
        let exact = matches(true);
        let candidates = if exact.is_empty() {
            matches(false)
        } else {
            exact
        };
        match candidates.as_slice() {
            [only] => Ok(*only),
            [] => bail!(
                "unknown symbol {:?}; search for its label or ID in the graph",
                input
            ),
            many => {
                let mut examples = many
                    .iter()
                    .take(8)
                    .map(|&i| self.node(i))
                    .collect::<Vec<_>>()
                    .join("\n  ");
                if many.len() > 8 {
                    let _ = write!(examples, "\n  … and {} more", many.len() - 8);
                }
                bail!("ambiguous symbol {:?}; use an ID:\n  {}", input, examples)
            }
        }
    }

    fn node(&self, i: usize) -> String {
        let node = &self.data.nodes[i];
        format!(
            "{} [id: {}]{}",
            plain(&node.label),
            plain(&node.id),
            location(node)
        )
    }

    fn explain(&self, symbol: &str) -> Result<String> {
        let i = self.resolve(symbol)?;
        let node = &self.data.nodes[i];
        let community = self
            .data
            .communities
            .iter()
            .find(|c| c.id == node.community)
            .map_or_else(|| node.community.to_string(), |c| plain(&c.label));
        let mut out = format!("{}\nCommunity: {community}\n", self.node(i));
        if let Some(kind) = &node.kind {
            let _ = writeln!(out, "Kind: {}", plain(kind));
        }
        let adjacent = &self.neighbors[i];
        let _ = writeln!(out, "\n{} relationships", adjacent.len());
        for &hop in adjacent.iter().take(50) {
            let direction = if hop.reversed { "<--" } else { "-->" };
            let relation = edge_label(&self.data.edges[hop.edge]);
            let _ = writeln!(out, "  {direction} {relation}  {}", self.node(hop.node));
        }
        if adjacent.len() > 50 {
            let _ = writeln!(out, "  … {} more in the graph export", adjacent.len() - 50);
        }
        Ok(out)
    }

    fn path(&self, from: &str, to: &str, undirected: bool) -> Result<String> {
        let start = self.resolve(from)?;
        let target = self.resolve(to)?;
        let Some(hops) = Self::shortest_path(&self.neighbors, start, target, undirected) else {
            let hint = if undirected {
                ""
            } else {
                "; use --undirected to allow reverse edges"
            };
            bail!(
                "no path from {} to {}{hint}",
                self.node(start),
                self.node(target)
            );
        };
        let mut out = format!(
            "{} {}\n{}\n",
            hops.len(),
            if hops.len() == 1 { "hop" } else { "hops" },
            self.node(start)
        );
        for hop in hops {
            let _ = writeln!(out, "  {}\n{}", self.edge(hop), self.node(hop.node));
        }
        Ok(out)
    }

    fn shortest_path(
        neighbors: &[Vec<Hop>],
        start: usize,
        target: usize,
        undirected: bool,
    ) -> Option<Vec<Hop>> {
        let mut parent = vec![None; neighbors.len()];
        let mut queue = VecDeque::from([start]);
        while let Some(current) = queue.pop_front() {
            if current == target {
                let mut path = Vec::new();
                let mut node = target;
                while node != start {
                    let (previous, hop) = parent[node]?;
                    path.push(hop);
                    node = previous;
                }
                path.reverse();
                return Some(path);
            }
            for &hop in &neighbors[current] {
                if (undirected || !hop.reversed) && hop.node != start && parent[hop.node].is_none()
                {
                    parent[hop.node] = Some((current, hop));
                    queue.push_back(hop.node);
                }
            }
        }
        None
    }

    fn edge(&self, hop: Hop) -> String {
        let edge = &self.data.edges[hop.edge];
        let details = edge_label(edge);
        if hop.reversed {
            format!("<-- {details} --")
        } else {
            format!("-- {details} -->")
        }
    }

    fn report(&self, snapshot: &Snapshot) -> String {
        const LIMIT: usize = 20;
        let mut out = format!(
            "# Code graph · {}\n\nSnapshot: {} · {}\n\n{} nodes · {} relationships · {} communities\n",
            code(&snapshot.repo), code(&snapshot.branch), code(&snapshot.commit),
            self.data.nodes.len(), self.data.edges.len(), self.data.communities.len()
        );
        let mut communities: Vec<_> = self.data.communities.iter().collect();
        communities.sort_by_key(|c| (std::cmp::Reverse(c.node_count), c.id));
        out.push_str("\n## Largest communities\n\n");
        for c in communities.iter().take(LIMIT) {
            let _ = writeln!(out, "- {} · {} nodes", code(&c.label), c.node_count);
        }
        let mut central: Vec<_> = (0..self.data.nodes.len())
            .filter(|&i| !self.neighbors[i].is_empty())
            .collect();
        central.sort_by_key(|&i| {
            (
                std::cmp::Reverse(self.neighbors[i].len()),
                &self.data.nodes[i].id,
            )
        });
        out.push_str("\n## Most connected symbols\n\n");
        for &i in central.iter().take(LIMIT) {
            let _ = writeln!(
                out,
                "- {} · {} relationships",
                code(&self.node(i)),
                self.neighbors[i].len()
            );
        }
        out.push_str("\n## Cross-community relationships\n\n");
        // Count edges per ordered (source community, target community) pair.
        let mut pairs: HashMap<(u32, u32), usize> = HashMap::new();
        for e in &self.data.edges {
            let from = self.data.nodes[self.ids[e.src.as_str()]].community;
            let to = self.data.nodes[self.ids[e.dst.as_str()]].community;
            if from != to {
                *pairs.entry((from, to)).or_default() += 1;
            }
        }
        let mut pairs: Vec<_> = pairs.into_iter().collect();
        pairs.sort_by_key(|&(pair, count)| (std::cmp::Reverse(count), pair));
        let community = |id: u32| {
            self.data
                .communities
                .iter()
                .find(|c| c.id == id)
                .map_or_else(|| id.to_string(), |c| c.label.clone())
        };
        for ((from, to), count) in pairs.into_iter().take(LIMIT) {
            let _ = writeln!(
                out,
                "- {} → {} · {count} {}",
                code(&community(from)),
                code(&community(to)),
                if count == 1 {
                    "relationship"
                } else {
                    "relationships"
                }
            );
        }
        out.push_str(
            "\nLists show up to 20 entries. Use the HTML export to browse the full snapshot.\n",
        );
        out
    }
}

fn edge_label(edge: &DiscoveryEdge) -> String {
    match &edge.confidence {
        Some(confidence) => format!("{} · {}", plain(&edge.relation), plain(confidence)),
        None => plain(&edge.relation),
    }
}

fn location(node: &DiscoveryNode) -> String {
    match (&node.file, node.line) {
        (Some(file), Some(line)) => format!(" · {}:{line}", plain(file)),
        (Some(file), None) => format!(" · {}", plain(file)),
        _ => String::new(),
    }
}

fn plain(value: &str) -> String {
    let mut out = String::new();
    for c in value.chars() {
        if c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out
}

/// A Markdown code span: the text stays literal, fenced by one more backtick
/// than its longest backtick run, and padded when it touches a backtick.
fn code(value: &str) -> String {
    let text = plain(value);
    let (mut longest, mut run) = (0, 0);
    for c in text.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat(longest + 1);
    if longest == 0 {
        format!("{fence}{text}{fence}")
    } else {
        format!("{fence} {text} {fence}")
    }
}

#[cfg(test)]
mod tests {
    use super::{Graph, Hop};

    #[test]
    fn shortest_path_matches_all_four_node_graphs() {
        const N: usize = 4;
        let possible_edges: Vec<_> = (0..N)
            .flat_map(|src| {
                (0..N)
                    .filter(move |&dst| src != dst)
                    .map(move |dst| (src, dst))
            })
            .collect();

        for mask in 0..1 << possible_edges.len() {
            let mut neighbors = vec![Vec::new(); N];
            for (edge, &(src, dst)) in possible_edges.iter().enumerate() {
                if mask & (1 << edge) != 0 {
                    neighbors[src].push(Hop {
                        node: dst,
                        edge,
                        reversed: false,
                    });
                    neighbors[dst].push(Hop {
                        node: src,
                        edge,
                        reversed: true,
                    });
                }
            }
            for undirected in [false, true] {
                // Floyd–Warshall gives an independent distance for every endpoint pair.
                let mut expected = [[N; N]; N];
                for (i, adjacent) in neighbors.iter().enumerate() {
                    expected[i][i] = 0;
                    for hop in adjacent.iter().filter(|hop| undirected || !hop.reversed) {
                        expected[i][hop.node] = 1;
                    }
                }
                for via in 0..N {
                    let from_via = expected[via];
                    for row in &mut expected {
                        let to_via = row[via];
                        for (distance, from_via) in row.iter_mut().zip(from_via) {
                            *distance = (*distance).min(to_via + from_via);
                        }
                    }
                }
                for (src, row) in expected.iter().enumerate() {
                    for (dst, &distance) in row.iter().enumerate() {
                        let path = Graph::shortest_path(&neighbors, src, dst, undirected);
                        assert_eq!(
                            path.as_ref().map(Vec::len),
                            (distance < N).then_some(distance),
                            "mask={mask}, from={src}, to={dst}, undirected={undirected}"
                        );
                        if let Some(hops) = path {
                            let mut current = src;
                            for hop in hops {
                                let (a, b) = possible_edges[hop.edge];
                                assert_ne!(mask & (1 << hop.edge), 0);
                                if hop.reversed {
                                    assert!(undirected);
                                    assert_eq!((b, a), (current, hop.node));
                                } else {
                                    assert_eq!((a, b), (current, hop.node));
                                }
                                current = hop.node;
                            }
                            assert_eq!(current, dst);
                        }
                    }
                }
            }
        }
    }
}
