//! Ingest of a discovery graph (normalized DiscoveryGraph v1, see ctxhub-index normalize_graphify_json for raw Graphify
//! output) into node/edge/community. Mirrors src/ingest-fast-search.ts. Nodes keep the shape the migration gives them:
//! key DISCOVERY_KEY_PREFIX + id, attrs {"origin":"discovery","community":<community.id>,"degree":n}; communities carry
//! {"cohesion":x,"top_nodes":[..]}; producer and counts go to summary(rsk, 'discovery', 'meta').
use crate::auth::HttpError;
use crate::ingest::{delete_fts, rsk_of, run};
use crate::migrate::DISCOVERY_KEY_PREFIX;
use crate::Store;
use anyhow::Result;
use ctxhub_core::format::DiscoveryGraph;
use ctxhub_core::secrets::contains_secret;
use ctxhub_core::text::{fold_text, split_identifier};
use rusqlite::{params, Transaction};
use serde_json::{json, Value};
use std::collections::HashMap;

const PRODUCERS: [&str; 2] = ["ctxhub-louvain", "graphify-v1"];
const KINDS: [&str; 6] = ["code", "document", "section", "endpoint", "entity", "external"];
const CONFIDENCES: [&str; 3] = ["EXTRACTED", "INFERRED", "AMBIGUOUS"];

fn invalid() -> anyhow::Error {
    HttpError::new(422, "invalid_discovery_graph").into()
}

fn secret() -> anyhow::Error {
    HttpError::new(422, "secret_found").into()
}

/// The checks of isValidDiscoveryGraph that the types do not make: version, producer, ranges, non-empty ids.
fn validate(g: &DiscoveryGraph) -> Result<()> {
    let finite = |n: &serde_json::Number| n.as_f64().filter(|f| f.is_finite());
    let ok = g.version == 1
        && PRODUCERS.contains(&g.producer.as_str())
        && finite(&g.hub_threshold).is_some_and(|t| t >= 1.0)
        && g.nodes.iter().all(|n| {
            !n.id.is_empty()
                && !n.label.is_empty()
                && n.line.is_none_or(|l| l >= 1)
                && n.kind.as_deref().is_none_or(|k| KINDS.contains(&k))
        })
        && g.edges.iter().all(|e| {
            !e.src.is_empty()
                && !e.dst.is_empty()
                && !e.relation.is_empty()
                && e.confidence.as_deref().is_none_or(|c| CONFIDENCES.contains(&c))
                && e.weight.as_ref().is_none_or(|w| finite(w).is_some_and(|w| w > 0.0))
        })
        && g.communities.iter().all(|c| finite(&c.cohesion).is_some_and(|x| (0.0..=1.0).contains(&x)));
    if ok { Ok(()) } else { Err(invalid()) }
}

/// Rejects any secret pattern anywhere inside the graph before storage; never reports the matched text.
fn assert_no_secrets(g: &DiscoveryGraph) -> Result<()> {
    let dirty = g.nodes.iter().any(|n| contains_secret(&n.id) || contains_secret(&n.label) || n.file.as_deref().is_some_and(contains_secret))
        || g.edges.iter().any(|e| contains_secret(&e.src) || contains_secret(&e.dst) || contains_secret(&e.relation))
        || g.communities.iter().any(|c| contains_secret(&c.label) || c.top_nodes.iter().any(|t| contains_secret(t)));
    if dirty { Err(secret()) } else { Ok(()) }
}

/// Stores a discovery graph (a normalized DiscoveryGraph as JSON) under the repo-branch of the project, replacing the
/// discovery nodes it had; the nodes of the code index are not touched. Returns the number of nodes stored.
/// Errors: HttpError 422 invalid_discovery_graph, 422 secret_found.
pub fn ingest_discovery(store: &Store, project_id: i64, repo: &str, branch: &str, graph: &Value) -> Result<usize> {
    let dg: DiscoveryGraph = serde_json::from_value(graph.clone()).map_err(|_| invalid())?;
    store.write(|c| {
        let tx = c.transaction()?;
        let n = ingest_discovery_tx(&tx, &rsk_of(project_id, repo, branch), &dg)?;
        tx.commit()?;
        Ok(n)
    })
}

