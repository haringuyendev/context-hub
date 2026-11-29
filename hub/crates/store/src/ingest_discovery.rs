//! Ingest of a discovery graph (normalized DiscoveryGraph v1, see ctxhub-index normalize_graphify_json for raw Graphify
//! output) into node/edge/community. Mirrors src/ingest-fast-search.ts. Nodes keep the shape the migration gives them:
//! key DISCOVERY_KEY_PREFIX + id, attrs {"origin":"discovery","community":<community.id>,"degree":n}; communities carry
//! {"cohesion":x,"top_nodes":[..]}; producer and counts go to summary(rsk, 'discovery', 'meta').
use crate::auth::{require_role, HttpError, Role, User};
use crate::ingest::{delete_fts, rsk_of, run};
use crate::migrate::DISCOVERY_KEY_PREFIX;
use crate::Store;
use anyhow::Result;
use ctxhub_core::discovery::normalize_graphify_json;
use ctxhub_core::format::DiscoveryGraph;
use ctxhub_core::secrets::contains_secret;
use ctxhub_core::text::{fold_text, split_identifier};
use rusqlite::{params, OptionalExtension, Transaction};
use serde_json::{json, Value};
use std::collections::HashMap;

const PRODUCERS: [&str; 2] = ["ctxhub-louvain", "graphify-v1"];
const KINDS: [&str; 6] = [
    "code", "document", "section", "endpoint", "entity", "external",
];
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
                && e.confidence
                    .as_deref()
                    .is_none_or(|c| CONFIDENCES.contains(&c))
                && e.weight
                    .as_ref()
                    .is_none_or(|w| finite(w).is_some_and(|w| w > 0.0))
        })
        && g.communities
            .iter()
            .all(|c| finite(&c.cohesion).is_some_and(|x| (0.0..=1.0).contains(&x)));
    if ok {
        Ok(())
    } else {
        Err(invalid())
    }
}

/// Rejects any secret pattern anywhere inside the graph before storage; never reports the matched text.
fn assert_no_secrets(g: &DiscoveryGraph) -> Result<()> {
    let dirty = g.nodes.iter().any(|n| {
        contains_secret(&n.id)
            || contains_secret(&n.label)
            || n.file.as_deref().is_some_and(contains_secret)
    }) || g.edges.iter().any(|e| {
        contains_secret(&e.src) || contains_secret(&e.dst) || contains_secret(&e.relation)
    }) || g
        .communities
        .iter()
        .any(|c| contains_secret(&c.label) || c.top_nodes.iter().any(|t| contains_secret(t)));
    if dirty {
        Err(secret())
    } else {
        Ok(())
    }
}

/// Stores a discovery graph (a normalized DiscoveryGraph as JSON) under the repo-branch of the project, replacing the
/// discovery nodes it had; the nodes of the code index are not touched. Returns the number of nodes stored.
/// Errors: HttpError 422 invalid_discovery_graph, 422 secret_found.
pub fn ingest_discovery(
    store: &Store,
    project_id: i64,
    repo: &str,
    branch: &str,
    graph: &Value,
) -> Result<usize> {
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
    tx.execute(
        "DELETE FROM summary WHERE rsk = ?1 AND scope_kind = 'discovery'",
        [rsk],
    )?;
    Ok(())
}

pub(crate) fn ingest_discovery_tx(
    tx: &Transaction,
    rsk: &str,
    dg: &DiscoveryGraph,
) -> Result<usize> {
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
        run(
            tx,
            "INSERT INTO community(rsk, level, label, size, attrs) VALUES (?1, 0, ?2, ?3, ?4)",
            params![rsk, c.label, c.node_count, attrs.to_string()],
        )?;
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
            let label_text = if !split.is_empty() && split.to_lowercase() != n.label.to_lowercase()
            {
                format!("{} {split}", n.label)
            } else {
                n.label.clone()
            };
            let search_text = fold_text(
                &[label_text.as_str(), file]
                    .iter()
                    .filter(|s| !s.is_empty())
                    .copied()
                    .collect::<Vec<_>>()
                    .join(" "),
            );
            run(
                tx,
                "INSERT INTO node_fts(rowid, name, qualified, text) VALUES (?1, ?2, '', ?3)",
                params![id, fold_text(&label_text), search_text],
            )?;
            run(
                tx,
                "INSERT INTO node_trigram(rowid, name, file) VALUES (?1, ?2, ?3)",
                params![id, search_text, fold_text(file)],
            )?;
        }
    }
    let mut edge = tx.prepare("INSERT OR IGNORE INTO edge(src, dst, kind, confidence, weight) VALUES (?1, ?2, ?3, ?4, ?5)")?;
    for e in &dg.edges {
        let (Some(a), Some(b)) = (node_ids.get(e.src.as_str()), node_ids.get(e.dst.as_str()))
        else {
            continue;
        };
        let weight = e.weight.as_ref().and_then(|w| w.as_f64()).unwrap_or(1.0);
        edge.execute(params![
            a,
            b,
            e.relation,
            e.confidence.as_deref().unwrap_or("EXTRACTED"),
            weight
        ])?;
    }
    Ok(node_ids.len())
}

