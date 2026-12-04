//! Features of a project: the list, one feature with everything linked to it, its summary and its sections
//! (src/queries/code.ts). A `query` ranks by the keyword search of the features (feature_search), then keeps the features whose
//! code or name contains it.
use super::common::{
    at, code_scope, code_source, fold, json_list, Answer, RepoState, Scope, Source, SourceKind,
    INDEX_NODE, IN_JSON,
};
use super::links::{doc_counts, docs_of, table_links};
use super::r#ref::{at_of, encode_ref};
use crate::feature_search::{capped_query, feature_names, search_feature_codes};
use crate::reply::cut_text;
use anyhow::Result;
use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Serialize)]
pub struct FeatureCounts {
    /// Code files in the feature (a feature is a cluster of files).
    pub files: i64,
    pub endpoints: i64,
    pub handlers: i64,
    pub entities: i64,
    pub docs: i64,
}

#[derive(Debug, Serialize)]
pub struct FeatureSummaryRow {
    pub code: String,
    /// The repos whose indexes have this feature: a folder name can be a feature of several repos.
    pub repos: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub counts: FeatureCounts,
    pub source: Source,
}

/// A node row with its attrs parsed.
pub(crate) struct NodeRow {
    pub rsk: String,
    pub key: String,
    pub name: String,
    pub qualified: Option<String>,
    pub file: Option<String>,
    pub line: Option<i64>,
    pub end_line: Option<i64>,
    pub feature: Option<String>,
    pub module: Option<String>,
    pub attrs: Value,
}

