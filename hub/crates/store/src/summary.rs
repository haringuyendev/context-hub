//! Precomputed summaries, written at ingest so a question about a feature or a cluster is one row read. A summary is a row of
//! summary(rsk, scope_kind, scope_key, body): scope_kind "feature" (scope_key = the feature code) or "community" (the key of a code
//! community node); body = {"top_symbols","routes","entities","docs","notes","size"}. The 'discovery' rows are another
//! module's and are never touched here.
use crate::migrate::DISCOVERY_KEY_PREFIX;
use crate::Store;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const TOP_SYMBOLS: usize = 10;
const LIST_LIMIT: usize = 20;
const SCOPE_KINDS: [&str; 2] = ["feature", "community"];

struct Node {
    kind: String,
    name: String,
    file: Option<String>,
    line: Option<i64>,
    feature: Option<String>,
}

/// Recomputes the feature and community summaries of one repo-branch; the rows of the rsk it wrote before are replaced.
/// Run after the code communities of the rsk are recomputed.
pub fn recompute(store: &Store, rsk: &str) -> Result<()> {
    store.write(|c| {
        let tx = c.transaction()?;
        recompute_in(&tx, rsk)?;
        tx.commit()?;
        Ok(())
    })
}

pub(crate) fn recompute_in(c: &Connection, rsk: &str) -> Result<()> {
    c.execute(
        "DELETE FROM summary WHERE rsk = ?1 AND scope_kind IN ('feature', 'community')",
        [rsk],
    )?;
    let (len, prefix) = (DISCOVERY_KEY_PREFIX.len() as i64, DISCOVERY_KEY_PREFIX);
    let mut nodes: HashMap<i64, Node> = HashMap::new();
    {
        let mut q = c.prepare("SELECT id, kind, name, file, line, feature FROM node WHERE rsk = ?1 AND substr(key, 1, ?2) <> ?3 AND kind <> 'community' ORDER BY id")?;
        let mut r = q.query(params![rsk, len, prefix])?;
        while let Some(row) = r.next()? {
            nodes.insert(
                row.get(0)?,
                Node {
                    kind: row.get(1)?,
                    name: row.get(2)?,
                    file: row.get(3)?,
                    line: row.get(4)?,
                    feature: row.get(5)?,
                },
            );
        }
    }
    // Degree, and the routes and entities a node reaches.
    let mut degree: HashMap<i64, usize> = HashMap::new();
    let mut reach: HashMap<i64, Vec<i64>> = HashMap::new();
    {
        let mut q = c.prepare("SELECT e.src, e.dst, e.kind FROM edge e JOIN node a ON a.id = e.src WHERE a.rsk = ?1 ORDER BY e.src, e.dst, e.kind")?;
        let mut r = q.query([rsk])?;
        while let Some(row) = r.next()? {
            let (src, dst, kind): (i64, i64, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
            if !nodes.contains_key(&src) || !nodes.contains_key(&dst) {
                continue;
            }
            *degree.entry(src).or_default() += 1;
            *degree.entry(dst).or_default() += 1;
            if kind == "handles_route" || kind == "uses_entity" {
                reach.entry(src).or_default().push(dst);
            }
        }
    }
    let files = chunk_files_by_feature(c, rsk)?;
    let ctx = Ctx {
        nodes: &nodes,
        degree: &degree,
        reach: &reach,
        files: &files,
    };

    let mut by_feature: BTreeMap<&str, Vec<i64>> = BTreeMap::new();
    for (&id, n) in &nodes {
        if let Some(f) = n.feature.as_deref().filter(|f| !f.is_empty()) {
            by_feature.entry(f).or_default().push(id);
        }
    }
    let mut insert =
        c.prepare("INSERT INTO summary(rsk, scope_kind, scope_key, body) VALUES (?1, ?2, ?3, ?4)")?;
    for (code, ids) in by_feature {
        insert.execute(params![
            rsk,
            "feature",
            code,
            ctx.body(ids, Some(code))?.to_string()
        ])?;
    }
    let mut q =
        c.prepare("SELECT key, attrs FROM node WHERE rsk = ?1 AND kind = 'community' ORDER BY id")?;
    let mut r = q.query([rsk])?;
    while let Some(row) = r.next()? {
        let (key, attrs): (String, String) = (row.get(0)?, row.get(1)?);
        let members: Vec<i64> = serde_json::from_str::<Value>(&attrs)
            .ok()
            .and_then(|v| v.get("members").cloned())
            .and_then(|m| serde_json::from_value(m).ok())
            .unwrap_or_default();
        insert.execute(params![
            rsk,
            "community",
            key,
            ctx.body(members, None)?.to_string()
        ])?;
    }
    Ok(())
}

/// origin -> feature -> the files of the chunks of that origin that name the feature, read once for the whole recompute (one query per
/// feature and per community used to scan every chunk of the repo-branch each time, which took most of an ingest).
type ChunkFiles = HashMap<&'static str, HashMap<String, BTreeSet<String>>>;

const CHUNK_ORIGINS: [&str; 2] = ["repo-doc", "note"];

fn chunk_files_by_feature(c: &Connection, rsk: &str) -> Result<ChunkFiles> {
    let mut out: ChunkFiles = CHUNK_ORIGINS.iter().map(|o| (*o, HashMap::new())).collect();
    let mut q = c.prepare("SELECT origin, file, features FROM chunk WHERE rsk = ?1 AND origin IN ('repo-doc', 'note')")?;
    let mut r = q.query([rsk])?;
    while let Some(row) = r.next()? {
        let (origin, file, features): (String, Option<String>, Option<String>) =
            (row.get(0)?, row.get(1)?, row.get(2)?);
        let (Some(file), Some(features)) = (file, features) else {
            continue;
        };
        let Some(by_feature) = CHUNK_ORIGINS
            .iter()
            .find(|o| **o == origin)
            .and_then(|o| out.get_mut(o))
        else {
            continue;
        };
        let Ok(Value::Array(list)) = serde_json::from_str::<Value>(&features) else {
            continue;
        };
        for f in list.iter().filter_map(Value::as_str) {
            by_feature
                .entry(f.to_string())
                .or_default()
                .insert(file.clone());
        }
    }
    Ok(out)
}

struct Ctx<'a> {
    nodes: &'a HashMap<i64, Node>,
    degree: &'a HashMap<i64, usize>,
    reach: &'a HashMap<i64, Vec<i64>>,
    files: &'a ChunkFiles,
}

