//! Communities of the code graph: Leiden (local moving, refinement, aggregation) written for this hub, run on the index nodes of a
//! repo-branch after every ingest. A code community is a node of kind "community" (key = its number, name = label of its most
//! connected node, attrs {"members":[node ids],"top_nodes":[names]}), not a row of the `community` table: that table holds the
//! discovery communities (from Graphify or the Louvain of the indexer), which are never touched here.
use crate::migrate::DISCOVERY_KEY_PREFIX;
use crate::Store;
use anyhow::Result;
use rusqlite::{params, Connection};
use serde_json::json;
use std::collections::{BTreeMap, HashMap, VecDeque};

/// Fixed seed of the recompute: the same graph gives the same communities on every run.
pub const SEED: u64 = 0x5eed;
/// Node kind of a code community.
pub const KIND: &str = "community";
/// Randomness of the refinement phase (Leiden's theta): small, so the choice leans to the best merge.
const THETA: f64 = 0.01;
const EPS: f64 = 1e-12;
/// A community of fewer nodes is not stored (a node on its own is not a cluster).
const MIN_SIZE: usize = 2;
const TOP_NODES: usize = 5;

/// splitmix64: small, fast, and the same on every platform.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            v.swap(i, self.below(i + 1));
        }
    }
}

/// Undirected weighted graph; a self loop of weight w counts 2w in the degree.
struct G {
    adj: Vec<Vec<(usize, f64)>>,
    loops: Vec<f64>,
    degree: Vec<f64>,
    two_m: f64,
}

impl G {
    fn new(n: usize, edges: impl IntoIterator<Item = (usize, usize, f64)>) -> G {
        let mut merged: BTreeMap<(usize, usize), f64> = BTreeMap::new();
        for (a, b, w) in edges {
            if w > 0.0 {
                *merged.entry((a.min(b), a.max(b))).or_default() += w;
            }
        }
        let mut g = G {
            adj: vec![Vec::new(); n],
            loops: vec![0.0; n],
            degree: vec![0.0; n],
            two_m: 0.0,
        };
        for ((a, b), w) in merged {
            if a == b {
                g.loops[a] += w;
                g.degree[a] += 2.0 * w;
            } else {
                g.adj[a].push((b, w));
                g.adj[b].push((a, w));
                g.degree[a] += w;
                g.degree[b] += w;
            }
            g.two_m += 2.0 * w;
        }
        g
    }
    fn len(&self) -> usize {
        self.adj.len()
    }
}

/// Weight from a node to each neighbouring community, built into scratch buffers reused between calls.
struct Scratch {
    weight: Vec<f64>,
    touched: Vec<usize>,
}

impl Scratch {
    fn new(n: usize) -> Scratch {
        Scratch {
            weight: vec![0.0; n],
            touched: Vec::new(),
        }
    }
    fn fill(&mut self, g: &G, v: usize, comm: &[usize]) {
        for &c in &self.touched {
            self.weight[c] = 0.0;
        }
        self.touched.clear();
        for &(u, w) in &g.adj[v] {
            let c = comm[u];
            if self.weight[c] == 0.0 {
                self.touched.push(c);
            }
            self.weight[c] += w;
        }
    }
}

/// Phase 1: nodes move to the neighbouring community with the best modularity gain until none moves.
fn move_nodes(g: &G, comm: &mut [usize], rng: &mut Rng) {
    let n = g.len();
    let mut tot = vec![0.0; n];
    for v in 0..n {
        tot[comm[v]] += g.degree[v];
    }
    let mut order: Vec<usize> = (0..n).collect();
    rng.shuffle(&mut order);
    let mut queued = vec![true; n];
    let mut queue: VecDeque<usize> = order.into();
    let mut s = Scratch::new(n);
    while let Some(v) = queue.pop_front() {
        queued[v] = false;
        let (own, k) = (comm[v], g.degree[v]);
        s.fill(g, v, comm);
        tot[own] -= k;
        let gain = |c: usize, w: f64, tot: &[f64]| w - k * tot[c] / g.two_m;
        let mut best = (own, gain(own, s.weight[own], &tot));
        for &c in &s.touched {
            let x = gain(c, s.weight[c], &tot);
            if x > best.1 + EPS {
                best = (c, x);
            }
        }
        tot[best.0] += k;
        if best.0 != own {
            comm[v] = best.0;
            for &(u, _) in &g.adj[v] {
                if comm[u] != best.0 && !queued[u] {
                    queued[u] = true;
                    queue.push_back(u);
                }
            }
        }
    }
}

