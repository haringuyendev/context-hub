//! Precomputed flows: chains of high-confidence calls from an entry to an end point. Port of engine/graph/flows.ts.
//! Entries: the handler of each route, then any symbol with at least 3 callees and no caller. From an entry,
//! follow `calls` edges of high confidence (never low), at most 10 steps deep and 4 callees per step, without
//! revisiting a symbol on the same path. A chain of 3 steps or more is kept. The kind comes from the last step
//! (`data`, `http`, `queue`, else `leaf`); up to 8 flows per entry are kept, data/http/queue before leaf, taking
//! turns between end points so one utility called from everywhere does not fill the slots.

use crate::csharp::RawCall;
use crate::resolve::dirname;
use ctxhub_core::format::{GFlow, Graph};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

const MAX_DEPTH: usize = 10;
const MAX_BRANCH: usize = 4;
const MIN_STEPS: usize = 3;
const MIN_CALLEES_FOR_ENTRY: usize = 3;
const MAX_FLOWS_PER_ENTRY: usize = 8;
/// Bound on nodes visited per entry, so a dense graph cannot blow up the enumeration.
const VISIT_BUDGET: i64 = 5000;
const KIND_ORDER: [&str; 4] = ["data", "http", "queue", "leaf"];

static QUEUE_CLIENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)queue|bus|broker|publisher|producer|kafka|rabbit|sqs|sns|servicebus|(?-u:\b)mq(?-u:\b)").unwrap());
static QUEUE_VERB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)publish|enqueue|send").unwrap());
static GLOBAL_FETCH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(window|globalThis|self)\.fetch$").unwrap());
static AXIOS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^axios(\.|$)").unwrap());
static HTTP_CLIENT_TYPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^HttpClient(?-u:\b)").unwrap());
static HTTP_CLIENT_RECEIVER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)httpclient").unwrap());

/// A raw call as the parsers record it; only the fields flows read.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowCall {
    pub from: String,
    pub callee: String,
    pub receiver: Option<String>,
    pub receiver_type: Option<String>,
}

impl From<&RawCall> for FlowCall {
    fn from(c: &RawCall) -> Self {
        FlowCall { from: c.from.clone(), callee: c.callee.clone(), receiver: c.receiver.clone(), receiver_type: c.receiver_type.clone() }
    }
}

/// A C# file belongs to its namespace; a file without one (TypeScript, or C# with no namespace) to its folder.
pub fn module_of(file: &str, namespace: Option<&str>) -> String {
    match namespace {
        Some(ns) if !ns.is_empty() => ns.to_string(),
        _ => dirname(file).to_string(),
    }
}

/// Flows of a graph without raw calls: no step is then an `http` or `queue` end point.
pub fn flows(graph: &Graph) -> Vec<GFlow> {
    flows_with_calls(graph, &[])
}

/// Flows of a graph; the raw calls tell `http` and `queue` end points apart by call name.
pub fn flows_with_calls(graph: &Graph, raw_calls: &[FlowCall]) -> Vec<GFlow> {
    let symbols: HashMap<&str, &ctxhub_core::format::GSymbol> = graph.symbols.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut callees: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut has_caller: HashSet<&str> = HashSet::new();
    let mut entity_users: HashSet<&str> = HashSet::new();
    for e in &graph.edges {
        if e.kind == "uses_entity" {
            entity_users.insert(&e.src);
        }
        if e.kind != "calls" || e.confidence != "high" || e.src == e.dst {
            continue;
        }
        let list = callees.entry(&e.src).or_default();
        if !list.contains(&e.dst.as_str()) {
            list.push(&e.dst);
        }
        has_caller.insert(&e.dst);
    }
    for list in callees.values_mut() {
        list.sort_unstable();
    }
    let mut raw_by_src: HashMap<&str, Vec<&FlowCall>> = HashMap::new();
    for c in raw_calls {
        raw_by_src.entry(&c.from).or_default().push(c);
    }
    let kind_of = |terminal: &str| -> &'static str {
        if entity_users.contains(terminal) {
            return "data";
        }
        let raw = raw_by_src.get(terminal).map_or(&[][..], Vec::as_slice);
        if raw.iter().any(|c| is_http(c)) {
            "http"
        } else if raw.iter().any(|c| is_queue(c)) {
            "queue"
        } else {
            "leaf"
        }
    };

    let mut route_of: HashMap<&str, String> = HashMap::new();
    let mut entries: Vec<&str> = Vec::new();
    for r in &graph.routes {
        if symbols.contains_key(r.handler.as_str()) && !route_of.contains_key(r.handler.as_str()) {
            route_of.insert(&r.handler, format!("{} {}", r.verb, r.path));
            entries.push(&r.handler);
        }
    }
    let mut auto: Vec<&str> = callees
        .iter()
        .filter(|(src, list)| list.len() >= MIN_CALLEES_FOR_ENTRY && !has_caller.contains(*src) && !route_of.contains_key(*src) && symbols.contains_key(*src))
        .map(|(src, _)| *src)
        .collect();
    auto.sort_unstable();
    entries.extend(auto);

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for entry in entries {
        let label = route_of.get(entry).cloned().or_else(|| symbols.get(entry).map(|s| s.qualified.clone())).unwrap_or_else(|| entry.to_string());
        for steps in pick_paths(entry, &callees, &kind_of) {
            let terminal = steps[steps.len() - 1];
            let id = flow_id(entry, &steps);
            if !seen.insert(id.clone()) {
                continue;
            }
            let end = symbols.get(terminal).map_or(terminal, |s| s.qualified.as_str());
            out.push(GFlow {
                id,
                label: format!("{label} -> {end}"),
                entry: entry.to_string(),
                terminal: terminal.to_string(),
                kind: kind_of(terminal).to_string(),
                steps: steps.iter().map(|s| s.to_string()).collect(),
            });
        }
    }
    out
}

