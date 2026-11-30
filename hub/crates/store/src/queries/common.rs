//! Shared types and scope selection of the read queries (src/queries/common.ts).
use anyhow::Result;
use ctxhub_core::config::{Conventions, CtxhubConfig, HIS_SERVER_FEATURE_REGEX};
use ctxhub_core::text::fold_text;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Code,
    Doc,
    Note,
    Commit,
    Knowledge,
}

/// Where an answer came from; `source::get_source` turns it back into text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub submission_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<i64>,
    pub kind: SourceKind,
}

/// Commits of the current index that touched an item's files after it was written; unknown when the hub cannot tell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Stale {
    Commits { commits: i64, index_commit: String },
    Unknown { unknown: bool },
}

/// "The hub has no data for this", as opposed to an error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Empty {
    pub items: Vec<()>,
    pub reason: String,
    /// What to do about it, for the few reasons that have a fix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

pub fn empty(reason: &str) -> Empty {
    Empty {
        items: Vec::new(),
        reason: reason.to_string(),
        hint: None,
    }
}

pub fn empty_with_hint(reason: &str, hint: &str) -> Empty {
    Empty {
        hint: Some(hint.to_string()),
        ..empty(reason)
    }
}

/// `T | Empty` of the TS queries; serialises as the bare `T` or the bare `Empty`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Answer<T> {
    Found(T),
    Empty(Empty),
}

impl<T> Answer<T> {
    pub fn empty(reason: &str) -> Answer<T> {
        Answer::Empty(empty(reason))
    }
    pub fn found(self) -> Option<T> {
        match self {
            Answer::Found(t) => Some(t),
            Answer::Empty(_) => None,
        }
    }
    pub fn reason(&self) -> Option<&str> {
        match self {
            Answer::Empty(e) => Some(&e.reason),
            Answer::Found(_) => None,
        }
    }
}

/// The default config (no ctxhub.json): only its feature regex is needed server-side.
pub fn config() -> &'static CtxhubConfig {
    static CONFIG: OnceLock<CtxhubConfig> = OnceLock::new();
    CONFIG.get_or_init(|| CtxhubConfig {
        project: String::new(),
        repo: String::new(),
        conventions: Conventions::HisServer,
        default_branch: "main".into(),
        feature_regex: HIS_SERVER_FEATURE_REGEX.into(),
        exclude: Vec::new(),
        server_url: None,
    })
}

/// Lower-case, no Vietnamese diacritics: for plain substring filters outside FTS.
pub fn fold(s: &str) -> String {
    fold_text(s)
}

/// SQL condition (on a `node` row aliased `n`) that keeps the nodes of the code index: no community, no discovery node. A
/// discovery node takes any kind its payload names (file, symbol...), so every query that reads nodes by kind carries this.
pub const INDEX_NODE: &str = "n.kind <> 'community' AND substr(n.key, 1, 10) <> 'discovery:'";

/// SQL fragment matching a JSON array of strings bound as one parameter.
pub const IN_JSON: &str = "IN (SELECT value FROM json_each(?))";

#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub id: i64,
    pub slug: String,
    pub name: String,
    pub default_branch: String,
}

/// The repo-branch a query reads through; `rsk` is its `repo_state_key`.
#[derive(Debug, Clone, PartialEq)]
pub struct RepoState {
    pub repo: String,
    pub branch: String,
    pub submission_id: i64,
    pub commit: String,
    pub rsk: String,
}

/// What code queries read: the project and one repo_state per repo.
#[derive(Debug, Clone)]
pub struct Scope {
    pub project: Project,
    pub states: Vec<RepoState>,
    pub by_rsk: HashMap<String, usize>,
    /// JSON array of the rsks, for `IN_JSON`.
    pub rsks: String,
}

impl Scope {
    pub fn state(&self, rsk: &str) -> &RepoState {
        &self.states[self.by_rsk[rsk]]
    }
}