impl Ctx<'_> {
    /// The summary body of a set of member nodes; `code` is the feature the docs and notes must name (None for a community:
    /// its docs and notes are those of the features its members carry).
    fn body(&self, mut ids: Vec<i64>, code: Option<&str>) -> Result<Value> {
        ids.sort_unstable();
        let members: Vec<&Node> = ids.iter().filter_map(|i| self.nodes.get(i)).collect();
        let deg = |id: &i64| self.degree.get(id).copied().unwrap_or(0);
        let mut symbols: Vec<&i64> = ids
            .iter()
            .filter(|i| self.nodes.get(i).is_some_and(|n| n.kind == "symbol"))
            .collect();
        symbols.sort_by_key(|i| (std::cmp::Reverse(deg(i)), **i));
        let top_symbols: Vec<Value> = symbols
            .iter()
            .take(TOP_SYMBOLS)
            .map(|i| {
                let n = &self.nodes[i];
                json!({ "name": n.name, "file": n.file, "line": n.line, "degree": deg(i) })
            })
            .collect();
        // The members themselves, and what their symbols reach: the route a handler serves, the entity a service uses.
        let mut reached: BTreeSet<i64> = ids.iter().copied().collect();
        reached.extend(
            ids.iter()
                .flat_map(|i| self.reach.get(i).into_iter().flatten().copied()),
        );
        let named = |kinds: &[&str]| -> Vec<String> {
            let set: BTreeSet<&str> = reached
                .iter()
                .filter_map(|i| self.nodes.get(i))
                .filter(|n| kinds.contains(&n.kind.as_str()))
                .map(|n| n.name.as_str())
                .collect();
            set.into_iter().take(LIST_LIMIT).map(String::from).collect()
        };
        let features: BTreeSet<&str> = match code {
            Some(f) => BTreeSet::from([f]),
            None => members
                .iter()
                .filter_map(|n| n.feature.as_deref())
                .filter(|f| !f.is_empty())
                .collect(),
        };
        Ok(json!({
            "top_symbols": top_symbols,
            "routes": named(&["endpoint", "route"]),
            "entities": named(&["entity"]),
            "docs": self.chunk_files("repo-doc", &features)?,
            "notes": self.chunk_files("note", &features)?,
            "size": ids.len(),
        }))
    }

    /// Files of the chunks of one origin that name one of the features.
    fn chunk_files(&self, origin: &str, features: &BTreeSet<&str>) -> Result<Vec<String>> {
        let mut out: BTreeSet<&String> = BTreeSet::new();
        if let Some(by_feature) = self.files.get(origin) {
            for f in features {
                out.extend(by_feature.get(*f).into_iter().flatten());
            }
        }
        Ok(out.into_iter().take(LIST_LIMIT).cloned().collect())
    }
}

/// The summary of one scope ("feature" + code, or "community" + community id), or None when there is none.
pub fn get(store: &Store, rsk: &str, scope_kind: &str, scope_key: &str) -> Result<Option<Value>> {
    debug_assert!(SCOPE_KINDS.contains(&scope_kind) || scope_kind == "discovery");
    let body: Option<String> = store.read(|c| {
        Ok(c.query_row(
            "SELECT body FROM summary WHERE rsk = ?1 AND scope_kind = ?2 AND scope_key = ?3",
            params![rsk, scope_kind, scope_key],
            |r| r.get(0),
        )
        .optional()?)
    })?;
    Ok(body.map(|b| serde_json::from_str(&b)).transpose()?)
}