/// Phase 2: inside each community of `comm` nodes start alone and merge, at random weighted by gain, into a well connected part
/// of the same community. Returns the refined community of every node (ids 0..count).
fn refine(g: &G, comm: &[usize], rng: &mut Rng) -> Vec<usize> {
    let n = g.len();
    let mut refined: Vec<usize> = (0..n).collect();
    let mut size = vec![1usize; n];
    let mut tot = g.degree.clone();
    let mut comm_tot = vec![0.0; n];
    for v in 0..n {
        comm_tot[comm[v]] += g.degree[v];
    }
    // Weight between a refined part and the rest of its community.
    let mut ext: Vec<f64> = (0..n)
        .map(|v| {
            g.adj[v]
                .iter()
                .filter(|&&(u, _)| comm[u] == comm[v])
                .map(|&(_, w)| w)
                .sum()
        })
        .collect();
    let mut order: Vec<usize> = (0..n).collect();
    rng.shuffle(&mut order);
    let mut s = Scratch::new(n);
    for v in order {
        let c = comm[v];
        let k = g.degree[v];
        if size[refined[v]] != 1 || ext[v] + EPS < k * (comm_tot[c] - k) / g.two_m {
            continue; // already merged into, or not well connected to its community
        }
        s.fill(g, v, &refined);
        // Candidates: parts of the same community that are well connected, with gain >= 0 (staying alone has gain 0).
        let mut options: Vec<(usize, f64)> = vec![(v, 0.0)];
        for &p in &s.touched {
            if p == v || comm[p] != c {
                continue;
            }
            let well = ext[p] + EPS >= tot[p] * (comm_tot[c] - tot[p]) / g.two_m;
            let gain = s.weight[p] - k * tot[p] / g.two_m;
            if well && gain >= 0.0 {
                options.push((p, gain));
            }
        }
        let top = options.iter().map(|o| o.1).fold(f64::MIN, f64::max);
        let weights: Vec<f64> = options
            .iter()
            .map(|o| ((o.1 - top) / THETA).exp())
            .collect();
        let mut pick = rng.unit() * weights.iter().sum::<f64>();
        let mut chosen = options.len() - 1;
        for (i, w) in weights.iter().enumerate() {
            if pick < *w {
                chosen = i;
                break;
            }
            pick -= w;
        }
        let target = options[chosen].0;
        if target != v {
            let w_vt = s.weight[target];
            ext[target] = ext[target] + ext[v] - 2.0 * w_vt;
            tot[target] += k;
            size[target] += 1;
            size[v] = 0;
            tot[v] = 0.0;
            refined[v] = target;
        }
    }
    renumber(&refined).0
}

/// Ids in order of first appearance; returns the new ids and how many there are.
fn renumber(v: &[usize]) -> (Vec<usize>, usize) {
    let mut seen: HashMap<usize, usize> = HashMap::new();
    let out = v
        .iter()
        .map(|&c| {
            let next = seen.len();
            *seen.entry(c).or_insert(next)
        })
        .collect();
    (out, seen.len())
}

/// Leiden communities of an undirected weighted graph: node i belongs to community result[i] (ids 0.. in order of first node).
/// Edges are (a, b, weight); parallel edges add up, self loops are allowed. The same graph and seed give the same result.
pub fn leiden(nodes: usize, edges: &[(u32, u32, f32)], seed: u64) -> Vec<u32> {
    let mut rng = Rng(seed);
    let mut g = G::new(
        nodes,
        edges
            .iter()
            .filter(|e| (e.0 as usize) < nodes && (e.1 as usize) < nodes)
            .map(|&(a, b, w)| (a as usize, b as usize, f64::from(w))),
    );
    if g.two_m == 0.0 {
        return (0..nodes as u32).collect();
    }
    let mut comm: Vec<usize> = (0..nodes).collect();
    // original node -> node of the current aggregate graph
    let mut home: Vec<usize> = (0..nodes).collect();
    loop {
        move_nodes(&g, &mut comm, &mut rng);
        let (dense, count) = renumber(&comm);
        comm = dense;
        if count == g.len() {
            break; // every node is its own community: nothing left to merge
        }
        let mut refined = refine(&g, &comm, &mut rng);
        let mut parts = refined.iter().max().map_or(0, |m| m + 1);
        if parts == g.len() {
            // Refinement merged nothing: aggregate on the communities themselves (a Louvain step), which always shrinks the graph.
            refined = comm.clone();
            parts = count;
        }
        let mut next_comm = vec![0; parts];
        for v in 0..g.len() {
            next_comm[refined[v]] = comm[v];
        }
        let mut edges = Vec::new();
        for a in 0..g.len() {
            if g.loops[a] > 0.0 {
                edges.push((refined[a], refined[a], g.loops[a]));
            }
            for &(b, w) in &g.adj[a] {
                if a < b {
                    edges.push((refined[a], refined[b], w));
                }
            }
        }
        for h in home.iter_mut() {
            *h = refined[*h];
        }
        g = G::new(parts, edges);
        comm = next_comm;
    }
    let (dense, _) = renumber(&home.iter().map(|&h| comm[h]).collect::<Vec<_>>());
    dense.into_iter().map(|c| c as u32).collect()
}