impl NodeRow {
    pub fn str_attr(&self, k: &str) -> Option<String> {
        self.attrs
            .get(k)
            .and_then(Value::as_str)
            .map(str::to_string)
    }
    pub fn list_attr(&self, k: &str) -> Vec<String> {
        self.attrs
            .get(k)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Nodes of `kind` in scope matching `where_sql` (which may use `?3..` for `extra`), in table order.
pub(crate) fn nodes_of(
    c: &Connection,
    scope: &Scope,
    kind: &str,
    where_sql: &str,
    extra: &[&dyn rusqlite::ToSql],
) -> Result<Vec<NodeRow>> {
    let mut q = c.prepare(&format!(
        "SELECT n.rsk, n.key, n.name, n.file, n.line, n.end_line, n.feature, n.module, n.attrs, n.qualified FROM node n
         WHERE n.kind = ?1 AND n.rsk IN (SELECT value FROM json_each(?2)) AND {INDEX_NODE} AND ({where_sql}) ORDER BY n.rsk, n.id"
    ))?;
    let kind_s = kind.to_string();
    let mut all: Vec<&dyn rusqlite::ToSql> = vec![&kind_s, &scope.rsks];
    all.extend_from_slice(extra);
    let rows = q.query_map(all.as_slice(), |r| {
        let attrs: Option<String> = r.get(8)?;
        Ok(NodeRow {
            rsk: r.get(0)?,
            key: r.get(1)?,
            name: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            file: r.get(3)?,
            line: r.get(4)?,
            end_line: r.get(5)?,
            feature: r.get(6)?,
            module: r.get(7)?,
            attrs: attrs
                .and_then(|a| serde_json::from_str(&a).ok())
                .unwrap_or(Value::Null),
            qualified: r.get(9)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn count_by_feature(c: &Connection, scope: &Scope, kind: &str) -> Result<HashMap<String, i64>> {
    let mut q = c.prepare(&format!(
        "SELECT n.feature, COUNT(*) FROM node n WHERE n.kind = ?1 AND n.rsk {IN_JSON} AND {INDEX_NODE} AND n.feature IS NOT NULL GROUP BY n.feature"
    ))?;
    let rows = q.query_map(params![kind, scope.rsks], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn name_of(n: &NodeRow) -> Option<String> {
    // A feature without a name is stored under its code.
    (n.name != n.key).then(|| n.name.clone())
}

/// For each feature of the project, how many of its files have `word` as a word of their name (`sandbox` in
/// `sandbox_policy.rs`): where a word leads when no code or name is the word.
pub fn features_by_file_word(
    c: &Connection,
    project: &str,
    word: &str,
    branch: Option<&str>,
) -> Result<HashMap<String, usize>> {
    let scope = match code_scope(c, project, branch)? {
        Answer::Found(s) => s,
        Answer::Empty(_) => return Ok(HashMap::new()),
    };
    let word = ctxhub_core::features::slug(word);
    let mut out: HashMap<String, usize> = HashMap::new();
    if word.is_empty() || word.contains('-') {
        return Ok(out);
    }
    for n in nodes_of(c, &scope, "feature", "1", &[])? {
        let hits = n
            .list_attr("files")
            .iter()
            .filter(|f| ctxhub_core::features::name_words(f).contains(&word))
            .count();
        if hits > 0 {
            *out.entry(n.key).or_default() += hits;
        }
    }
    Ok(out)
}

/// Features of the project, merged across repos, optionally filtered by module and a query. A query keeps every feature whose
/// code or name contains it and adds those the keyword search finds (best score first, ahead of the rest).
pub fn list_features(
    c: &Connection,
    project: &str,
    module: Option<&str>,
    query: Option<&str>,
    branch: Option<&str>,
) -> Result<Answer<Vec<FeatureSummaryRow>>> {
    let scope = match code_scope(c, project, branch)? {
        Answer::Found(s) => s,
        Answer::Empty(e) => return Ok(Answer::Empty(e)),
    };
    let mut order: Vec<String> = Vec::new();
    let mut defs: HashMap<String, (NodeRow, Vec<RepoState>)> = HashMap::new();
    // files of a code over every repo that has it (a folder name can be a feature of several repos)
    let mut file_count: HashMap<String, i64> = HashMap::new();
    for n in nodes_of(c, &scope, "feature", "1", &[])? {
        let state = scope.state(&n.rsk).clone();
        *file_count.entry(n.key.clone()).or_default() += n.list_attr("files").len() as i64;
        match defs.get_mut(&n.key) {
            Some(d) => d.1.push(state),
            None => {
                order.push(n.key.clone());
                defs.insert(n.key.clone(), (n, vec![state]));
            }
        }
    }
    // no index in scope has a feature yet: say so, not that a search found nothing
    if order.is_empty() {
        return Ok(Answer::empty("no_features"));
    }
    let q = query.filter(|q| !q.is_empty()).map(fold);
    order.sort();
    let mut picked: Vec<&String> = order
        .iter()
        .filter(|code| {
            module.is_none_or(|m| {
                defs[*code]
                    .0
                    .module
                    .as_deref()
                    .is_some_and(|x| x.eq_ignore_ascii_case(m))
            })
        })
        .collect();
    if let (Some(q), Some(raw)) = (&q, query.filter(|q| !q.is_empty())) {
        // Stale search rows can outlive their feature (a deleted code index), so only codes still in `defs` count.
        let upper: HashMap<String, &String> = defs.keys().map(|c| (c.to_uppercase(), c)).collect();
        let mut ranked: HashMap<&String, usize> = HashMap::new();
        for hit in search_feature_codes(c, scope.project.id, &capped_query(raw))? {
            if let Some(code) = upper.get(&hit.code.to_uppercase()) {
                let next = ranked.len();
                ranked.entry(code).or_insert(next);
            }
        }
        let textual = |code: &String| {
            fold(code).contains(q.as_str())
                || fold(&name_of(&defs[code].0).unwrap_or_default()).contains(q.as_str())
        };
        // The keyword hits come first, best score first; then the codes and names that merely contain the query.
        let mut by_score: Vec<&String> = picked
            .iter()
            .copied()
            .filter(|code| ranked.contains_key(code))
            .collect();
        by_score.sort_by_key(|code| ranked[code]);
        let rest: Vec<&String> = picked
            .iter()
            .copied()
            .filter(|code| !ranked.contains_key(code) && textual(code))
            .collect();
        picked = by_score;
        picked.extend(rest);
    }
    if picked.is_empty() {
        return Ok(Answer::empty("no_match"));
    }
    let mut endpoints = count_by_feature(c, &scope, "endpoint")?;
    // routes of the code graph count for a feature with no his-server endpoint
    for (code, n) in count_by_feature(c, &scope, "route")? {
        endpoints.entry(code).or_insert(n);
    }
    let handlers = count_by_feature(c, &scope, "handler")?;
    let docs = doc_counts(c, &scope)?;
    let links = table_links(c, &scope, None)?;
    let rows = picked
        .into_iter()
        .map(|code| {
            let (row, states) = &defs[code];
            let entities: i64 = states
                .iter()
                .map(|s| {
                    links
                        .tables(s, code)
                        .iter()
                        .map(|t| links.entity_count(s, t))
                        .sum::<i64>()
                })
                .sum();
            FeatureSummaryRow {
                repos: {
                    let mut r: Vec<String> = states.iter().map(|s| s.repo.clone()).collect();
                    r.sort();
                    r.dedup();
                    r
                },
                code: code.clone(),
                module: row.module.clone(),
                name: name_of(row),
                counts: FeatureCounts {
                    files: file_count.get(code).copied().unwrap_or(0),
                    endpoints: endpoints.get(code).copied().unwrap_or(0),
                    handlers: handlers.get(code).copied().unwrap_or(0),
                    entities,
                    docs: docs.get(code).copied().unwrap_or(0),
                },
                source: code_source(
                    &states[0],
                    row.list_attr("files").first().map_or("", String::as_str),
                    None,
                    None,
                    SourceKind::Code,
                ),
            }
        })
        .collect();
    Ok(Answer::Found(rows))
}

#[derive(Debug, Serialize)]
pub struct RepoRef {
    pub repo: String,
    pub branch: String,
}

#[derive(Debug, Serialize)]
pub struct FeatureHead {
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub files: Vec<String>,
    pub repos: Vec<RepoRef>,
}

macro_rules! located {
    ($name:ident { $($(#[$m:meta])* $f:ident : $t:ty),* $(,)? }) => {
        #[derive(Debug, Serialize)]
        pub struct $name {
            $($(#[$m])* pub $f: $t,)*
            pub repo: String,
            pub branch: String,
            pub source: Source,
        }
    };
}
located!(EndpointRow { verb: String, route: String, controller: String, method: String, #[serde(skip_serializing_if = "Option::is_none")] sends: Option<String> });
located!(HandlerRow {
    request: String,
    handler: String,
    kind: String
});
located!(ServiceRow { #[serde(skip_serializing_if = "Option::is_none")] interface: Option<String>, class: String, deps: Vec<String>, methods: Vec<String> });
located!(EntityRow { table: String, module: Option<String>, props: Vec<Value> });
located!(MigrationRow { date: String, name: String, statements: Vec<String> });
located!(TestRow { file: String });
located!(ReportRow {
    code: String,
    file: String
});
located!(CommitRow { hash: String, date: String, author: String, message: String, features: Vec<String> });

#[derive(Debug, Serialize)]
pub struct DocOut {
    pub file: String,
    pub heading: String,
    pub text: String,
    pub source: Source,
}

#[derive(Debug, Serialize)]
pub struct FeatureFull {
    pub feature: FeatureHead,
    pub endpoints: Vec<EndpointRow>,
    pub handlers: Vec<HandlerRow>,
    pub services: Vec<ServiceRow>,
    pub entities: Vec<EntityRow>,
    pub migrations: Vec<MigrationRow>,
    pub tests: Vec<TestRow>,
    pub reports: Vec<ReportRow>,
    pub docs: Vec<DocOut>,
    pub commits: Vec<CommitRow>,
    pub sources: Vec<Source>,
}

/// Everything the hub knows about one feature code on the chosen branch.
pub fn get_feature(
    c: &Connection,
    project: &str,
    raw_code: &str,
    branch: Option<&str>,
) -> Result<Answer<FeatureFull>> {
    let scope = match code_scope(c, project, branch)? {
        Answer::Found(s) => s,
        Answer::Empty(e) => return Ok(Answer::Empty(e)),
    };
    feature_in(c, &scope, raw_code)
}

fn located<T>(scope: &Scope, n: &NodeRow, f: impl FnOnce(String, String, Source) -> T) -> T {
    let state = scope.state(&n.rsk);
    let a = at(
        state,
        n.file.as_deref().unwrap_or(""),
        n.line,
        n.end_line,
        SourceKind::Code,
    );
    f(a.repo, a.branch, a.source)
}

fn feature_in(c: &Connection, scope: &Scope, raw_code: &str) -> Result<Answer<FeatureFull>> {
    // codes are matched without case (`orders`, `M02F00720`); the rest of the lookup uses the code as stored
    let typed = raw_code.trim().to_string();
    let defs = nodes_of(c, scope, "feature", "n.key = ?3 COLLATE NOCASE", &[&typed])?;
    if defs.is_empty() {
        return Ok(Answer::empty("feature_not_found"));
    }
    let code = defs[0].key.clone();
    let mut files: Vec<String> = Vec::new();
    for d in &defs {
        for f in d.list_attr("files") {
            if !files.contains(&f) {
                files.push(f);
            }
        }
    }
    let feature = FeatureHead {
        code: code.clone(),
        module: defs[0].module.clone(),
        name: defs.iter().find_map(name_of),
        files: files.clone(),
        repos: defs
            .iter()
            .map(|d| {
                let s = scope.state(&d.rsk);
                RepoRef {
                    repo: s.repo.clone(),
                    branch: s.branch.clone(),
                }
            })
            .collect(),
    };
    let mut endpoints: Vec<EndpointRow> =
        nodes_of(c, scope, "endpoint", "n.feature = ?3", &[&code])?
            .iter()
            .map(|n| {
                located(scope, n, |repo, branch, source| EndpointRow {
                    verb: n.str_attr("verb").unwrap_or_default(),
                    route: n.str_attr("route").unwrap_or_default(),
                    controller: n.str_attr("controller").unwrap_or_default(),
                    method: n.str_attr("method").unwrap_or_default(),
                    sends: n.str_attr("sends"),
                    repo,
                    branch,
                    source,
                })
            })
            .collect();
    if endpoints.is_empty() {
        // a repo without the his-server endpoint list: the routes of the code graph whose handler is in the feature
        endpoints = nodes_of(c, scope, "route", "n.feature = ?3", &[&code])?
            .iter()
            .map(|n| {
                let handler = n.str_attr("handler").unwrap_or_default();
                let local = handler.split_once('#').map_or(handler.as_str(), |(_, l)| l);
                let (controller, method) = local.rsplit_once('.').unwrap_or(("", local));
                let (controller, method) = (controller.to_string(), method.to_string());
                located(scope, n, |repo, branch, source| EndpointRow {
                    verb: n.str_attr("verb").unwrap_or_default(),
                    route: n.str_attr("path").unwrap_or_default(),
                    controller,
                    method,
                    sends: None,
                    repo,
                    branch,
                    source,
                })
            })
            .collect();
    }
    let handlers: Vec<HandlerRow> = nodes_of(c, scope, "handler", "n.feature = ?3", &[&code])?
        .iter()
        .map(|n| {
            located(scope, n, |repo, branch, source| HandlerRow {
                request: n.qualified.clone().unwrap_or_default(),
                handler: n.name.clone(),
                kind: n.str_attr("kind").unwrap_or_default(),
                repo,
                branch,
                source,
            })
        })
        .collect();
    let services: Vec<ServiceRow> = nodes_of(c, scope, "service", "n.feature = ?3", &[&code])?
        .iter()
        .map(|n| {
            located(scope, n, |repo, branch, source| ServiceRow {
                interface: n.str_attr("interface"),
                class: n.name.clone(),
                deps: n.list_attr("deps"),
                methods: n.list_attr("methods"),
                repo,
                branch,
                source,
            })
        })
        .collect();
    let links = table_links(c, scope, Some(&code))?;
    let entities: Vec<EntityRow> =
        nodes_of(c, scope, "entity", "substr(n.key, 1, 6) = 'table:'", &[])?
            .iter()
            .filter(|n| links.tables(scope.state(&n.rsk), &code).contains(&n.name))
            .map(|n| {
                located(scope, n, |repo, branch, source| EntityRow {
                    table: n.name.clone(),
                    module: n.module.clone(),
                    props: n
                        .attrs
                        .get("props")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default(),
                    repo,
                    branch,
                    source,
                })
            })
            .collect();
    let migrations: Vec<MigrationRow> = nodes_of(c, scope, "migration", "1", &[])?
        .iter()
        .filter(|n| {
            let state = scope.state(&n.rsk);
            n.feature.as_deref() == Some(code.as_str())
                || links
                    .mentioned(
                        &serde_json::to_string(n.attrs.get("statements").unwrap_or(&Value::Null))
                            .unwrap_or_default(),
                    )
                    .iter()
                    .any(|t| links.tables(state, &code).contains(t))
        })
        .map(|n| {
            located(scope, n, |repo, branch, source| MigrationRow {
                date: n.str_attr("date").unwrap_or_default(),
                name: n.name.clone(),
                statements: n.list_attr("statements"),
                repo,
                branch,
                source,
            })
        })
        .collect();
    let tests: Vec<TestRow> = nodes_of(c, scope, "test", "n.feature = ?3", &[&code])?
        .iter()
        .map(|n| {
            located(scope, n, |repo, branch, source| TestRow {
                file: n.file.clone().unwrap_or_default(),
                repo,
                branch,
                source,
            })
        })
        .collect();
    let files_json = json_list(&files);
    let reports: Vec<ReportRow> = nodes_of(
        c,
        scope,
        "report",
        "n.name = ?3 OR n.file IN (SELECT value FROM json_each(?4))",
        &[&code, &files_json],
    )?
    .iter()
    .map(|n| {
        located(scope, n, |repo, branch, source| ReportRow {
            code: n.name.clone(),
            file: n.file.clone().unwrap_or_default(),
            repo,
            branch,
            source,
        })
    })
    .collect();
    let docs: Vec<DocOut> = docs_of(c, scope, &code)?
        .into_iter()
        .map(|d| DocOut {
            file: d.file,
            heading: d.heading,
            text: d.text,
            source: d.source,
        })
        .collect();
    let commits = commits_of(c, scope, &code)?;

    let mut sources: Vec<Source> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut add = |s: &Source| {
        if seen.insert(serde_json::to_string(s).unwrap_or_default()) {
            sources.push(s.clone());
        }
    };
    endpoints.iter().for_each(|x| add(&x.source));
    handlers.iter().for_each(|x| add(&x.source));
    services.iter().for_each(|x| add(&x.source));
    entities.iter().for_each(|x| add(&x.source));
    migrations.iter().for_each(|x| add(&x.source));
    tests.iter().for_each(|x| add(&x.source));
    reports.iter().for_each(|x| add(&x.source));
    docs.iter().for_each(|x| add(&x.source));
    commits.iter().for_each(|x| add(&x.source));
    Ok(Answer::Found(FeatureFull {
        feature,
        endpoints,
        handlers,
        services,
        entities,
        migrations,
        tests,
        reports,
        docs,
        commits,
        sources,
    }))
}

/// The 20 newest commits whose features include `code`.
fn commits_of(c: &Connection, scope: &Scope, code: &str) -> Result<Vec<CommitRow>> {
    let mut rows = nodes_of(
        c,
        scope,
        "commit",
        "EXISTS (SELECT 1 FROM json_each(json_extract(n.attrs, '$.features')) WHERE value = ?3)",
        &[&code],
    )?;
    rows.sort_by_key(|n| std::cmp::Reverse(n.str_attr("date").unwrap_or_default()));
    rows.truncate(20);
    Ok(rows
        .iter()
        .map(|n| {
            let state = scope.state(&n.rsk);
            let a = at(state, &n.key, None, None, SourceKind::Commit);
            CommitRow {
                hash: n.key.clone(),
                date: n.str_attr("date").unwrap_or_default(),
                author: n.str_attr("author").unwrap_or_default(),
                message: n.str_attr("message").unwrap_or_default(),
                features: n.list_attr("features"),
                repo: a.repo,
                branch: a.branch,
                source: a.source,
            }
        })
        .collect())
}

pub const FEATURE_SECTIONS: [&str; 9] = [
    "endpoints",
    "handlers",
    "services",
    "entities",
    "migrations",
    "tests",
    "reports",
    "docs",
    "commits",
];
pub fn is_feature_section(s: &str) -> bool {
    FEATURE_SECTIONS.contains(&s)
}

/// The summary lists names and other branches without limit in the data; the reply keeps this many.
const SUMMARY_LIST_MAX: usize = 5;

#[derive(Debug, Serialize)]
pub struct SummaryFeature {
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The titles knowledge items give the feature: the newest five.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub names_total: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct SummaryRepo {
    pub repo: String,
    pub branch: String,
    pub other_branches: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other_branches_total: Option<usize>,
}

#[derive(Debug, Serialize)]
pub struct VerbRoute {
    pub verb: String,
    pub route: String,
}

#[derive(Debug, Serialize)]
pub struct SummaryCounts {
    /// Code files in the feature, over every repo that has it.
    pub files: usize,
    pub handlers: usize,
    pub services: usize,
    pub entities: usize,
    pub migrations: usize,
    pub tests: usize,
    pub reports: usize,
    pub docs: usize,
    pub commits: usize,
}

#[derive(Debug, Serialize)]
pub struct FeatureSummary {
    pub feature: SummaryFeature,
    pub repos: Vec<SummaryRepo>,
    pub endpoints: Vec<VerbRoute>,
    pub counts: SummaryCounts,
    pub sections: Vec<&'static str>,
    /// The files of the feature, source files first (the tool pages them): paths, or `{repo, path}` when the files
    /// come from several repos, as feature mode gives them.
    pub files: Vec<Value>,
}

/// Branches of `repo` other than `branch` that also hold feature `code`.
fn other_branches(
    c: &Connection,
    scope: &Scope,
    code: &str,
    repo: &str,
    branch: &str,
) -> Result<Vec<String>> {
    let mut q = c.prepare(&format!("SELECT DISTINCT n.rsk FROM node n WHERE n.kind = 'feature' AND n.key = ?1 AND {INDEX_NODE}"))?;
    let keys: HashSet<String> = q
        .query_map([code], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut q = c.prepare("SELECT branch FROM repo_state WHERE project_id = ?1 AND repo = ?2 AND branch <> ?3 ORDER BY branch")?;
    let branches: Vec<String> = q
        .query_map(params![scope.project.id, repo, branch], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(branches
        .into_iter()
        .filter(|b| keys.contains(&format!("{}|{repo}|{b}", scope.project.id)))
        .collect())
}

/// What a reader needs first about a feature: its names, the branch each repo was read from, every endpoint as verb and
/// route, and how many rows each other section holds. The rows come from `feature_section`.
pub fn feature_summary(
    c: &Connection,
    project: &str,
    raw_code: &str,
    branch: Option<&str>,
) -> Result<Answer<FeatureSummary>> {
    let scope = match code_scope(c, project, branch)? {
        Answer::Found(s) => s,
        Answer::Empty(e) => return Ok(Answer::Empty(e)),
    };
    let full = match feature_in(c, &scope, raw_code)? {
        Answer::Found(f) => f,
        Answer::Empty(e) => return Ok(Answer::Empty(e)),
    };
    let f = &full.feature;
    let (_, files) = super::feature_overview::feature_files(c, project, f, None)?;
    let mut repos = Vec::new();
    for r in &f.repos {
        let other = other_branches(c, &scope, &f.code, &r.repo, &r.branch)?;
        repos.push(SummaryRepo {
            repo: r.repo.clone(),
            branch: r.branch.clone(),
            other_branches: other.iter().take(SUMMARY_LIST_MAX).cloned().collect(),
            other_branches_total: (other.len() > SUMMARY_LIST_MAX).then_some(other.len()),
        });
    }
    let mut names: Vec<String> = Vec::new();
    for n in feature_names(c, scope.project.id, &f.code)? {
        if !names.contains(&n.title) {
            names.push(n.title);
        }
    }
    let names_total = (names.len() > SUMMARY_LIST_MAX).then_some(names.len());
    let names: Vec<String> = names.split_off(names.len().saturating_sub(SUMMARY_LIST_MAX));
    let sections = FEATURE_SECTIONS
        .iter()
        .copied()
        .filter(|s| match *s {
            "endpoints" => !full.endpoints.is_empty(),
            "handlers" => !full.handlers.is_empty(),
            "services" => !full.services.is_empty(),
            "entities" => !full.entities.is_empty(),
            "migrations" => !full.migrations.is_empty(),
            "tests" => !full.tests.is_empty(),
            "reports" => !full.reports.is_empty(),
            "docs" => !full.docs.is_empty(),
            _ => !full.commits.is_empty(),
        })
        .collect();
    Ok(Answer::Found(FeatureSummary {
        feature: SummaryFeature {
            code: f.code.clone(),
            module: f.module.clone(),
            name: f.name.clone(),
            names,
            names_total,
        },
        repos,
        endpoints: full
            .endpoints
            .iter()
            .map(|e| VerbRoute {
                verb: e.verb.clone(),
                route: e.route.clone(),
            })
            .collect(),
        counts: SummaryCounts {
            files: files.len(),
            handlers: full.handlers.len(),
            services: full.services.len(),
            entities: full.entities.len(),
            migrations: full.migrations.len(),
            tests: full.tests.len(),
            reports: full.reports.len(),
            docs: full.docs.len(),
            commits: full.commits.len(),
        },
        sections,
        files,
    }))
}

/// Longest preview of a row's body; the full text is behind its ref.
const PREVIEW_BYTES: usize = 300;

#[derive(Debug, Serialize)]
pub struct SectionRow {
    #[serde(rename = "ref")]
    pub reference: String,
    pub at: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

fn row(source: &Source, title: String, text: Option<String>) -> SectionRow {
    SectionRow {
        reference: encode_ref(source),
        at: at_of(source),
        title,
        text: text
            .filter(|t| !t.is_empty())
            .map(|t| cut_text(&t, PREVIEW_BYTES)),
    }
}

/// The rows of one section of a feature, each with a ref to read it and an `at` to cite it.
pub fn feature_section(
    c: &Connection,
    project: &str,
    raw_code: &str,
    section: &str,
    branch: Option<&str>,
) -> Result<Answer<Vec<SectionRow>>> {
    let full = match get_feature(c, project, raw_code, branch)? {
        Answer::Found(f) => f,
        Answer::Empty(e) => return Ok(Answer::Empty(e)),
    };
    let rows: Vec<SectionRow> = match section {
        "endpoints" => full
            .endpoints
            .iter()
            .map(|e| {
                row(
                    &e.source,
                    format!("{} {}", e.verb, e.route),
                    Some(format!(
                        "{}.{}{}",
                        e.controller,
                        e.method,
                        e.sends
                            .as_ref()
                            .map_or(String::new(), |s| format!(" sends {s}"))
                    )),
                )
            })
            .collect(),
        "handlers" => full
            .handlers
            .iter()
            .map(|h| {
                row(
                    &h.source,
                    format!("{} -> {}", h.request, h.handler),
                    Some(h.kind.clone()),
                )
            })
            .collect(),
        "services" => full
            .services
            .iter()
            .map(|v| {
                row(
                    &v.source,
                    v.interface
                        .as_ref()
                        .map_or(v.class.clone(), |i| format!("{} : {i}", v.class)),
                    Some(v.methods.join(", ")),
                )
            })
            .collect(),
        "entities" => full
            .entities
            .iter()
            .map(|e| {
                let props = e
                    .props
                    .iter()
                    .map(|p| {
                        format!(
                            "{}: {}",
                            p["name"].as_str().unwrap_or(""),
                            p["type"].as_str().unwrap_or("")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                row(&e.source, e.table.clone(), Some(props))
            })
            .collect(),
        "migrations" => full
            .migrations
            .iter()
            .map(|m| {
                row(
                    &m.source,
                    format!("{} {}", m.date, m.name),
                    Some(m.statements.join("; ")),
                )
            })
            .collect(),
        "tests" => full
            .tests
            .iter()
            .map(|t| row(&t.source, t.file.clone(), None))
            .collect(),
        "reports" => full
            .reports
            .iter()
            .map(|r| row(&r.source, r.file.clone(), Some(r.code.clone())))
            .collect(),
        "docs" => full
            .docs
            .iter()
            .map(|d| {
                row(
                    &d.source,
                    if d.heading.is_empty() {
                        d.file.clone()
                    } else {
                        format!("{} - {}", d.file, d.heading)
                    },
                    Some(d.text.clone()),
                )
            })
            .collect(),
        _ => full
            .commits
            .iter()
            .map(|c| {
                row(
                    &c.source,
                    format!(
                        "{} {}",
                        c.hash.chars().take(7).collect::<String>(),
                        c.message
                    ),
                    Some(format!("{}, {}", c.author, c.date)),
                )
            })
            .collect(),
    };
    Ok(Answer::Found(rows))
}
