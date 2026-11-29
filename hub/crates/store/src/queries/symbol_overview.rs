//! The `hub` mode `overview`: what to read before editing one symbol or one file, in one answer. Built from the raw queries
//! behind symbol, impact and file history (never from their paged replies): callers and callees, the blast radius one level
//! out, the last changes, notes and knowledge. `q` is a symbol name, a repo file path or `path:line`
//! (src/queries/symbol-overview.ts). The file view, with its notes and knowledge, is queries::memory::file_history.
use super::common::{
    code_scope, qualified_of, sym_row, Answer, Scope, SymbolInfo, INDEX_SYMBOL, SYM_COLUMNS,
};
use super::graph_impact::{
    graph_impact, no_graph_marks, CrossRepo, Epistemic, GraphImpact, GraphImpactResult,
    ImpactOptions, Risk, RouteRef,
};
use super::memory::{file_history, FileView, NoteView};
use super::r#ref::{at_of, encode_ref};
use super::symbols::{get_symbol, SymbolResult};
use crate::reply::cut_text;
use anyhow::Result;
use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::{json, Value};

/// Depth-1 symbols kept (the spec fixes it); every other list is paged whole through `more`.
pub const PART_LIMIT: usize = 10;
const CHANGE_LIMIT: usize = 5;
const FILE_IMPACT_LIMIT: usize = 3;
/// Symbols of a file whose impact is computed to pick the top ones.
const FILE_CANDIDATES: i64 = 15;
const MESSAGE_CHARS: usize = 200;