/// Recomputes the code communities of one repo-branch (rsk = "<project>|<repo>|<branch>"): clusters the index nodes by their
/// edges, replaces the community nodes of the rsk and returns how many were stored. Discovery nodes and communities stay.
pub fn recompute(store: &Store, rsk: &str) -> Result<usize> {
    store.write(|c| {
        let tx = c.transaction()?;
        let n = recompute_in(&tx, rsk)?;
        tx.commit()?;
        Ok(n)
    })
}

pub(crate) fn recompute_in(c: &Connection, rsk: &str) -> Result<usize> {
    let (len, prefix) = (DISCOVERY_KEY_PREFIX.len() as i64, DISCOVERY_KEY_PREFIX);
    // Sorted by (kind, key): the numbering, and so the result, does not depend on row ids.
    let mut nodes: Vec<(i64, String)> = Vec::new();
    {
        let mut q = c.prepare("SELECT id, name FROM node WHERE rsk = ?1 AND substr(key, 1, ?2) <> ?3 AND kind NOT IN ('commit', 'community') ORDER BY kind, key")?;
        let mut r = q.query(params![rsk, len, prefix])?;
        while let Some(row) = r.next()? {
            nodes.push((row.get(0)?, row.get(1)?));
        }
    }
    let index: HashMap<i64, u32> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.0, i as u32))
        .collect();
    let mut edges: Vec<(u32, u32, f32)> = Vec::new();
    {
        let mut q = c.prepare("SELECT e.src, e.dst FROM edge e JOIN node a ON a.id = e.src WHERE a.rsk = ?1 ORDER BY e.src, e.dst, e.kind")?;
        let mut r = q.query([rsk])?;
        while let Some(row) = r.next()? {
            if let (Some(&a), Some(&b)) = (index.get(&row.get(0)?), index.get(&row.get(1)?)) {
                edges.push((a, b, 1.0));
            }
        }
    }
    let mut degree = vec![0usize; nodes.len()];
    for &(a, b, _) in &edges {
        degree[a as usize] += 1;
        degree[b as usize] += 1;
    }
    let comm = leiden(nodes.len(), &edges, SEED);
    let mut members: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (i, &k) in comm.iter().enumerate() {
        if degree[i] > 0 {
            members.entry(k).or_default().push(i);
        }
    }
    let mut stored = 0;
    let mut keys: Vec<String> = Vec::new();
    for (number, mut list) in members
        .into_values()
        .filter(|m| m.len() >= MIN_SIZE)
        .enumerate()
    {
        // Most connected first; ties by position, which is the (kind, key) order.
        list.sort_by_key(|&i| (std::cmp::Reverse(degree[i]), i));
        let top: Vec<&str> = list
            .iter()
            .take(TOP_NODES)
            .map(|&i| nodes[i].1.as_str())
            .collect();
        let ids: Vec<i64> = list.iter().map(|&i| nodes[i].0).collect();
        let attrs = json!({ "members": ids, "top_nodes": top });
        // Upserted by number so a graph that did not change keeps its row ids. Community nodes have no edges and no FTS rows.
        c.execute(
            "INSERT INTO node(rsk, kind, key, name, attrs) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(rsk, kind, key) DO UPDATE SET name = excluded.name, attrs = excluded.attrs",
            params![rsk, KIND, number.to_string(), top[0], attrs.to_string()],
        )?;
        keys.push(number.to_string());
        stored += 1;
    }
    let mut stale = c.prepare("SELECT id, key FROM node WHERE rsk = ?1 AND kind = ?2")?;
    let stale: Vec<i64> = stale
        .query_map(params![rsk, KIND], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?
        .filter_map(|r| r.ok().filter(|(_, k)| !keys.contains(k)).map(|(id, _)| id))
        .collect();
    for id in stale {
        c.execute("DELETE FROM node WHERE id = ?1", [id])?;
    }
    Ok(stored)
}
