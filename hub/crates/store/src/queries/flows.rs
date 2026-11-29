//! Flows whose steps hold a symbol matching a keyword query (src/queries/flows.ts), read from the flow, step and symbol
//! nodes of the graph.
use super::common::{
    code_source, find_project, select_states, Answer, RepoState, Source, SourceKind,
};
use super::r#ref::{at_of, encode_ref};
use crate::reply::{decode_cursor, page_object, Call, MAX_REPLY_BYTES};
use anyhow::Result;
use ctxhub_core::text::fts_terms;
use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// A step of a flow; `confidence`/`reason` appear only on a step that is a guess (an entity reached by a low-confidence edge).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FlowStep {
    pub name: String,
    pub at: String,
    #[serde(rename = "ref")]
    pub reference: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confidence: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FlowHit {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub repo: String,
    pub steps: Vec<FlowStep>,
    pub hits: usize,
}

struct StepRow {
    key: String,
    name: String,
    file: String,
    line: Option<i64>,
}

struct EntityRow {
    key: String,
    name: String,
    file: String,
    line: Option<i64>,
    confidence: String,
    reason: String,
}

/// Symbols one keyword query may match in one repo before flows are gathered.
const MATCH_LIMIT: usize = 200;

/// Does the repo-branch carry graph nodes? (An index from an older engine has none.) The graph leaves these traces: route
/// and contract nodes, files with a source hash, flows, edges that carry a reason (the index's calls have none) and symbols the index
/// does not list (they have no signature).
pub fn has_graph(c: &Connection, rsk: &str) -> Result<bool> {
    Ok(c.prepare_cached(
        "SELECT 1 FROM node WHERE rsk = ?1 AND substr(key, 1, 10) <> 'discovery:' AND (kind IN ('route', 'contract')
            OR (kind = 'file' AND json_extract(attrs, '$.source_hash') IS NOT NULL)
            OR kind = 'flow'
            OR (kind = 'symbol' AND json_extract(attrs, '$.signature') IS NULL)
            OR EXISTS (SELECT 1 FROM edge e WHERE e.src = node.id AND e.reason IS NOT NULL)) LIMIT 1",
    )?
    .exists([rsk])?)
}

pub fn step_of(
    state: &RepoState,
    name: &str,
    file: &str,
    line: Option<i64>,
    guess: Option<(&str, &str)>,
) -> FlowStep {
    let source: Source = code_source(state, file, line, None, SourceKind::Code);
    FlowStep {
        name: name.to_string(),
        at: at_of(&source),
        reference: encode_ref(&source),
        confidence: guess.map(|g| g.0.to_string()),
        reason: guess.map(|g| g.1.to_string()),
    }
}

/// What a caller passes besides the query: the repo filter, the page cursor, a match limit, the call `more` points at and
/// the byte cap of a page.
#[derive(Default)]
pub struct FlowOptions<'a> {
    pub repo: Option<&'a str>,
    pub branch: Option<&'a str>,
    pub cursor: Option<&'a str>,
    pub limit: Option<usize>,
    pub call: Option<Call>,
    pub max_bytes: Option<usize>,
}