#[derive(Debug, Clone, Serialize)]
pub struct Ref {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    pub at: String,
    #[serde(rename = "ref")]
    pub reference: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Depth1 {
    pub name: String,
    pub at: String,
    #[serde(rename = "ref")]
    pub reference: String,
    pub via: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Impact {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub risk: Option<Risk>,
    pub counts: Vec<usize>,
    pub flows: Vec<String>,
    pub routes: Vec<RouteRef>,
    pub cross_repo: Vec<CrossRepo>,
    pub epistemic: Epistemic,
    pub depth1: Vec<Depth1>,
    /// Symbols reached at level 1 when `depth1` was cut to PART_LIMIT.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub depth1_total: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graph: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Change {
    pub commit: String,
    pub date: String,
    pub message: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileImpact {
    pub symbol: String,
    pub risk: Risk,
    pub counts: Vec<usize>,
    pub flows: Vec<String>,
    pub routes: Vec<RouteRef>,
    pub cross_repo: Vec<CrossRepo>,
    pub epistemic: Epistemic,
    pub depth1: Vec<Depth1>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Target {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<i64>,
    pub repo: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SymbolOverview {
    pub target: Target,
    pub callers: Vec<Ref>,
    pub callees: Vec<Ref>,
    /// Symbol target: its depth-1 impact. File target: the impact of up to 3 top symbols is in `impacts`.
    pub impact: Impact,
    pub impacts: Vec<FileImpact>,
    pub changes: Vec<Change>,
    pub notes: Vec<Value>,
    pub knowledge: Vec<Value>,
    pub features: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OverviewAmbiguous {
    pub reason: &'static str,
    pub candidates: Vec<Ref>,
}

/// An empty answer; `no_symbol_at_line` also says which file and line were asked.
#[derive(Debug, Clone, Serialize)]
pub struct OverviewEmpty {
    pub items: Vec<()>,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum OverviewResult {
    Overview(Box<SymbolOverview>),
    Ambiguous(OverviewAmbiguous),
    Empty(OverviewEmpty),
}

fn plain_empty(reason: &str) -> OverviewResult {
    OverviewResult::Empty(OverviewEmpty {
        items: Vec::new(),
        reason: reason.into(),
        target: None,
        path: None,
    })
}

fn ref_of(s: &SymbolInfo) -> Ref {
    Ref {
        name: s.name.clone(),
        container: s.container.clone().filter(|c| !c.is_empty()),
        at: at_of(&s.source),
        reference: encode_ref(&s.source),
    }
}

/// A `path:line` split; None when `q` has no trailing `:digits`.
fn split_line(q: &str) -> Option<(&str, i64)> {
    let (path, line) = q.rsplit_once(':')?;
    (!path.is_empty() && !line.is_empty() && line.bytes().all(|b| b.is_ascii_digit()))
        .then(|| line.parse().ok().map(|l| (path, l)))?
}

const SOURCE_EXT: [&str; 26] = [
    "cs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "json", "sql", "md", "cshtml", "razor", "csproj",
    "sln", "xml", "yml", "yaml", "config", "go", "java", "vue", "html", "css", "scss", "txt",
    "ini",
];

/// A name that reads as a file path (a slash and an extension, or a known source extension); anything else skips the per-repo file lookup.
fn looks_like_path(q: &str) -> bool {
    if q.is_empty() || q.chars().any(char::is_whitespace) {
        return false;
    }
    let ext = q.rsplit_once('.').map(|(_, e)| e);
    let known = ext.is_some_and(|e| SOURCE_EXT[..24].iter().any(|k| k.eq_ignore_ascii_case(e)));
    known
        || (q.contains('/')
            && ext.is_some_and(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric())))
}

/// The file view in the named repo, else in the first repo of the scope that knows it.
fn file_in(
    c: &Connection,
    scope: &Scope,
    repo: Option<&str>,
    path: &str,
) -> Result<Option<(String, Option<String>, FileView)>> {
    let clean = path.trim().trim_start_matches("./");
    let repos: Vec<String> = match repo {
        Some(r) => vec![r.to_string()],
        None => scope.states.iter().map(|s| s.repo.clone()).collect(),
    };
    for r in repos {
        if let Answer::Found(view) = file_history(c, &scope.project.slug, &r, clean)? {
            let rsk = scope
                .states
                .iter()
                .find(|s| s.repo == r)
                .map(|s| s.rsk.clone());
            return Ok(Some((r, rsk, view)));
        }
    }
    Ok(None)
}

/// A note as the overview lists it: its own fields and, in place of `source`, the short citation (`at`) and the ref.
fn note_ref(n: &NoteView) -> Value {
    let mut v = serde_json::to_value(n).unwrap_or(Value::Null);
    if let Value::Object(m) = &mut v {
        m.remove("source");
        m.insert("at".into(), Value::String(at_of(&n.source)));
        m.insert("ref".into(), Value::String(encode_ref(&n.source)));
    }
    v
}

fn changes_of(view: Option<&FileView>) -> Vec<Change> {
    view.map(|v| {
        v.commits
            .iter()
            .take(CHANGE_LIMIT)
            .map(|c| Change {
                commit: c.hash.clone(),
                date: c.date.clone(),
                message: cut_text(&c.message, MESSAGE_CHARS),
                source: at_of(&c.source),
            })
            .collect()
    })
    .unwrap_or_default()
}

#[derive(PartialEq)]
enum Status {
    Ok,
    Absent,
    Ambiguous,
}

pub struct OverviewScope<'a> {
    pub repo: Option<&'a str>,
    pub branch: Option<&'a str>,
    pub head: Option<&'a str>,
}

fn none_impact(epistemic: Epistemic) -> Impact {
    Impact {
        risk: None,
        counts: Vec::new(),
        flows: Vec::new(),
        routes: Vec::new(),
        cross_repo: Vec::new(),
        epistemic,
        depth1: Vec::new(),
        depth1_total: None,
        graph: None,
    }
}

fn impact_of(
    c: &Connection,
    project: &str,
    qualified: &str,
    scope: &OverviewScope,
) -> Result<(Status, Impact)> {
    // Default depth: risk, counts, flows, routes and cross_repo are the same as mode impact; only the symbol list is cut to level 1.
    let g = graph_impact(
        c,
        project,
        qualified,
        &ImpactOptions {
            branch: scope.branch,
            depth: None,
            head: scope.head,
        },
    )?;
    match g {
        GraphImpactResult::NoGraph => {
            let marks = no_graph_marks(c, project, scope.branch, scope.head)?;
            let epistemic = marks.map_or(
                Epistemic {
                    bound: "lower",
                    reasons: vec!["chưa có đồ thị".into()],
                },
                |m| m.epistemic,
            );
            let mut i = none_impact(epistemic);
            i.graph = Some("absent");
            Ok((Status::Absent, i))
        }
        GraphImpactResult::Empty(_) | GraphImpactResult::Ambiguous(_) => Ok((
            Status::Ambiguous,
            none_impact(Epistemic {
                bound: "lower",
                reasons: vec!["ambiguous: đích không phân giải duy nhất trong đồ thị".into()],
            }),
        )),
        GraphImpactResult::Impact(g) => Ok((Status::Ok, shape(&g))),
    }
}

fn shape(g: &GraphImpact) -> Impact {
    let first = g
        .levels
        .first()
        .map(|l| l.symbols.as_slice())
        .unwrap_or(&[]);
    Impact {
        risk: Some(g.risk),
        counts: g.counts.clone(),
        flows: g.flows.clone(),
        routes: g.routes.clone(),
        cross_repo: g.cross_repo.clone(),
        epistemic: g.epistemic.clone(),
        depth1_total: (g.counts.first().copied().unwrap_or(0) > PART_LIMIT).then(|| g.counts[0]),
        depth1: first
            .iter()
            .take(PART_LIMIT)
            .map(|s| Depth1 {
                name: s.step.name.clone(),
                at: s.step.at.clone(),
                reference: s.step.reference.clone(),
                via: s.via.clone(),
            })
            .collect(),
        graph: None,
    }
}

pub fn symbol_overview(
    c: &Connection,
    project: &str,
    q: &str,
    scope: &OverviewScope,
) -> Result<OverviewResult> {
    let term = q.trim();
    let code = match code_scope(c, project, scope.branch)? {
        Answer::Found(s) => s,
        Answer::Empty(e) => {
            return Ok(OverviewResult::Empty(OverviewEmpty {
                items: Vec::new(),
                reason: e.reason,
                target: None,
                path: None,
            }))
        }
    };
    let whole = if looks_like_path(term) {
        file_in(c, &code, scope.repo, term)?
    } else {
        None
    };
    if let Some(w) = whole {
        return Ok(OverviewResult::Overview(Box::new(file_overview(
            c, project, w, scope,
        )?)));
    }
    let at = split_line(term);
    let in_file = match at {
        Some((p, _)) if looks_like_path(p) => file_in(c, &code, scope.repo, p)?,
        _ => None,
    };
    if let (Some((_, line)), Some(f)) = (at, &in_file) {
        let Some(row) = symbol_at(c, f.1.as_deref(), &f.2.path, line)? else {
            return Ok(OverviewResult::Empty(OverviewEmpty {
                items: Vec::new(),
                reason: "no_symbol_at_line".into(),
                target: Some(json!({ "kind": "file", "file": f.2.path, "line": line })),
                path: None,
            }));
        };
        let name = qualified_of(&row.name, row.container.as_deref());
        return symbol_view(
            c,
            project,
            &name,
            scope,
            Some((&f.2.path, row.line.unwrap_or(0))),
        );
    }
    // A `path:line` that names a file no repo has is a missing file, not a symbol called "path:18".
    if let Some((p, _)) = at {
        if looks_like_path(p) {
            return Ok(OverviewResult::Empty(OverviewEmpty {
                items: Vec::new(),
                reason: "file_not_found".into(),
                target: None,
                path: Some(p.to_string()),
            }));
        }
    }
    symbol_view(c, project, term, scope, None)
}

/// The innermost symbol whose span holds `line`.
fn symbol_at(
    c: &Connection,
    rsk: Option<&str>,
    file: &str,
    line: i64,
) -> Result<Option<super::common::SymRow>> {
    let Some(rsk) = rsk else { return Ok(None) };
    let mut q = c.prepare(&format!(
        "SELECT {SYM_COLUMNS} FROM node n WHERE {INDEX_SYMBOL} AND n.rsk = ?1 AND n.file = ?2 AND n.line <= ?3 AND coalesce(n.end_line, n.line) >= ?3
         ORDER BY coalesce(n.end_line, n.line) - n.line, n.line DESC, n.id LIMIT 1"
    ))?;
    let mut rows = q.query_map(params![rsk, file, line], sym_row)?;
    Ok(rows.next().transpose()?)
}

fn symbol_view(
    c: &Connection,
    project: &str,
    name: &str,
    scope: &OverviewScope,
    only: Option<(&str, i64)>,
) -> Result<OverviewResult> {
    let mut found = get_symbol(c, project, name, scope.branch)?;
    if let SymbolResult::Empty(e) = &found {
        return Ok(plain_empty(&e.reason));
    }
    if let SymbolResult::Ambiguous(a) = &found {
        // A `path:line` names one symbol even when its name is shared; otherwise the caller must choose.
        let exact: Vec<&SymbolInfo> = only.map_or(Vec::new(), |(f, l)| {
            a.candidates
                .iter()
                .filter(|c| c.source.file == f && c.source.line == Some(l))
                .collect()
        });
        let ambiguous = || {
            OverviewResult::Ambiguous(OverviewAmbiguous {
                reason: "ambiguous",
                candidates: a.candidates.iter().map(ref_of).collect(),
            })
        };
        if exact.len() != 1 {
            return Ok(ambiguous());
        }
        let again = get_symbol(
            c,
            project,
            &qualified_of(&exact[0].name, exact[0].container.as_deref()),
            scope.branch,
        )?;
        match again {
            SymbolResult::One(_) => found = again,
            _ => return Ok(ambiguous()),
        }
    }
    let SymbolResult::One(one) = found else {
        unreachable!()
    };
    let symbol = &one.symbol;
    let code = code_scope(c, project, scope.branch)?.found();
    let hist = match &code {
        Some(s) => file_in(c, s, Some(&symbol.repo), &symbol.source.file)?,
        None => None,
    };
    let (_, impact) = impact_of(
        c,
        project,
        &qualified_of(&symbol.name, symbol.container.as_deref()),
        scope,
    )?;
    let mut features: Vec<String> = one.feature.iter().cloned().collect();
    for f in hist.iter().flat_map(|h| h.2.features.iter()) {
        if !features.contains(f) {
            features.push(f.clone());
        }
    }
    Ok(OverviewResult::Overview(Box::new(SymbolOverview {
        target: Target {
            kind: "symbol",
            name: Some(symbol.name.clone()),
            at: Some(at_of(&symbol.source)),
            reference: Some(encode_ref(&symbol.source)),
            container: symbol.container.clone().filter(|c| !c.is_empty()),
            file: symbol.source.file.clone(),
            line: symbol.source.line,
            repo: symbol.repo.clone(),
        },
        callers: one.callers.iter().map(ref_of).collect(),
        callees: one.callees.iter().map(ref_of).collect(),
        impact,
        impacts: Vec::new(),
        changes: changes_of(hist.as_ref().map(|h| &h.2)),
        notes: {
            let mut all: Vec<&NoteView> = one.notes.iter().collect();
            if let Some(h) = &hist {
                all.extend(
                    h.2.notes
                        .iter()
                        .filter(|n| !one.notes.iter().any(|o| o.id == n.id)),
                );
            }
            all.into_iter().map(note_ref).collect()
        },
        knowledge: hist
            .iter()
            .flat_map(|h| h.2.knowledge.iter())
            .filter_map(|k| serde_json::to_value(k).ok())
            .collect(),
        features,
    })))
}

fn file_overview(
    c: &Connection,
    project: &str,
    file: (String, Option<String>, FileView),
    scope: &OverviewScope,
) -> Result<SymbolOverview> {
    let (repo, rsk, view) = file;
    let rows = match &rsk {
        None => Vec::new(),
        Some(rsk) => {
            let mut q = c.prepare(&format!(
                "SELECT {SYM_COLUMNS} FROM node n WHERE {INDEX_SYMBOL} AND n.rsk = ?1 AND n.file = ?2
                   AND json_extract(n.attrs, '$.symbol_kind') NOT IN ('ctor', 'property', 'field') ORDER BY n.line, n.id LIMIT ?3"
            ))?;
            let rows: Vec<super::common::SymRow> = q
                .query_map(params![rsk, view.path, FILE_CANDIDATES], sym_row)?
                .collect::<rusqlite::Result<_>>()?;
            rows
        }
    };
    let mut failed: Option<Impact> = None;
    let mut absent = false;
    struct Scored {
        impact: FileImpact,
        score: usize,
        method: bool,
        line: i64,
    }
    let mut scored: Vec<Scored> = Vec::new();
    for r in &rows {
        let name = qualified_of(&r.name, r.container.as_deref());
        let (status, impact) = impact_of(c, project, &name, scope)?;
        if status != Status::Ok {
            absent |= status == Status::Absent;
            failed.get_or_insert(impact);
            continue;
        }
        let score =
            impact.counts[0] + impact.flows.len() + impact.routes.len() + impact.cross_repo.len();
        scored.push(Scored {
            score,
            method: r.kind == "method",
            line: r.line.unwrap_or(0),
            impact: FileImpact {
                symbol: name,
                risk: impact.risk.unwrap_or(Risk::Low),
                counts: impact.counts,
                flows: impact.flows,
                routes: impact.routes,
                cross_repo: impact.cross_repo,
                epistemic: impact.epistemic,
                depth1: impact.depth1,
            },
        });
    }
    scored.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then(b.method.cmp(&a.method))
            .then(a.line.cmp(&b.line))
    });
    let impacts: Vec<FileImpact> = scored
        .into_iter()
        .take(FILE_IMPACT_LIMIT)
        .map(|s| s.impact)
        .collect();
    let impact = match (impacts.is_empty(), failed) {
        (true, Some(f)) if absent => f,
        (true, Some(mut f)) => {
            f.epistemic = Epistemic {
                bound: "lower",
                reasons: vec!["ambiguous: mọi symbol của file đều không phân giải duy nhất".into()],
            };
            f
        }
        _ => none_impact(Epistemic {
            bound: "lower",
            reasons: Vec::new(),
        }),
    };
    Ok(SymbolOverview {
        target: Target {
            kind: "file",
            name: None,
            at: None,
            reference: None,
            container: None,
            file: view.path.clone(),
            line: None,
            repo,
        },
        callers: Vec::new(),
        callees: Vec::new(),
        impact,
        impacts,
        changes: changes_of(Some(&view)),
        notes: view.notes.iter().map(note_ref).collect(),
        knowledge: view
            .knowledge
            .iter()
            .filter_map(|k| serde_json::to_value(k).ok())
            .collect(),
        features: view.features,
    })
}

/// The reply layout for paging: the fixed part, and the lists that share the byte cap in order.
pub fn overview_parts(v: &SymbolOverview) -> (Value, Vec<(String, Vec<Value>)>) {
    let to_vec = |v: Result<Value, serde_json::Error>| {
        v.ok()
            .and_then(|x| x.as_array().cloned())
            .unwrap_or_default()
    };
    let common = vec![
        (
            "changes".to_string(),
            to_vec(serde_json::to_value(&v.changes)),
        ),
        ("notes".to_string(), v.notes.clone()),
        ("knowledge".to_string(), v.knowledge.clone()),
        (
            "features".to_string(),
            to_vec(serde_json::to_value(&v.features)),
        ),
    ];
    if v.target.kind == "file" {
        let noted = v.impact.graph.is_some() || !v.impact.epistemic.reasons.is_empty();
        let mut base = json!({ "target": v.target });
        if v.impact.graph.is_some() {
            base["graph"] = json!("absent");
        }
        if noted {
            base["epistemic"] = json!(v.impact.epistemic);
        }
        let mut lists = vec![(
            "impacts".to_string(),
            to_vec(serde_json::to_value(&v.impacts)),
        )];
        lists.extend(common);
        return (base, lists);
    }
    let i = &v.impact;
    let mut base = json!({ "target": v.target });
    if let Some(r) = i.risk {
        base["risk"] = json!(r);
    }
    base["counts"] = json!(i.counts);
    if let Some(t) = i.depth1_total {
        base["depth1_total"] = json!(t);
    }
    base["epistemic"] = json!(i.epistemic);
    if i.graph.is_some() {
        base["graph"] = json!("absent");
    }
    let mut lists = vec![
        (
            "callers".to_string(),
            to_vec(serde_json::to_value(&v.callers)),
        ),
        (
            "callees".to_string(),
            to_vec(serde_json::to_value(&v.callees)),
        ),
        (
            "depth1".to_string(),
            to_vec(serde_json::to_value(&i.depth1)),
        ),
        ("flows".to_string(), to_vec(serde_json::to_value(&i.flows))),
        (
            "routes".to_string(),
            to_vec(serde_json::to_value(&i.routes)),
        ),
        (
            "cross_repo".to_string(),
            to_vec(serde_json::to_value(&i.cross_repo)),
        ),
    ];
    lists.extend(common);
    (base, lists)
}