pub fn find_project(c: &Connection, slug: &str) -> Result<Option<Project>> {
    let mut q =
        c.prepare_cached("SELECT id, slug, name, default_branch FROM projects WHERE slug = ?1")?;
    let mut rows = q.query_map([slug], |r| {
        Ok(Project {
            id: r.get(0)?,
            slug: r.get(1)?,
            name: r.get(2)?,
            default_branch: r.get(3)?,
        })
    })?;
    Ok(rows.next().transpose()?)
}

pub fn all_projects(c: &Connection) -> Result<Vec<Project>> {
    let mut q =
        c.prepare_cached("SELECT id, slug, name, default_branch FROM projects ORDER BY id")?;
    let rows = q.query_map([], |r| {
        Ok(Project {
            id: r.get(0)?,
            slug: r.get(1)?,
            name: r.get(2)?,
            default_branch: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// One repo_state per repo: the requested branch (default: the project's default branch), else that repo's most recently
/// updated branch. Results carry the branch they were read from.
pub fn select_states(
    c: &Connection,
    project: &Project,
    branch: Option<&str>,
) -> Result<Vec<RepoState>> {
    let wanted = branch.unwrap_or(&project.default_branch);
    let mut q = c.prepare_cached(
        "SELECT repo, branch, submission_id, \"commit\" FROM repo_state WHERE project_id = ?1 ORDER BY repo, updated_at DESC, submission_id DESC",
    )?;
    let rows = q.query_map(params![project.id], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    let mut chosen: Vec<(String, String, i64, String)> = Vec::new();
    for row in rows {
        let row = row?;
        match chosen.iter_mut().find(|x| x.0 == row.0) {
            None => chosen.push(row),
            Some(cur) => {
                if row.1 == wanted && cur.1 != wanted {
                    *cur = row;
                }
            }
        }
    }
    Ok(chosen
        .into_iter()
        .map(|(repo, branch, submission_id, commit)| RepoState {
            rsk: format!("{}|{repo}|{branch}", project.id),
            repo,
            branch,
            submission_id,
            commit,
        })
        .collect())
}

/// The project a call is about: as named, else the one that holds `repo`, else the hub's only project; 422 missing_field:project when
/// that leaves none or several.
pub fn project_of(c: &Connection, project: Option<&str>, repo: Option<&str>) -> Result<String> {
    if let Some(p) = project.filter(|p| !p.is_empty()) {
        return Ok(p.to_string());
    }
    let slugs: Vec<String> = match repo.filter(|r| !r.is_empty()) {
        Some(r) => {
            let mut q = c.prepare("SELECT DISTINCT p.slug FROM projects p JOIN submissions s ON s.project_id = p.id WHERE s.repo = ?1 ORDER BY p.slug")?;
            let rows = q.query_map([r], |row| row.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        }
        None => {
            let mut q = c.prepare("SELECT slug FROM projects ORDER BY slug")?;
            let rows = q.query_map([], |row| row.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        }
    };
    match <[String; 1]>::try_from(slugs) {
        Ok([only]) => Ok(only),
        Err(_) => Err(crate::auth::HttpError::new(422, "missing_field:project").into()),
    }
}

/// Scope for code queries, or why there is none.
pub fn code_scope(c: &Connection, slug: &str, branch: Option<&str>) -> Result<Answer<Scope>> {
    let Some(project) = find_project(c, slug)? else {
        return Ok(Answer::empty("project_not_found"));
    };
    let states = select_states(c, &project, branch)?;
    if states.is_empty() {
        return Ok(Answer::empty("no_index"));
    }
    Ok(Answer::Found(scope_of(project, states)))
}

pub fn scope_of(project: Project, states: Vec<RepoState>) -> Scope {
    let rsks = serde_json::to_string(&states.iter().map(|s| s.rsk.as_str()).collect::<Vec<_>>())
        .unwrap_or_default();
    let by_rsk = states
        .iter()
        .enumerate()
        .map(|(i, s)| (s.rsk.clone(), i))
        .collect();
    Scope {
        project,
        states,
        by_rsk,
        rsks,
    }
}

pub fn json_list<T: Serialize>(xs: &[T]) -> String {
    serde_json::to_string(xs).unwrap_or_else(|_| "[]".into())
}

/// `repo`, `branch` and `source` of an index row read through `state`.
pub struct At {
    pub repo: String,
    pub branch: String,
    pub source: Source,
}

pub fn at(
    state: &RepoState,
    file: &str,
    line: Option<i64>,
    end_line: Option<i64>,
    kind: SourceKind,
) -> At {
    At {
        repo: state.repo.clone(),
        branch: state.branch.clone(),
        source: code_source(state, file, line, end_line, kind),
    }
}

/// Source of an index row read through `state`.
pub fn code_source(
    state: &RepoState,
    file: &str,
    line: Option<i64>,
    end_line: Option<i64>,
    kind: SourceKind,
) -> Source {
    Source {
        submission_id: state.submission_id,
        repo: Some(state.repo.clone()),
        branch: Some(state.branch.clone()),
        commit: Some(state.commit.clone()),
        file: file.to_string(),
        line,
        end_line,
        kind,
    }
}

/// A symbol node read through its columns and attrs: the shape of a row of the Bun `symbols` table.
#[derive(Debug, Clone)]
pub struct SymRow {
    pub id: i64,
    pub rsk: String,
    /// The symbol id ("path#Qualified"): node.key.
    pub sym_id: String,
    pub kind: String,
    pub name: String,
    pub qualified: Option<String>,
    pub container: Option<String>,
    pub signature: Option<String>,
    pub feature: Option<String>,
    pub module: Option<String>,
    pub file: String,
    pub line: Option<i64>,
    pub end_line: Option<i64>,
    pub body: Option<String>,
    pub has_signature: bool,
}

pub const SYM_COLUMNS: &str = "n.id, n.rsk, n.key, n.name, n.qualified, n.file, n.line, n.end_line, n.feature, n.module,
    json_extract(n.attrs, '$.symbol_kind'), json_extract(n.attrs, '$.container'), json_extract(n.attrs, '$.signature'), json_extract(n.attrs, '$.body')";

pub fn sym_row(r: &rusqlite::Row) -> rusqlite::Result<SymRow> {
    let signature: Option<String> = r.get(12)?;
    Ok(SymRow {
        id: r.get(0)?,
        rsk: r.get(1)?,
        sym_id: r.get(2)?,
        name: r.get(3)?,
        qualified: r.get(4)?,
        file: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
        line: r.get(6)?,
        end_line: r.get(7)?,
        feature: r.get(8)?,
        module: r.get(9)?,
        kind: r.get::<_, Option<String>>(10)?.unwrap_or_default(),
        container: r.get(11)?,
        has_signature: signature.is_some(),
        signature,
        body: r.get(13)?,
    })
}

/// The symbols of the Bun `symbols` table: nodes of kind symbol that the index (not only the graph) lists.
pub const INDEX_SYMBOL: &str = "n.kind = 'symbol' AND substr(n.key, 1, 10) <> 'discovery:' AND json_extract(n.attrs, '$.signature') IS NOT NULL";

#[derive(Debug, Clone, Serialize)]
pub struct SymbolInfo {
    pub id: String,
    pub kind: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    pub repo: String,
    pub branch: String,
    pub source: Source,
}

pub fn to_symbol(row: &SymRow, state: &RepoState) -> SymbolInfo {
    SymbolInfo {
        id: row.sym_id.clone(),
        kind: row.kind.clone(),
        name: row.name.clone(),
        container: row.container.clone(),
        signature: row.signature.clone(),
        feature: row.feature.clone(),
        module: row.module.clone(),
        repo: state.repo.clone(),
        branch: state.branch.clone(),
        source: code_source(state, &row.file, row.line, row.end_line, SourceKind::Code),
    }
}

/// `Class.Method` for a container, else the bare name.
pub fn qualified_of(name: &str, container: Option<&str>) -> String {
    match container {
        Some(c) if !c.is_empty() => format!("{c}.{name}"),
        _ => name.to_string(),
    }
}
