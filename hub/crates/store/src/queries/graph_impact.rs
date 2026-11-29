//! Who is affected if a symbol changes, read from the code graph of the latest submission of each repo (src/queries/graph-impact.ts).
use super::common::{
    empty, find_project, json_list, select_states, sym_row, Empty, RepoState, SymRow, SYM_COLUMNS,
};
use super::flows::{has_graph, step_of, FlowStep};
use anyhow::Result;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Risk {
    Critical,
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Serialize)]
pub struct Reached {
    #[serde(flatten)]
    pub step: FlowStep,
    pub via: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GraphLevel {
    pub depth: usize,
    pub symbols: Vec<Reached>,
    pub truncated: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct RouteRef {
    pub verb: String,
    pub path: String,
    pub repo: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CrossRepo {
    pub repo: String,
    pub route: String,
    pub consumer: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Epistemic {
    pub bound: &'static str,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GraphImpact {
    pub target: FlowStep,
    pub counts: Vec<usize>,
    pub levels: Vec<GraphLevel>,
    pub flows: Vec<String>,
    pub modules: Vec<String>,
    pub routes: Vec<RouteRef>,
    pub cross_repo: Vec<CrossRepo>,
    pub risk: Risk,
    pub epistemic: Epistemic,
    pub staleness: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct GraphAmbiguous {
    pub candidates: Vec<FlowStep>,
    pub reason: &'static str,
}

pub enum GraphImpactResult {
    Impact(Box<GraphImpact>),
    Ambiguous(GraphAmbiguous),
    Empty(Empty),
    /// The target does not resolve in a submission with a graph: the caller gives the by-name answer.
    NoGraph,
}

/// Edge kinds a change travels backwards along. `uses_entity` is a guess and is never followed.
const KINDS: &str = "[\"calls\",\"imports\",\"extends\",\"implements\",\"injects\"]";
const MAX_PER_LEVEL: usize = 30;
const DEFAULT_DEPTH: usize = 3;
const GRAPH_SYMBOL: &str = "n.kind = 'symbol' AND substr(n.key, 1, 10) <> 'discovery:'";

pub struct RiskInput {
    pub direct: usize,
    pub flows: usize,
    pub modules: usize,
    pub total: usize,
}

/// Risk band from the size of the blast radius; the thresholds are inclusive.
pub fn risk_of(n: &RiskInput) -> Risk {
    if n.direct >= 30 || n.flows >= 5 || n.modules >= 5 || n.total >= 200 {
        Risk::Critical
    } else if n.direct >= 15 || n.flows >= 3 || n.modules >= 3 || n.total >= 100 {
        Risk::High
    } else if n.direct >= 5 || n.total >= 30 {
        Risk::Medium
    } else {
        Risk::Low
    }
}

pub fn staleness(
    c: &Connection,
    project_id: i64,
    state: &RepoState,
    head: Option<&str>,
) -> Result<&'static str> {
    let Some(head) = head.filter(|h| !h.is_empty()) else {
        return Ok("unknown");
    };
    if head == state.commit {
        return Ok("current");
    }
    // A head the hub never received (local commits) says nothing: unknown. A known head is behind-of when its ancestors hold the indexed commit.
    let mut q = c.prepare("SELECT ancestors_json FROM submissions WHERE project_id = ?1 AND repo = ?2 AND \"commit\" = ?3")?;
    let known: Vec<String> = q
        .query_map(params![project_id, state.repo, head], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if known.is_empty() {
        return Ok("unknown");
    }
    let holds = |json: &String| {
        serde_json::from_str::<Vec<String>>(json).is_ok_and(|a| a.contains(&state.commit))
    };
    Ok(if known.iter().any(holds) {
        "behind"
    } else {
        "diverged"
    })
}

/// How current the index behind a code answer is against `head`; "unknown" without a head, without an index, or when repos disagree
/// (src/hub-tool.ts stalenessFor).
pub fn staleness_for(
    c: &Connection,
    project: &str,
    repo: Option<&str>,
    branch: Option<&str>,
    head: Option<&str>,
) -> Result<&'static str> {
    if head.is_none_or(str::is_empty) {
        return Ok("unknown");
    }
    let Some(p) = super::common::find_project(c, project)? else {
        return Ok("unknown");
    };
    let mut values: Vec<&'static str> = Vec::new();
    for s in super::common::select_states(c, &p, branch)?
        .iter()
        .filter(|s| repo.is_none_or(|r| s.repo == r))
    {
        let v = staleness(c, p.id, s, head)?;
        if !values.contains(&v) {
            values.push(v);
        }
    }
    Ok(if values.len() == 1 {
        values[0]
    } else {
        "unknown"
    })
}

#[derive(Default)]
pub struct ImpactOptions<'a> {
    pub branch: Option<&'a str>,
    pub depth: Option<usize>,
    pub head: Option<&'a str>,
}

fn step(state: &RepoState, r: &SymRow) -> FlowStep {
    step_of(state, &r.name, &r.file, r.line, None)
}

/// Who is affected if `target` changes: callers, importers, subclasses, implementers and injectors level by level (visited
/// set, 30 symbols per level), the flows, modules and routes they touch, and the consumers in other repos linked to a
/// provider route that was reached. `NoGraph` when the target does not resolve in a submission with a graph; repos in scope
/// without a graph make the answer a lower bound. A class or interface stands for itself and its members.
pub fn graph_impact(
    c: &Connection,
    project: &str,
    target: &str,
    opts: &ImpactOptions,
) -> Result<GraphImpactResult> {
    let Some(p) = find_project(c, project)? else {
        return Ok(GraphImpactResult::Empty(empty("project_not_found")));
    };
    let all = select_states(c, &p, opts.branch)?;
    let mut states: Vec<&RepoState> = Vec::new();
    let mut bare: Vec<String> = Vec::new();
    for s in &all {
        if has_graph(c, &s.rsk)? {
            states.push(s);
        } else {
            bare.push(s.repo.clone());
        }
    }
    if states.is_empty() {
        return Ok(GraphImpactResult::NoGraph);
    }

    let mut hits: Vec<(&RepoState, SymRow)> = Vec::new();
    let no_dot = i64::from(!target.contains('.'));
    for state in &states {
        let mut q = c.prepare(&format!(
            "SELECT {SYM_COLUMNS} FROM node n WHERE {GRAPH_SYMBOL} AND n.rsk = ?1 AND json_extract(n.attrs, '$.symbol_kind') <> 'ctor'
               AND (n.qualified = ?2 OR substr(n.qualified, -(length(?2) + 1)) = '.' || ?2 OR (?3 = 1 AND n.name = ?2)) ORDER BY n.file, n.line"
        ))?;
        for row in q.query_map(params![state.rsk, target, no_dot], sym_row)? {
            hits.push((state, row?));
        }
    }
    let exact: Vec<usize> = (0..hits.len())
        .filter(|i| hits[*i].1.qualified.as_deref() == Some(target))
        .collect();
    let found: Vec<usize> = if exact.is_empty() {
        (0..hits.len()).collect()
    } else {
        exact
    };
    if found.is_empty() {
        return Ok(GraphImpactResult::NoGraph);
    }
    if found.len() > 1 {
        return Ok(GraphImpactResult::Ambiguous(GraphAmbiguous {
            candidates: found
                .iter()
                .map(|i| step(hits[*i].0, &hits[*i].1))
                .collect(),
            reason: "ambiguous",
        }));
    }
    let (state, root) = (&hits[found[0]].0, &hits[found[0]].1);
    let rsk = &state.rsk;
    let root_q = root.qualified.clone().unwrap_or_default();

    // Seeds: the target and, for a type, its members.
    let seeds: Vec<(i64, String)> = {
        let mut q = c.prepare(&format!(
            "SELECT n.id, n.key FROM node n WHERE {GRAPH_SYMBOL} AND n.rsk = ?1 AND (n.id = ?2 OR (n.file = ?3 AND substr(n.qualified, 1, length(?4) + 1) = ?4 || '.'))"
        ))?;
        let rows = q.query_map(params![rsk, root.id, root.file, root_q], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut key_of: HashMap<i64, String> = seeds.iter().cloned().collect();
    let mut visited: HashSet<i64> = seeds.iter().map(|s| s.0).collect();
    let mut reached_q = c.prepare(
        "SELECT e.src, e.kind FROM edge e WHERE e.dst IN (SELECT value FROM json_each(?1)) AND e.kind IN (SELECT value FROM json_each(?2))
           AND e.reason IS NOT NULL ORDER BY e.rowid",
    )?;
    let mut symbols_q = c.prepare(&format!("SELECT {SYM_COLUMNS} FROM node n WHERE {GRAPH_SYMBOL} AND n.rsk = ?1 AND n.id IN (SELECT value FROM json_each(?2))"))?;

    let max_depth = opts.depth.unwrap_or(DEFAULT_DEPTH).max(1);
    let mut levels: Vec<GraphLevel> = Vec::new();
    let mut counts: Vec<usize> = Vec::new();
    let mut affected: Vec<SymRow> = Vec::new();
    let mut frontier: Vec<i64> = seeds.iter().map(|s| s.0).collect();
    let mut depth = 1;
    while depth <= max_depth && !frontier.is_empty() {
        let mut via: Vec<(i64, String)> = Vec::new();
        let edges: Vec<(i64, String)> = reached_q
            .query_map(params![json_list(&frontier), KINDS], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        for (src, kind) in edges {
            if !visited.contains(&src) && !via.iter().any(|v| v.0 == src) {
                via.push((src, kind));
            }
        }
        let ids: Vec<i64> = via.iter().map(|v| v.0).collect();
        let mut rows: Vec<SymRow> = symbols_q
            .query_map(params![rsk, json_list(&ids)], sym_row)?
            .collect::<rusqlite::Result<_>>()?;
        rows.sort_by(|a, b| {
            a.file
                .cmp(&b.file)
                .then(a.line.cmp(&b.line))
                .then_with(|| a.sym_id.cmp(&b.sym_id))
        });
        for r in &rows {
            visited.insert(r.id);
            key_of.insert(r.id, r.sym_id.clone());
        }
        if rows.is_empty() {
            break;
        }
        counts.push(rows.len());
        let kind_of: HashMap<i64, &str> = via.iter().map(|v| (v.0, v.1.as_str())).collect();
        levels.push(GraphLevel {
            depth,
            symbols: rows
                .iter()
                .take(MAX_PER_LEVEL)
                .map(|r| Reached {
                    step: step(state, r),
                    via: kind_of[&r.id].to_string(),
                })
                .collect(),
            truncated: rows.len().saturating_sub(MAX_PER_LEVEL),
        });
        frontier = rows.iter().map(|r| r.id).collect();
        affected.extend(rows);
        depth += 1;
    }
    if counts.is_empty() {
        counts.push(0);
    }

    let touched_ids = json_list(&visited.iter().copied().collect::<Vec<_>>());
    let touched_keys = json_list(
        &visited
            .iter()
            .map(|i| key_of[i].as_str())
            .collect::<Vec<_>>(),
    );
    let flows: Vec<String> = {
        let mut q = c.prepare(
            "SELECT DISTINCT f.name FROM edge e JOIN node f ON f.id = e.src WHERE e.kind = 'step' AND f.kind = 'flow' AND substr(f.key, 1, 10) <> 'discovery:' AND f.rsk = ?1
               AND e.dst IN (SELECT value FROM json_each(?2)) ORDER BY f.name",
        )?;
        let rows = q.query_map(params![rsk, touched_ids], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut modules: Vec<String> = affected
        .iter()
        .map(|r| r.module.clone().unwrap_or_default())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    modules.sort();
    let routes: Vec<RouteRef> = {
        let mut q = c.prepare(
            "SELECT DISTINCT json_extract(n.attrs, '$.verb'), json_extract(n.attrs, '$.path') FROM node n WHERE n.kind = 'route' AND substr(n.key, 1, 10) <> 'discovery:' AND n.rsk = ?1
               AND json_extract(n.attrs, '$.handler') IN (SELECT value FROM json_each(?2)) ORDER BY 2, 1",
        )?;
        let rows = q.query_map(params![rsk, touched_keys], |r| {
            Ok(RouteRef {
                verb: r.get(0)?,
                path: r.get(1)?,
                repo: state.repo.clone(),
            })
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };

    // One boundary: consumers in other repos linked to a provider route that was reached.
    struct Linked {
        verb: String,
        path: String,
        repo: String,
        branch: String,
        sub: i64,
        rsk: String,
        symbol: String,
    }
    let linked: Vec<Linked> = {
        let mut q = c.prepare(
            "SELECT json_extract(p.attrs, '$.verb'), json_extract(p.attrs, '$.path'), rs.repo, rs.branch, rs.submission_id, cn.rsk, json_extract(cn.attrs, '$.symbol')
             FROM node p JOIN edge e ON e.dst = p.id AND e.kind = 'contract_link' JOIN node cn ON cn.id = e.src
               JOIN repo_state rs ON rs.project_id = ?3 AND rs.project_id || '|' || rs.repo || '|' || rs.branch = cn.rsk
             WHERE p.kind = 'contract' AND substr(p.key, 1, 10) <> 'discovery:' AND p.rsk = ?1 AND json_extract(p.attrs, '$.role') = 'provider'
               AND json_extract(p.attrs, '$.symbol') IN (SELECT value FROM json_each(?2))",
        )?;
        let rows = q.query_map(params![rsk, touched_keys, p.id], |r| {
            Ok(Linked {
                verb: r.get(0)?,
                path: r.get(1)?,
                repo: r.get(2)?,
                branch: r.get(3)?,
                sub: r.get(4)?,
                rsk: r.get(5)?,
                symbol: r.get(6)?,
            })
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let rank = |l: &Linked| {
        (if l.branch == p.default_branch {
            1_000_000_000i64
        } else {
            0
        }) + l.sub
    };
    let mut best: Vec<(String, Linked)> = Vec::new();
    for l in linked {
        let key = format!("{}|{} {}|{}", l.repo, l.verb, l.path, l.symbol);
        match best.iter_mut().find(|b| b.0 == key) {
            Some(cur) => {
                if rank(&l) > rank(&cur.1) {
                    cur.1 = l;
                }
            }
            None => best.push((key, l)),
        }
    }
    let mut name_q =
        c.prepare("SELECT qualified FROM node WHERE rsk = ?1 AND kind = 'symbol' AND key = ?2")?;
    let mut cross_repo: Vec<CrossRepo> = Vec::new();
    for (_, l) in &best {
        let name: Option<String> = name_q
            .query_row(params![l.rsk, l.symbol], |r| r.get(0))
            .ok()
            .flatten();
        cross_repo.push(CrossRepo {
            repo: l.repo.clone(),
            route: format!("{} {}", l.verb, l.path),
            consumer: name.unwrap_or_else(|| l.symbol.clone()),
        });
    }
    cross_repo.sort_by(|a, b| {
        a.repo
            .cmp(&b.repo)
            .then_with(|| a.route.cmp(&b.route))
            .then_with(|| a.consumer.cmp(&b.consumer))
    });

    let mut reasons: Vec<String> = Vec::new();
    if root.kind == "interface" {
        reasons.push("đích là interface: nơi dùng qua kiểu cài đặt có thể thiếu".into());
    }
    let seed_json = json_list(&seeds.iter().map(|s| s.0).collect::<Vec<_>>());
    if c.prepare(
        "SELECT 1 FROM edge WHERE kind = 'injects' AND reason IS NOT NULL AND (dst IN (SELECT value FROM json_each(?1)) OR src IN (SELECT value FROM json_each(?1))) LIMIT 1",
    )?
    .exists([&seed_json])?
    {
        reasons.push("đích có cạnh injects: nơi dùng qua DI có thể thiếu".into());
    }
    // The graph keeps (symbol, cause, count) and no call name, so an unresolved call cannot be tied to this target: the reason is repo-wide.
    let mut unresolved = false;
    for s in &states {
        if c.prepare("SELECT 1 FROM node WHERE rsk = ?1 AND kind = 'symbol' AND json_extract(attrs, '$.unresolved') IS NOT NULL LIMIT 1")?.exists([&s.rsk])? {
            unresolved = true;
        }
    }
    if unresolved {
        reasons.push(
            "repo có lời gọi chưa phân giải (g_unresolved): có thể còn nơi gọi chưa thấy".into(),
        );
    }
    if !bare.is_empty() {
        reasons.push(format!(
            "repo chưa có đồ thị: {}; nơi dùng ở đó chưa được tính",
            bare.join(", ")
        ));
    }

    let total: usize = counts.iter().sum();
    Ok(GraphImpactResult::Impact(Box::new(GraphImpact {
        target: step(state, root),
        risk: risk_of(&RiskInput {
            direct: counts[0],
            flows: flows.len(),
            modules: modules.len(),
            total,
        }),
        counts,
        levels,
        flows,
        modules,
        routes,
        cross_repo,
        epistemic: Epistemic {
            bound: if reasons.is_empty() { "exact" } else { "lower" },
            reasons,
        },
        staleness: staleness(c, p.id, state, opts.head)?,
    })))
}

#[derive(Debug, Clone, Serialize)]
pub struct NoGraphMarks {
    pub graph: &'static str,
    pub reason: &'static str,
    pub epistemic: Epistemic,
    pub staleness: &'static str,
}

/// Marks of the by-name answer given when `graph_impact` found no graph answer: no graph behind it, so it is a lower bound.
pub fn no_graph_marks(
    c: &Connection,
    project: &str,
    branch: Option<&str>,
    head: Option<&str>,
) -> Result<Option<NoGraphMarks>> {
    let Some(p) = find_project(c, project)? else {
        return Ok(None);
    };
    let all = select_states(c, &p, branch)?;
    let mut bare = Vec::new();
    for s in &all {
        if !has_graph(c, &s.rsk)? {
            bare.push(s.repo.clone());
        }
    }
    let mut values: Vec<&'static str> = Vec::new();
    for s in &all {
        let v = staleness(c, p.id, s, head)?;
        if !values.contains(&v) {
            values.push(v);
        }
    }
    let reason = if bare.is_empty() {
        "đích không có trong đồ thị của repo nào".to_string()
    } else {
        format!("repo chưa có đồ thị: {}", bare.join(", "))
    };
    Ok(Some(NoGraphMarks {
        graph: "absent",
        reason: "chưa có đồ thị",
        epistemic: Epistemic {
            bound: "lower",
            reasons: vec![reason],
        },
        staleness: if values.len() == 1 {
            values[0]
        } else {
            "unknown"
        },
    }))
}