/// Removes every discovery node of the rsk with its edges, FTS rows, communities and meta row.
pub(crate) fn clear_discovery(tx: &Transaction, rsk: &str) -> Result<()> {
    let (len, prefix) = (DISCOVERY_KEY_PREFIX.len() as i64, DISCOVERY_KEY_PREFIX);
    let ids: Vec<i64> = {
        let mut q = tx.prepare("SELECT id FROM node WHERE rsk = ?1 AND substr(key, 1, ?2) = ?3")?;
        let rows = q.query_map(params![rsk, len, prefix], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    tx.execute(
        "DELETE FROM community WHERE id IN (SELECT DISTINCT json_extract(attrs, '$.community') FROM node WHERE rsk = ?1 AND substr(key, 1, ?2) = ?3)",
        params![rsk, len, prefix],
    )?;
    for id in ids {
        delete_fts(tx, id)?;
        tx.execute("DELETE FROM edge WHERE src = ?1 OR dst = ?1", [id])?;
        tx.execute("DELETE FROM node WHERE id = ?1", [id])?;
    }
    tx.execute("DELETE FROM summary WHERE rsk = ?1 AND scope_kind = 'discovery'", [rsk])?;
    Ok(())
}

pub(crate) fn ingest_discovery_tx(tx: &Transaction, rsk: &str, dg: &DiscoveryGraph) -> Result<usize> {
    validate(dg)?;
    assert_no_secrets(dg)?;
    clear_discovery(tx, rsk)?;
    run(tx, 
        "INSERT INTO summary(rsk, scope_kind, scope_key, body) VALUES (?1, 'discovery', 'meta', ?2)",
        params![rsk, json!({ "producer": dg.producer, "hub_threshold": dg.hub_threshold, "nodes": dg.nodes.len(), "edges": dg.edges.len(), "communities": dg.communities.len() }).to_string()],
    )?;
    let mut community_ids: HashMap<u32, i64> = HashMap::new();
    for c in &dg.communities {
        let attrs = json!({ "cohesion": c.cohesion, "top_nodes": c.top_nodes });
        run(tx, "INSERT INTO community(rsk, level, label, size, attrs) VALUES (?1, 0, ?2, ?3, ?4)", params![rsk, c.label, c.node_count, attrs.to_string()])?;
        community_ids.insert(c.id, tx.last_insert_rowid());
    }
    let mut node_ids: HashMap<&str, i64> = HashMap::new();
    for n in &dg.nodes {
        let kind = n.kind.as_deref().unwrap_or("code");
        let file = n.file.as_deref().unwrap_or("");
        let attrs = json!({ "origin": "discovery", "community": community_ids.get(&n.community), "degree": n.degree.unwrap_or(0) });
        let key = format!("{DISCOVERY_KEY_PREFIX}{}", n.id);
        let inserted = run(tx, 
            "INSERT OR IGNORE INTO node(rsk, kind, key, name, file, line, attrs) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![rsk, kind, key, n.label, file, n.line.unwrap_or(1), attrs.to_string()],
        )?;
        if inserted == 0 {
            continue; // a repeated id: the first node wins
        }
        let id = tx.last_insert_rowid();
        node_ids.insert(&n.id, id);
        if kind != "external" {
            let split = split_identifier(&n.label).join(" ");
            let label_text = if !split.is_empty() && split.to_lowercase() != n.label.to_lowercase() { format!("{} {split}", n.label) } else { n.label.clone() };
            let search_text = fold_text(&[label_text.as_str(), file].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" "));
            run(tx, "INSERT INTO node_fts(rowid, name, qualified, text) VALUES (?1, ?2, '', ?3)", params![id, fold_text(&label_text), search_text])?;
            run(tx, "INSERT INTO node_trigram(rowid, name, file) VALUES (?1, ?2, ?3)", params![id, search_text, fold_text(file)])?;
        }
    }
    let mut edge = tx.prepare("INSERT OR IGNORE INTO edge(src, dst, kind, confidence, weight) VALUES (?1, ?2, ?3, ?4, ?5)")?;
    for e in &dg.edges {
        let (Some(a), Some(b)) = (node_ids.get(e.src.as_str()), node_ids.get(e.dst.as_str())) else { continue };
        let weight = e.weight.as_ref().and_then(|w| w.as_f64()).unwrap_or(1.0);
        edge.execute(params![a, b, e.relation, e.confidence.as_deref().unwrap_or("EXTRACTED"), weight])?;
    }
    Ok(node_ids.len())
}
