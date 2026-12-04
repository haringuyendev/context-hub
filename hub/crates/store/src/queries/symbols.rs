//! Symbol lookups by name: one symbol with its callers and callees, the blast radius by name, and the MediatR dispatch
//! edges that `calls` hides (src/queries/symbols.ts). Reads the index symbols (nodes that carry a signature) and the
//! `calls` edges between them; the graph-based answer is `graph_impact`.
use super::common::{
    at, code_scope, empty, empty_with_hint, qualified_of, sym_row, to_symbol, Answer, Empty,
    RepoState, Scope, Source, SourceKind, SymRow, SymbolInfo, INDEX_NODE, INDEX_SYMBOL,
    SYM_COLUMNS,
};
use super::memory::{notes_for_symbol, NoteView};
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// A symbol row with the repo_state it was read through.
#[derive(Debug, Clone)]
pub struct Item {
    pub row: SymRow,
    pub state: RepoState,
}

fn in_container(row: &SymRow, owner: &str) -> bool {
    let c = row.container.as_deref().unwrap_or("");
    c == owner || c.ends_with(&format!(".{owner}"))
}

fn items_of(scope: &Scope, rows: Vec<SymRow>) -> Vec<Item> {
    rows.into_iter()
        .map(|row| Item {
            state: scope.state(&row.rsk).clone(),
            row,
        })
        .collect()
}