/// First 12 hex digits of the SHA-1 of `entry NUL step NUL step ...`.
fn flow_id(entry: &str, steps: &[&str]) -> String {
    let text = format!("{entry}\0{}", steps.join("\0"));
    sha1(text.as_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect()
}

fn is_http(c: &FlowCall) -> bool {
    let receiver = c.receiver.as_deref().filter(|r| !r.is_empty());
    let full = receiver.map_or_else(|| c.callee.clone(), |r| format!("{r}.{}", c.callee));
    if receiver.is_none() && c.callee == "fetch" {
        return true;
    }
    if GLOBAL_FETCH.is_match(&full) || AXIOS.is_match(&full) {
        return true;
    }
    if c.receiver_type.as_deref().is_some_and(|t| HTTP_CLIENT_TYPE.is_match(t)) {
        return true;
    }
    if receiver.is_some_and(|r| HTTP_CLIENT_RECEIVER.is_match(r)) && c.callee.ends_with("Async") {
        return true;
    }
    full.starts_with("HttpClient.")
}

fn is_queue(c: &FlowCall) -> bool {
    let verb = c.callee.rsplit('.').next().unwrap_or(&c.callee);
    QUEUE_VERB.is_match(verb) && (QUEUE_CLIENT.is_match(c.receiver.as_deref().unwrap_or("")) || QUEUE_CLIENT.is_match(c.receiver_type.as_deref().unwrap_or("")))
}

struct Walk<'a, K: Fn(&str) -> &'static str> {
    callees: &'a HashMap<&'a str, Vec<&'a str>>,
    kind: &'a K,
    path: Vec<&'a str>,
    on_path: HashSet<&'a str>,
    budget: i64,
    found: Vec<Vec<&'a str>>,
}

impl<'a, K: Fn(&str) -> &'static str> Walk<'a, K> {
    fn walk(&mut self, node: &'a str) {
        self.budget -= 1;
        if self.budget < 0 {
            return;
        }
        let open: Vec<&'a str> = self.callees.get(node).map_or(&[][..], Vec::as_slice).iter().copied().filter(|c| !self.on_path.contains(c)).collect();
        // callees that touch data/http/queue directly come first, so the branch cap never drops them
        let next: Vec<&'a str> = open
            .iter()
            .copied()
            .filter(|c| (self.kind)(c) != "leaf")
            .chain(open.iter().copied().filter(|c| (self.kind)(c) == "leaf"))
            .take(MAX_BRANCH)
            .collect();
        let end = next.is_empty() || self.path.len() >= MAX_DEPTH;
        // a data/http/queue step ends a chain of its own even when the walk goes on past it
        if (end || (self.kind)(node) != "leaf") && self.path.len() >= MIN_STEPS {
            self.found.push(self.path.clone());
        }
        if end {
            return;
        }
        for c in next {
            self.path.push(c);
            self.on_path.insert(c);
            self.walk(c);
            self.on_path.remove(c);
            self.path.pop();
        }
    }
}

/// The chains kept for one entry, in output order.
fn pick_paths<'a>(entry: &'a str, callees: &'a HashMap<&'a str, Vec<&'a str>>, kind: &'a impl Fn(&str) -> &'static str) -> Vec<Vec<&'a str>> {
    let mut w = Walk { callees, kind, path: vec![entry], on_path: HashSet::from([entry]), budget: VISIT_BUDGET, found: Vec::new() };
    w.walk(entry);

    // end point -> its chains, in the order the end points were first reached, each list shortest first
    let mut order: Vec<&str> = Vec::new();
    let mut by_terminal: HashMap<&str, Vec<Vec<&str>>> = HashMap::new();
    for steps in w.found {
        let t = steps[steps.len() - 1];
        by_terminal.entry(t).or_insert_with(|| {
            order.push(t);
            Vec::new()
        })
        .push(steps);
    }
    for list in by_terminal.values_mut() {
        list.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.join("\0").cmp(&b.join("\0"))));
    }

    let mut out: Vec<Vec<&str>> = Vec::new();
    for k in KIND_ORDER {
        let queues: Vec<&Vec<Vec<&str>>> = order.iter().filter(|t| kind(t) == k).map(|t| &by_terminal[t]).collect();
        let mut round = 0;
        while out.len() < MAX_FLOWS_PER_ENTRY {
            let mut took = false;
            for q in &queues {
                let Some(steps) = q.get(round) else { continue };
                took = true;
                if out.len() < MAX_FLOWS_PER_ENTRY {
                    out.push(steps.clone());
                }
            }
            if !took {
                break;
            }
            round += 1;
        }
    }
    out
}

/// SHA-1 (RFC 3174); only used to give flows a short stable id, as the Bun indexer did.
fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 80];
        for (i, word) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::sha1;

    #[test]
    fn sha1_matches_the_rfc_vectors() {
        let hex = |d: &[u8]| sha1(d).iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    }
}