/// Flows whose steps hold a symbol matching `query` (FTS over name, qualified name, summary and routes), best total match
/// first, plus matching symbols that lie on no flow. Reads the latest submission of each repo-branch in scope; a repo
/// without a graph yields `graph: "absent"` and a reason. The answer is the JSON of a `FlowAnswer`.
pub fn find_flows(
    c: &Connection,
    project: &str,
    query: &str,
    opts: &FlowOptions,
) -> Result<Answer<Value>> {
    let Some(p) = find_project(c, project)? else {
        return Ok(Answer::empty("project_not_found"));
    };
    let call = opts.call.clone().unwrap_or_else(|| {
        let mut args = json!({ "mode": "find", "q": query, "project": project });
        if let Some(r) = opts.repo {
            args["repo"] = json!(r);
        }
        if let Some(b) = opts.branch {
            args["branch"] = json!(b);
        }
        Call::keyed("hub", "hub:find", args)
    });
    let key = call.key.clone().unwrap_or_else(|| call.tool.clone());
    let start = decode_cursor(&key, opts.cursor)?;
    let states: Vec<RepoState> = select_states(c, &p, opts.branch)?
        .into_iter()
        .filter(|s| opts.repo.is_none_or(|r| s.repo == r))
        .collect();
    if states.is_empty() {
        return Ok(Answer::empty("no_index"));
    }
    let mut graphed = Vec::new();
    let mut without_graph = Vec::new();
    for s in &states {
        if has_graph(c, &s.rsk)? {
            graphed.push(s);
        } else {
            without_graph.push(s.repo.clone());
        }
    }
    if graphed.is_empty() {
        return Ok(Answer::Found(
            json!({ "flows": [], "symbols": [], "graph": "absent", "reason": "chưa có đồ thị" }),
        ));
    }
    let limit = opts.limit.unwrap_or(MATCH_LIMIT);
    let mut capped = false;
    let Some(m) = fts_terms(query) else {
        return Ok(Answer::empty("no_match"));
    };

    let mut found: Vec<(f64, FlowHit)> = Vec::new();
    let mut loose: Vec<(f64, FlowStep)> = Vec::new();
    for state in graphed {
        let mut q = c.prepare_cached(
            "SELECT n.key, n.name, n.file, n.line, -bm25(node_fts) AS score FROM node_fts JOIN node n ON n.id = node_fts.rowid
             WHERE node_fts MATCH ?1 AND n.rsk = ?2 AND n.kind = 'symbol' AND substr(n.key, 1, 10) <> 'discovery:' ORDER BY bm25(node_fts), n.id LIMIT ?3",
        )?;
        let mut hits: Vec<(String, String, String, Option<i64>, f64)> = q
            .query_map(params![m, state.rsk, limit as i64 + 1], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    r.get(3)?,
                    r.get(4)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        if hits.len() > limit {
            capped = true;
            hits.truncate(limit);
        }
        if hits.is_empty() {
            continue;
        }
        let score_of: HashMap<&str, f64> = hits.iter().map(|h| (h.0.as_str(), h.4)).collect();
        let mut on_flow: HashSet<String> = HashSet::new();
        let matched = serde_json::to_string(&score_of.keys().collect::<Vec<_>>())?;
        // A flow holds a match when a step is the symbol, or a step uses the matched entity (the flow ends at the data it touches).
        let mut flows_q = c.prepare_cached(
            "SELECT f.id, f.key, f.name, json_extract(f.attrs, '$.kind') FROM node f WHERE f.kind = 'flow' AND substr(f.key, 1, 10) <> 'discovery:' AND f.rsk = ?1 AND EXISTS (
               SELECT 1 FROM edge st JOIN node s ON s.id = st.dst WHERE st.src = f.id AND st.kind = 'step'
                 AND (s.key IN (SELECT value FROM json_each(?2)) OR EXISTS (
                   SELECT 1 FROM edge u JOIN node t ON t.id = u.dst WHERE u.src = s.id AND u.kind = 'uses_entity' AND t.key IN (SELECT value FROM json_each(?2)))))
             ORDER BY f.key",
        )?;
        let flow_rows: Vec<(i64, String, String, Option<String>)> = flows_q
            .query_map(params![state.rsk, matched], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut steps_q = c.prepare_cached(
            "SELECT s.key, s.name, s.file, s.line FROM edge st JOIN node s ON s.id = st.dst WHERE st.src = ?1 AND st.kind = 'step' ORDER BY st.weight",
        )?;
        let mut ent_q = c.prepare_cached(
            "SELECT DISTINCT t.key, t.name, t.file, t.line, u.confidence, u.reason FROM edge u JOIN node t ON t.id = u.dst
             WHERE u.kind = 'uses_entity' AND t.key IN (SELECT value FROM json_each(?1))
               AND u.src IN (SELECT dst FROM edge WHERE src = ?2 AND kind = 'step') ORDER BY t.key",
        )?;
        for (flow_id, flow_key, label, kind) in flow_rows {
            let steps: Vec<StepRow> = steps_q
                .query_map([flow_id], |r| {
                    Ok(StepRow {
                        key: r.get(0)?,
                        name: r.get(1)?,
                        file: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        line: r.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            let in_flow: HashSet<&str> = steps.iter().map(|s| s.key.as_str()).collect();
            let entities: Vec<EntityRow> = ent_q
                .query_map(params![matched, flow_id], |r| {
                    Ok(EntityRow {
                        key: r.get(0)?,
                        name: r.get(1)?,
                        file: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        line: r.get(3)?,
                        confidence: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                        reason: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            let mut guessed: Vec<&EntityRow> = Vec::new();
            for e in &entities {
                if !in_flow.contains(e.key.as_str()) && !guessed.iter().any(|g| g.key == e.key) {
                    guessed.push(e);
                }
            }
            // Only real matches on the call steps count; an entity reached by a guessed edge may qualify a flow but never ranks it.
            let (mut score, mut count) = (0.0, 0usize);
            for st in &steps {
                if let Some(sc) = score_of.get(st.key.as_str()) {
                    score += sc;
                    count += 1;
                    on_flow.insert(st.key.clone());
                }
            }
            for g in &guessed {
                on_flow.insert(g.key.clone());
            }
            if count == 0 && guessed.is_empty() {
                continue;
            }
            let mut out: Vec<FlowStep> = steps
                .iter()
                .map(|st| step_of(state, &st.name, &st.file, st.line, None))
                .collect();
            out.extend(guessed.iter().map(|e| {
                step_of(
                    state,
                    &e.name,
                    &e.file,
                    e.line,
                    Some((&e.confidence, &e.reason)),
                )
            }));
            found.push((
                score,
                FlowHit {
                    id: flow_key,
                    label,
                    kind: kind.unwrap_or_default(),
                    repo: state.repo.clone(),
                    steps: out,
                    hits: count,
                },
            ));
        }
        for h in &hits {
            if !on_flow.contains(&h.0) {
                loose.push((h.4, step_of(state, &h.1, &h.2, h.3, None)));
            }
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    loose.sort_by(|a, b| b.0.total_cmp(&a.0));
    if found.is_empty() && loose.is_empty() {
        return Ok(Answer::empty("no_match"));
    }
    let mut base = json!({ "graph": "present" });
    if !without_graph.is_empty() {
        base["without_graph"] = json!(without_graph);
    }
    if capped {
        base["truncated"] = json!(true);
    }
    let lists = vec![
        (
            "flows".to_string(),
            found
                .iter()
                .map(|f| serde_json::to_value(&f.1))
                .collect::<Result<Vec<_>, _>>()?,
        ),
        (
            "symbols".to_string(),
            loose
                .iter()
                .map(|l| serde_json::to_value(&l.1))
                .collect::<Result<Vec<_>, _>>()?,
        ),
    ];
    Ok(Answer::Found(page_object(
        &base,
        &lists,
        &call,
        start,
        opts.max_bytes.unwrap_or(MAX_REPLY_BYTES),
    )))
}