fn query_syms(
    c: &Connection,
    where_sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<SymRow>> {
    let mut q = c.prepare(&format!(
        "SELECT {SYM_COLUMNS} FROM node n WHERE {INDEX_SYMBOL} AND {where_sql}"
    ))?;
    let rows = q.query_map(params, sym_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Symbols named like `Method`, `Class.Method` or `Outer.Inner.Method` (container suffix).
pub fn find_symbols(c: &Connection, scope: &Scope, name: &str) -> Result<Vec<Item>> {
    let mut parts: Vec<&str> = name.split('.').collect();
    let last = parts.pop().unwrap_or("");
    let owner = parts.join(".");
    let rows = query_syms(
        c,
        "n.rsk IN (SELECT value FROM json_each(?1)) AND n.name = ?2 ORDER BY n.rsk, n.id",
        params![scope.rsks, last],
    )?;
    let mut found: Vec<Item> = items_of(scope, rows)
        .into_iter()
        .filter(|i| owner.is_empty() || in_container(&i.row, &owner))
        .collect();
    found.sort_by(|a, b| {
        a.row
            .rsk
            .cmp(&b.row.rsk)
            .then_with(|| a.row.file.cmp(&b.row.file))
            .then_with(|| a.row.line.cmp(&b.row.line))
    });
    Ok(found)
}

/// True when the scope holds a symbol node of this name without a signature: an index built before `symbols` carried
/// signatures. Only asked when `find_symbols` found nothing, to tell that case from a name that does not exist.
pub fn unsigned_symbol_named(c: &Connection, scope: &Scope, name: &str) -> Result<bool> {
    let last = name.rsplit('.').next().unwrap_or(name);
    let mut q = c.prepare_cached(
        "SELECT 1 FROM node n WHERE n.kind = 'symbol' AND substr(n.key, 1, 10) <> 'discovery:'
           AND n.rsk IN (SELECT value FROM json_each(?1)) AND n.name = ?2
           AND json_extract(n.attrs, '$.signature') IS NULL LIMIT 1",
    )?;
    Ok(q.exists(params![scope.rsks, last])?)
}

const NO_SIGNATURES_HINT: &str = "Index của repo này chưa có chữ ký hàm (index cũ); chạy `ctxhub index run` trong repo để index lại.";

/// The empty answer for a name no symbol matched: an old index says how to fix itself, a missing name just says so.
fn missing_empty(c: &Connection, scope: &Scope, name: &str) -> Result<Empty> {
    Ok(if unsigned_symbol_named(c, scope, name)? {
        empty_with_hint("index_without_signatures", NO_SIGNATURES_HINT)
    } else {
        empty("symbol_not_found")
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Callers,
    Callees,
}

/// Symbols on the other end of `calls` edges of the symbol `sym_id`: `Callers` reads edges into it.
pub fn linked(c: &Connection, rsk: &str, sym_id: &str, dir: Dir) -> Result<Vec<SymRow>> {
    let (mine, other) = if dir == Dir::Callers {
        ("dst", "src")
    } else {
        ("src", "dst")
    };
    let mut q = c.prepare_cached(&format!(
        "SELECT {SYM_COLUMNS} FROM edge e JOIN node n ON n.id = e.{other}
         WHERE e.kind = 'calls' AND e.{mine} = (SELECT id FROM node WHERE rsk = ?1 AND kind = 'symbol' AND key = ?2)
           AND {INDEX_SYMBOL} AND n.rsk = ?1 ORDER BY n.file, n.line, n.id"
    ))?;
    let rows = q.query_map(params![rsk, sym_id], sym_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The symbol's feature: the indexed one, else the feature another node of the same file carries in that index.
pub fn feature_of(
    c: &Connection,
    _project_id: i64,
    _repo: &str,
    row: &SymRow,
) -> Result<Option<String>> {
    if row.feature.is_some() {
        return Ok(row.feature.clone());
    }
    let mut q = c.prepare_cached(
        "SELECT feature FROM node WHERE rsk = ?1 AND file = ?2 AND feature IS NOT NULL AND feature <> '' LIMIT 1",
    )?;
    Ok(q.query_row(params![row.rsk, row.file], |r| r.get(0))
        .optional()?)
}

fn sym_key(row: &SymRow) -> (String, String) {
    (row.rsk.clone(), row.sym_id.clone())
}

#[derive(Debug, Serialize)]
pub struct SymbolAnswer {
    pub symbol: SymbolInfo,
    pub callers: Vec<SymbolInfo>,
    pub callees: Vec<SymbolInfo>,
    /// Notes that reference the symbol, by its name or its qualified name.
    pub notes: Vec<NoteView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    pub source: Source,
}

#[derive(Debug, Serialize)]
pub struct Ambiguous {
    pub candidates: Vec<SymbolInfo>,
    pub reason: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum SymbolResult {
    One(Box<SymbolAnswer>),
    Ambiguous(Ambiguous),
    Empty(Empty),
}

/// One symbol with its callers and callees; several matches return candidates instead.
pub fn get_symbol(
    c: &Connection,
    project: &str,
    name: &str,
    branch: Option<&str>,
) -> Result<SymbolResult> {
    let scope = match code_scope(c, project, branch)? {
        Answer::Found(s) => s,
        Answer::Empty(e) => return Ok(SymbolResult::Empty(e)),
    };
    let found = find_symbols(c, &scope, name)?;
    if found.is_empty() {
        return Ok(SymbolResult::Empty(missing_empty(c, &scope, name)?));
    }
    if found.len() > 1 {
        return Ok(SymbolResult::Ambiguous(Ambiguous {
            candidates: found.iter().map(|i| to_symbol(&i.row, &i.state)).collect(),
            reason: "ambiguous",
        }));
    }
    let Item { row, state } = &found[0];
    let symbol = to_symbol(row, state);
    let infos = |dir| -> Result<Vec<SymbolInfo>> {
        Ok(linked(c, &state.rsk, &row.sym_id, dir)?
            .iter()
            .map(|r| to_symbol(r, state))
            .collect())
    };
    Ok(SymbolResult::One(Box::new(SymbolAnswer {
        callers: infos(Dir::Callers)?,
        callees: infos(Dir::Callees)?,
        notes: notes_for_symbol(
            c,
            &scope.project,
            &state.repo,
            &state.branch,
            &row.name,
            &qualified_of(&row.name, row.container.as_deref()),
        )?,
        feature: feature_of(c, scope.project.id, &state.repo, row)?,
        source: symbol.source.clone(),
        symbol,
    })))
}

fn last_part(s: &str) -> &str {
    s.rfind('.').map_or(s, |i| &s[i + 1..])
}

/// Reverse edges MediatR hides from `calls`, built once per call: a handler's `Handle` is "called" by its request (same
/// feature), and a request by every controller method whose endpoint sends it.
fn dispatch_callers(c: &Connection, scope: &Scope) -> Result<HashMap<(String, String), Vec<Item>>> {
    struct H {
        rsk: String,
        handler: String,
        request: String,
        feature: Option<String>,
    }
    struct E {
        rsk: String,
        controller: Option<String>,
        method: String,
        sends: String,
    }
    let mut handlers: Vec<H> = Vec::new();
    {
        let mut q = c.prepare(&format!("SELECT n.rsk, n.name, n.qualified, n.feature FROM node n WHERE n.kind = 'handler' AND n.rsk IN (SELECT value FROM json_each(?1)) AND {INDEX_NODE} AND n.qualified IS NOT NULL ORDER BY n.id"))?;
        let rows = q.query_map(params![scope.rsks], |r| {
            Ok(H {
                rsk: r.get(0)?,
                handler: r.get(1)?,
                request: r.get(2)?,
                feature: r.get(3)?,
            })
        })?;
        for h in rows {
            handlers.push(h?);
        }
    }
    let mut endpoints: Vec<E> = Vec::new();
    {
        let mut q = c.prepare(&format!(
            "SELECT n.rsk, json_extract(n.attrs, '$.controller'), json_extract(n.attrs, '$.method'), json_extract(n.attrs, '$.sends') FROM node n
             WHERE n.kind = 'endpoint' AND n.rsk IN (SELECT value FROM json_each(?1)) AND {INDEX_NODE} AND json_extract(n.attrs, '$.sends') IS NOT NULL
               AND json_extract(n.attrs, '$.method') IS NOT NULL ORDER BY n.id"
        ))?;
        let rows = q.query_map(params![scope.rsks], |r| {
            Ok(E {
                rsk: r.get(0)?,
                controller: r.get(1)?,
                method: r.get(2)?,
                sends: r.get(3)?,
            })
        })?;
        for e in rows {
            endpoints.push(e?);
        }
    }
    let mut names: Vec<String> = vec!["Handle".into()];
    for h in &handlers {
        names.push(h.request.clone());
    }
    for e in &endpoints {
        names.push(e.method.clone());
        names.push(last_part(&e.sends).to_string());
    }
    names.sort();
    names.dedup();
    let rows = query_syms(c, "n.rsk IN (SELECT value FROM json_each(?1)) AND n.name IN (SELECT value FROM json_each(?2)) ORDER BY n.rsk, n.id", params![scope.rsks, super::common::json_list(&names)])?;
    let mut by_name: HashMap<(String, String), Vec<Item>> = HashMap::new();
    for item in items_of(scope, rows) {
        by_name
            .entry((item.row.rsk.clone(), item.row.name.clone()))
            .or_default()
            .push(item);
    }
    let named = |rsk: &str, name: &str| {
        by_name
            .get(&(rsk.to_string(), name.to_string()))
            .cloned()
            .unwrap_or_default()
    };
    let is_type = |r: &SymRow| r.kind == "class" || r.kind == "interface";

    let mut callers: HashMap<(String, String), Vec<Item>> = HashMap::new();
    let mut link = |callees: Vec<Item>, from: &[Item]| {
        for callee in callees {
            callers
                .entry(sym_key(&callee.row))
                .or_default()
                .extend(from.iter().cloned());
        }
    };
    for h in &handlers {
        let handles: Vec<Item> = named(&h.rsk, "Handle")
            .into_iter()
            .filter(|i| i.row.kind == "method" && in_container(&i.row, &h.handler))
            .collect();
        let requests: Vec<Item> = named(&h.rsk, &h.request)
            .into_iter()
            .filter(|i| is_type(&i.row) && (h.feature.is_none() || i.row.feature == h.feature))
            .collect();
        link(handles, &requests);
    }
    for e in &endpoints {
        let owner = e.sends.rfind('.').map_or("", |d| &e.sends[..d]);
        let requests: Vec<Item> = named(&e.rsk, last_part(&e.sends))
            .into_iter()
            .filter(|i| is_type(&i.row) && (owner.is_empty() || in_container(&i.row, owner)))
            .collect();
        let methods: Vec<Item> = named(&e.rsk, &e.method)
            .into_iter()
            .filter(|i| {
                i.row.kind == "method" && i.row.container.as_deref() == e.controller.as_deref()
            })
            .collect();
        link(requests, &methods);
    }
    Ok(callers)
}

#[derive(Debug, Serialize)]
pub struct ImpactEndpoint {
    pub verb: String,
    pub route: String,
    pub controller: String,
    pub method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    pub repo: String,
    pub branch: String,
    pub source: Source,
}

#[derive(Debug, Serialize)]
pub struct ImpactLevel {
    pub depth: usize,
    pub symbols: Vec<SymbolInfo>,
    pub endpoints: Vec<ImpactEndpoint>,
    pub features: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ImpactAnswer {
    pub target: String,
    pub levels: Vec<ImpactLevel>,
    pub resolution: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum ImpactResult {
    Found(ImpactAnswer),
    Empty(Empty),
}

/// Who is affected if `target` changes: level 0 is every symbol matching it (a class matches its members), each next level
/// the not-yet-seen callers of the previous one, up to `depth`. Callers come from `calls` plus the MediatR dispatch edges.
pub fn impact(
    c: &Connection,
    project: &str,
    target: &str,
    branch: Option<&str>,
    depth: usize,
) -> Result<ImpactResult> {
    let scope = match code_scope(c, project, branch)? {
        Answer::Found(s) => s,
        Answer::Empty(e) => return Ok(ImpactResult::Empty(e)),
    };
    let mut start = find_symbols(c, &scope, target)?;
    if start.is_empty() {
        return Ok(ImpactResult::Empty(missing_empty(c, &scope, target)?));
    }
    for Item { row, state } in start.clone() {
        if row.kind != "class" && row.kind != "interface" {
            continue;
        }
        let full = qualified_of(&row.name, row.container.as_deref());
        let members = query_syms(
            c,
            "n.rsk = ?1 AND (json_extract(n.attrs, '$.container') = ?2 OR instr(json_extract(n.attrs, '$.container'), ?2 || '.') = 1) ORDER BY n.file, n.line, n.id",
            params![state.rsk, full],
        )?;
        start.extend(members.into_iter().map(|row| Item {
            row,
            state: state.clone(),
        }));
    }

    let dispatch = dispatch_callers(c, &scope)?;
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut fresh = |items: Vec<Item>| -> Vec<Item> {
        items
            .into_iter()
            .filter(|i| seen.insert(sym_key(&i.row)))
            .collect()
    };
    let mut frontier = fresh(start);
    let mut levels: Vec<ImpactLevel> = Vec::new();
    let mut d = 0;
    while d <= depth && !frontier.is_empty() {
        levels.push(level(c, scope.project.id, d, &frontier)?);
        let mut next: Vec<Item> = Vec::new();
        for Item { row, state } in &frontier {
            for r in linked(c, &state.rsk, &row.sym_id, Dir::Callers)? {
                next.push(Item {
                    row: r,
                    state: state.clone(),
                });
            }
            if let Some(extra) = dispatch.get(&sym_key(row)) {
                next.extend(extra.iter().cloned());
            }
        }
        frontier = fresh(next);
        d += 1;
    }
    Ok(ImpactResult::Found(ImpactAnswer {
        target: target.to_string(),
        levels,
        resolution: "by-name",
    }))
}

fn level(c: &Connection, project_id: i64, depth: usize, items: &[Item]) -> Result<ImpactLevel> {
    let mut q = c.prepare(&format!(
        "SELECT json_extract(n.attrs, '$.verb'), json_extract(n.attrs, '$.route'), json_extract(n.attrs, '$.controller'), json_extract(n.attrs, '$.method'),
                n.feature, n.file, n.line, n.end_line
         FROM node n WHERE n.kind = 'endpoint' AND n.rsk = ?1 AND {INDEX_NODE} AND json_extract(n.attrs, '$.controller') = ?2 AND json_extract(n.attrs, '$.method') = ?3 ORDER BY n.id"
    ))?;
    let mut endpoints: Vec<ImpactEndpoint> = Vec::new();
    for Item { row, state } in items {
        let found = q.query_map(
            params![
                state.rsk,
                row.container.clone().unwrap_or_default(),
                row.name
            ],
            |r| {
                let (file, line, end): (Option<String>, Option<i64>, Option<i64>) =
                    (r.get(5)?, r.get(6)?, r.get(7)?);
                let a = at(
                    state,
                    &file.unwrap_or_default(),
                    line,
                    end,
                    SourceKind::Code,
                );
                Ok(ImpactEndpoint {
                    verb: r.get(0)?,
                    route: r.get(1)?,
                    controller: r.get(2)?,
                    method: r.get(3)?,
                    feature: r.get(4)?,
                    repo: a.repo,
                    branch: a.branch,
                    source: a.source,
                })
            },
        )?;
        for e in found {
            endpoints.push(e?);
        }
    }
    let mut features: Vec<String> = Vec::new();
    let mut add = |f: Option<String>| {
        if let Some(f) = f {
            if !features.contains(&f) {
                features.push(f);
            }
        }
    };
    for Item { row, state } in items {
        add(feature_of(c, project_id, &state.repo, row)?);
    }
    for e in &endpoints {
        add(e.feature.clone());
    }
    Ok(ImpactLevel {
        depth,
        symbols: items.iter().map(|i| to_symbol(&i.row, &i.state)).collect(),
        endpoints,
        features,
    })
}

/// The callees of one already-chosen symbol (an ambiguous candidate picked by the caller), read in its own repo and branch.
pub fn callees_of(c: &Connection, project: &str, pick: &SymbolInfo) -> Result<Vec<SymbolInfo>> {
    let Answer::Found(scope) = code_scope(c, project, Some(&pick.branch))? else {
        return Ok(Vec::new());
    };
    let Some(state) = scope
        .states
        .iter()
        .find(|s| s.repo == pick.repo && s.branch == pick.branch)
    else {
        return Ok(Vec::new());
    };
    Ok(linked(c, &state.rsk, &pick.id, Dir::Callees)?
        .iter()
        .map(|r| to_symbol(r, state))
        .collect())
}

pub struct NamedTarget<'a> {
    pub name: &'a str,
    pub repo: &'a str,
    pub file: &'a str,
}

/// The callees of many named symbols in one scope, without notes, features or flows (the light path of `hub` mode feature).
/// A name that matches one symbol gives its callees; one that matches several is resolved by the target's repo, then its
/// file; when that still leaves none or several, the target counts in `skipped` (a name with no match counts in neither).
pub fn callees_of_named(
    c: &Connection,
    project: &str,
    targets: &[NamedTarget],
    branch: Option<&str>,
) -> Result<(Vec<SymbolInfo>, usize)> {
    let Answer::Found(scope) = code_scope(c, project, branch)? else {
        return Ok((Vec::new(), 0));
    };
    let mut callees = Vec::new();
    let mut skipped = 0;
    for t in targets {
        let mut pick = find_symbols(c, &scope, t.name)?;
        if pick.is_empty() {
            continue;
        }
        if pick.len() > 1 {
            pick.retain(|i| i.state.repo == t.repo);
            if pick.len() > 1 {
                pick.retain(|i| i.row.file == t.file);
            }
        }
        if pick.len() != 1 {
            skipped += 1;
            continue;
        }
        let Item { row, state } = &pick[0];
        for r in linked(c, &state.rsk, &row.sym_id, Dir::Callees)? {
            callees.push(to_symbol(&r, state));
        }
    }
    Ok((callees, skipped))
}