pub struct StandaloneDiscoveryInput<'a> {
    pub project: &'a str,
    pub repo: &'a str,
    pub branch: Option<&'a str>,
    pub commit: Option<&'a str>,
    pub ancestors: Vec<String>,
    /// A normalized DiscoveryGraph or a raw Graphify graph.json v1.
    pub graph: &'a Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoveryStatus {
    Created,
    Replaced,
    Stale,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandaloneDiscoveryResult {
    pub id: i64,
    pub status: DiscoveryStatus,
    pub producer: String,
    pub nodes: usize,
    pub edges: usize,
    pub communities: usize,
}

/// Ingests a standalone discovery graph (normalized, or raw Graphify graph.json v1). Attaches to the active repo_state submission
/// when there is one, or creates a 'discovery-graph' submission and repo_state. A commit that is an ancestor of the current one is
/// stale and changes nothing. Roles dev and admin only (HttpError 403); 422 missing_field:<name> | invalid_discovery_graph |
/// secret_found; 404 project_not_found.
pub fn ingest_standalone_discovery(
    store: &Store,
    user: &User,
    input: &StandaloneDiscoveryInput,
) -> Result<StandaloneDiscoveryResult> {
    require_role(user, &[Role::Dev, Role::Admin])?;
    if input.project.is_empty() {
        return Err(HttpError::new(422, "missing_field:project").into());
    }
    if input.repo.is_empty() {
        return Err(HttpError::new(422, "missing_field:repo").into());
    }
    let (project_id, default_branch): (i64, String) = store
        .read(|c| {
            Ok(c.query_row(
                "SELECT id, default_branch FROM projects WHERE slug = ?1",
                [input.project],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
        })?
        .ok_or_else(|| HttpError::new(404, "project_not_found"))?;
    let dg = normalize_graphify_json(input.graph).map_err(|_| invalid())?;
    assert_no_secrets(&dg)?;
    let branch = input
        .branch
        .filter(|b| !b.is_empty())
        .unwrap_or(&default_branch);
    let commit = input.commit.unwrap_or("");
    let ancestors_json = json!(input.ancestors).to_string();
    let result = |id, status| StandaloneDiscoveryResult {
        id,
        status,
        producer: dg.producer.clone(),
        nodes: dg.nodes.len(),
        edges: dg.edges.len(),
        communities: dg.communities.len(),
    };

    store.write(|c| {
        let tx = c.transaction()?;
        let rsk = rsk_of(project_id, input.repo, branch);
        let state: Option<(i64, String, String, String)> = tx
            .query_row(
                "SELECT r.submission_id, r.\"commit\", r.ancestors_json, s.kind FROM repo_state r JOIN submissions s ON s.id = r.submission_id
                 WHERE r.project_id = ?1 AND r.repo = ?2 AND r.branch = ?3",
                params![project_id, input.repo, branch],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let out = if let Some((sub_id, current, current_ancestors, kind)) = state {
            if !commit.is_empty() && commit != current && !input.ancestors.contains(&current) {
                let theirs: Vec<String> = serde_json::from_str(&current_ancestors).unwrap_or_default();
                if theirs.iter().any(|a| a == commit) {
                    return Ok(result(sub_id, DiscoveryStatus::Stale));
                }
            }
            ingest_discovery_tx(&tx, &rsk, &dg)?;
            if kind == "discovery-graph" && !commit.is_empty() {
                tx.execute(
                    "UPDATE repo_state SET \"commit\" = ?1, ancestors_json = ?2, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE project_id = ?3 AND repo = ?4 AND branch = ?5",
                    params![commit, ancestors_json, project_id, input.repo, branch],
                )?;
            }
            result(sub_id, DiscoveryStatus::Replaced)
        } else {
            tx.execute(
                "INSERT INTO submissions(project_id, kind, submitter_id, repo, branch, \"commit\", ancestors_json, summary) VALUES (?1, 'discovery-graph', ?2, ?3, ?4, ?5, ?6, 'discovery-graph')",
                params![project_id, user.id, input.repo, branch, commit, ancestors_json],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO repo_state(project_id, repo, branch, submission_id, \"commit\", ancestors_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![project_id, input.repo, branch, id, commit, ancestors_json],
            )?;
            ingest_discovery_tx(&tx, &rsk, &dg)?;
            result(id, DiscoveryStatus::Created)
        };
        tx.commit()?;
        Ok(out)
    })
}
