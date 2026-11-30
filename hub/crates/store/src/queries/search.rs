//! Full-text search over docs, notes, knowledge items, features, symbols and commits (src/queries/search.ts), on the kind-scoped FTS tables (symbol_fts, feature_fts, commit_fts, chunk_fts, path_trigram: one corpus per category, as in the
//! Bun hub). Ranking: `-bm25` (+10 for a feature code of the query), then the number of incoming edges of the node as a
//! tie-breaker only (a more central node never outranks a better text match).
use super::common::{
    all_projects, code_source, find_project, json_list, select_states, Answer, Project,
    RepoState, Source, SourceKind, INDEX_NODE, INDEX_SYMBOL,
};
use anyhow::Result;
use crate::feature_scope::{as_strs, feature_patterns};
use ctxhub_core::features::codes_in;
use ctxhub_core::text::fold_text;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchKind {
    Doc,
    Feature,
    Symbol,
    Commit,
    Note,
    File,
    Knowledge,
}

/// `status` is set on knowledge hits only: a superseded or retired item is found too, and says so.
#[derive(Debug, Clone, Serialize)]
pub struct SearchHit {
    pub kind: SearchKind,
    pub title: String,
    pub snippet: String,
    pub score: f64,
    pub source: Source,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct SearchOptions<'a> {
    pub project: Option<&'a str>,
    pub kinds: Vec<SearchKind>,
    pub limit: Option<usize>,
    pub branch: Option<&'a str>,
}

const ALL_KINDS: [SearchKind; 7] = [
    SearchKind::Doc,
    SearchKind::Feature,
    SearchKind::Symbol,
    SearchKind::Commit,
    SearchKind::Note,
    SearchKind::File,
    SearchKind::Knowledge,
];
/// Bonus for a hit whose feature codes include one named in the query.
const CODE_BOOST: f64 = 10.0;

/// Most hits one search returns, and the default. Twenty hits are about 9 KB of JSON; an agent that asked for a hundred got
/// about 45 KB per call and spent its turn reading them. A caller narrows with `kinds`, `project` or better words.
pub const SEARCH_MAX: usize = 20;
pub fn search_limit(asked: Option<usize>) -> usize {
    asked.unwrap_or(SEARCH_MAX).min(SEARCH_MAX)
}

struct Hit {
    key: String,
    hit: SearchHit,
    features: Vec<String>,
    /// Incoming edges of the node behind the hit (0 for chunks and commits): breaks ties between equal scores.
    central: i64,
}

struct Query {
    /// For chunk_fts, which holds the text as written.
    raw: String,
    /// For the node tables, which hold folded text.
    folded: String,
    codes: Vec<String>,
    /// Folded terms of 3+ characters, for the trigram table.
    trigram: Option<String>,
}

/// FTS5 trigram matches only terms of at least this many characters.
const TRIGRAM_MIN: usize = 3;

fn quote(t: &str) -> String {
    format!("\"{}\"", t.replace('"', "\"\""))
}

/// `patterns`: the feature regexes of the projects searched.
fn fts_query(query: &str, patterns: &[String]) -> Query {
    let codes = codes_in(&query.to_uppercase(), &as_strs(patterns));
    let tokens: Vec<&str> = query
        .split_whitespace()
        .filter(|t| t.chars().any(char::is_alphanumeric))
        .collect();
    let tokens: Vec<String> = tokens
        .iter()
        .map(|t| {
            if codes.contains(&t.to_uppercase()) {
                t.to_uppercase()
            } else {
                t.to_string()
            }
        })
        .collect();
    let raw: Vec<String> = tokens.iter().map(|t| quote(t)).collect();
    let folded: Vec<String> = tokens.iter().map(|t| quote(&fold_text(t))).collect();
    let long: Vec<String> = tokens
        .iter()
        .filter(|t| t.chars().count() >= TRIGRAM_MIN)
        .map(|t| quote(&fold_text(t)))
        .collect();
    Query {
        raw: raw.join(" OR "),
        folded: folded.join(" OR "),
        codes,
        trigram: (!long.is_empty()).then(|| long.join(" OR ")),
    }
}

fn pad(id: i64) -> String {
    format!("{id:012}")
}

fn first_line(s: &str) -> String {
    s.split('\n').next().unwrap_or("").to_string()
}

fn json_vec(s: Option<String>) -> Vec<String> {
    s.and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Full-text search over docs, notes, knowledge items, features, symbols and commits. Each whitespace-separated word becomes
/// a quoted FTS token, OR-ed; score is `-bm25`, +10 when the hit carries a feature code from the query. Terms of 3+
/// characters also match file paths and symbol names by any part.
pub fn search(c: &Connection, query: &str, opts: &SearchOptions) -> Result<Answer<Vec<SearchHit>>> {
    let projects: Vec<Project> = match opts.project {
        None => all_projects(c)?,
        Some(slug) => match find_project(c, slug)? {
            Some(p) => vec![p],
            None => return Ok(Answer::empty("project_not_found")),
        },
    };
    // one named project: its repos regexes; all projects: every repo regex
    let in_scope = opts.project.and(projects.first()).map(|p| p.id);
    let patterns = feature_patterns(c, in_scope, None)?;
    let q = fts_query(query, &patterns);
    if q.raw.is_empty() {
        return Ok(Answer::empty("no_match"));
    }
    let kinds: HashSet<SearchKind> = if opts.kinds.is_empty() {
        ALL_KINDS.into_iter().collect()
    } else {
        opts.kinds.iter().copied().collect()
    };
    let mut hits: Vec<Hit> = Vec::new();
    for p in &projects {
        hits.extend(search_project(c, p, &q, &kinds, opts.branch)?);
    }
    for h in &mut hits {
        if h.features.iter().any(|f| q.codes.contains(f)) {
            h.hit.score += CODE_BOOST;
        }
    }
    let rank = |h: &Hit| (h.hit.score * 1e9).round() as i64;
    hits.sort_by(|a, b| {
        rank(b)
            .cmp(&rank(a))
            .then(b.central.cmp(&a.central))
            .then_with(|| a.key.cmp(&b.key))
    });
    hits.truncate(search_limit(opts.limit));
    let top: Vec<SearchHit> = hits.into_iter().map(|h| h.hit).collect();
    Ok(if top.is_empty() {
        Answer::empty("no_match")
    } else {
        Answer::Found(top)
    })
}

fn search_project(
    c: &Connection,
    project: &Project,
    q: &Query,
    kinds: &HashSet<SearchKind>,
    branch: Option<&str>,
) -> Result<Vec<Hit>> {
    let states = select_states(c, project, branch)?;
    let by_rsk: HashMap<&str, &RepoState> = states.iter().map(|s| (s.rsk.as_str(), s)).collect();
    let rsks = json_list(&states.iter().map(|s| s.rsk.as_str()).collect::<Vec<_>>());
    let mut hits: Vec<Hit> = Vec::new();

    let mut origins: Vec<&str> = Vec::new();
    if kinds.contains(&SearchKind::Doc) {
        origins.extend(["document", "repo-doc"]);
    }
    if kinds.contains(&SearchKind::Note) {
        origins.extend(["note", "summary"]);
    }
    if kinds.contains(&SearchKind::Knowledge) {
        origins.push("knowledge");
    }
    if !origins.is_empty() {
        let mut stmt = c.prepare(
            "SELECT c.id, c.submission_id, c.file, c.heading, c.line, c.origin, c.features, s.repo, s.branch, s.\"commit\",
               -bm25(chunk_fts), snippet(chunk_fts, 0, '', '', '…', 16), k.status
             FROM chunk_fts JOIN chunk c ON c.id = chunk_fts.rowid JOIN submissions s ON s.id = c.submission_id
               LEFT JOIN knowledge k ON k.submission_id = c.submission_id
             WHERE chunk_fts MATCH ?1 AND s.project_id = ?2 AND c.origin IN (SELECT value FROM json_each(?3))
               AND (c.origin <> 'repo-doc' OR c.submission_id IN (SELECT value FROM json_each(?4)))",
        )?;
        let sids = json_list(&states.iter().map(|s| s.submission_id).collect::<Vec<_>>());
        let mut rows = stmt.query(params![q.raw, project.id, json_list(&origins), sids])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let submission_id: i64 = r.get(1)?;
            let file: String = r.get(2)?;
            let heading: String = r.get::<_, Option<String>>(3)?.unwrap_or_default();
            let line: Option<i64> = r.get(4)?;
            let origin: String = r.get(5)?;
            let features = json_vec(r.get(6)?);
            let nonempty = |i: usize| -> rusqlite::Result<Option<String>> {
                Ok(r.get::<_, Option<String>>(i)?.filter(|s| !s.is_empty()))
            };
            let (repo, br, commit) = (nonempty(7)?, nonempty(8)?, nonempty(9)?);
            let (score, snippet, status): (f64, String, Option<String>) = (
                r.get(10)?,
                r.get::<_, Option<String>>(11)?.unwrap_or_default(),
                r.get(12)?,
            );
            let key = format!("chunk:{}", pad(id));
            if origin == "knowledge" {
                hits.push(Hit {
                    key,
                    features: Vec::new(),
                    central: 0,
                    hit: SearchHit {
                        kind: SearchKind::Knowledge,
                        title: heading,
                        snippet,
                        score,
                        status,
                        source: Source {
                            submission_id,
                            repo,
                            branch: None,
                            commit: None,
                            file,
                            line: None,
                            end_line: None,
                            kind: SourceKind::Knowledge,
                        },
                    },
                });
                continue;
            }
            let (kind, sk) = if origin == "document" || origin == "repo-doc" {
                (SearchKind::Doc, SourceKind::Doc)
            } else {
                (SearchKind::Note, SourceKind::Note)
            };
            hits.push(Hit {
                key,
                features,
                central: 0,
                hit: SearchHit {
                    kind,
                    title: if heading.is_empty() {
                        file.clone()
                    } else {
                        format!("{file} › {heading}")
                    },
                    snippet,
                    score,
                    status: None,
                    source: Source {
                        submission_id,
                        repo,
                        branch: br,
                        commit,
                        file,
                        line,
                        end_line: None,
                        kind: sk,
                    },
                },
            });
        }
    }

    let state_of = |rsk: &str| by_rsk[rsk];
    let node_sql = |fts: &str, kind: &str, column: i32| {
        format!(
            "SELECT n.id, n.rsk, n.name, n.key, n.file, n.line, n.end_line, n.feature, json_extract(n.attrs, '$.container'),
               json_extract(n.attrs, '$.files'), json_extract(n.attrs, '$.message'), json_extract(n.attrs, '$.features'),
               -bm25({fts}), snippet({fts}, {column}, '', '', '…', 16), (SELECT COUNT(*) FROM edge e WHERE e.dst = n.id)
             FROM {fts} JOIN node n ON n.id = {fts}.rowid
             WHERE {fts} MATCH ?1 AND n.kind = '{kind}' AND n.rsk IN (SELECT value FROM json_each(?2)) AND {}",
            if kind == "symbol" { INDEX_SYMBOL } else { INDEX_NODE }
        )
    };
    let push_nodes =
        |fts: &str, kind: &str, column: i32, m: &str, hits: &mut Vec<Hit>| -> Result<()> {
            let mut stmt = c.prepare(&node_sql(fts, kind, column))?;
            let mut rows = stmt.query(params![m, rsks])?;
            while let Some(r) = rows.next()? {
                let id: i64 = r.get(0)?;
                let rsk: String = r.get(1)?;
                let state = state_of(&rsk);
                let (name, key, file): (String, String, Option<String>) =
                    (r.get(2)?, r.get(3)?, r.get(4)?);
                let (line, end_line, feature, container): (
                    Option<i64>,
                    Option<i64>,
                    Option<String>,
                    Option<String>,
                ) = (r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?);
                let (score, snippet): (f64, String) = (
                    r.get(12)?,
                    r.get::<_, Option<String>>(13)?.unwrap_or_default(),
                );
                let central: i64 = r.get(14)?;
                let (kind_enum, title, source, features) = match kind {
                    "feature" => {
                        let files = json_vec(r.get(9)?);
                        let title = if name != key {
                            format!("{key} {name}")
                        } else {
                            key.clone()
                        };
                        (
                            SearchKind::Feature,
                            title,
                            code_source(
                                state,
                                files.first().map_or("", String::as_str),
                                None,
                                None,
                                SourceKind::Code,
                            ),
                            vec![key.clone()],
                        )
                    }
                    "symbol" => (
                        SearchKind::Symbol,
                        match &container {
                            Some(cn) if !cn.is_empty() => format!("{cn}.{name}"),
                            _ => name.clone(),
                        },
                        code_source(
                            state,
                            &file.unwrap_or_default(),
                            line,
                            end_line,
                            SourceKind::Code,
                        ),
                        feature.into_iter().collect(),
                    ),
                    _ => {
                        let message: String = r.get::<_, Option<String>>(10)?.unwrap_or_default();
                        (
                            SearchKind::Commit,
                            first_line(&message),
                            code_source(state, &key, None, None, SourceKind::Commit),
                            json_vec(r.get(11)?),
                        )
                    }
                };
                hits.push(Hit {
                    key: format!("{kind}:{}", pad(id)),
                    features,
                    central,
                    hit: SearchHit {
                        kind: kind_enum,
                        title,
                        snippet,
                        score,
                        source,
                        status: None,
                    },
                });
            }
            Ok(())
        };
    if kinds.contains(&SearchKind::Feature) {
        push_nodes("feature_fts", "feature", -1, &q.folded, &mut hits)?;
    }
    if kinds.contains(&SearchKind::Symbol) {
        // Bun's symbols_fts holds name, signature and body: the qualified name (its container, split into words) is left out of the
        // match, or every member of a class named after a feature code would be a hit for that code. It stays in the table for `words()`.
        push_nodes(
            "symbol_fts",
            "symbol",
            -1,
            &format!("{{name text}} : ({})", q.folded),
            &mut hits,
        )?;
    }
    if kinds.contains(&SearchKind::Commit) {
        push_nodes("commit_fts", "commit", 0, &q.folded, &mut hits)?;
    }
    if let (Some(m), true) = (
        &q.trigram,
        kinds.contains(&SearchKind::File) || kinds.contains(&SearchKind::Symbol),
    ) {
        let seen: HashSet<String> = hits.iter().map(|h| h.key.clone()).collect();
        for h in path_hits(c, m, &rsks, &by_rsk)? {
            if kinds.contains(&h.hit.kind) && !seen.contains(&h.key) {
                hits.push(h);
            }
        }
    }
    Ok(hits)
}

/// File and symbol hits from the trigram table: any part of a path or a name matches.
fn path_hits(
    c: &Connection,
    m: &str,
    rsks: &str,
    by_rsk: &HashMap<&str, &RepoState>,
) -> Result<Vec<Hit>> {
    let mut out = Vec::new();
    for kind in ["file", "symbol"] {
        let mut stmt = c.prepare(&format!(
            "SELECT n.id, n.rsk, n.name, n.file, n.line, n.end_line, n.feature, json_extract(n.attrs, '$.container'), -bm25(path_trigram),
               (SELECT COUNT(*) FROM edge e WHERE e.dst = n.id)
             FROM path_trigram JOIN node n ON n.id = path_trigram.rowid
             WHERE path_trigram MATCH ?1 AND n.kind = '{kind}' AND n.rsk IN (SELECT value FROM json_each(?2)) AND {}",
            if kind == "symbol" { INDEX_SYMBOL } else { INDEX_NODE }
        ))?;
        let mut rows = stmt.query(params![m, rsks])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let rsk: String = r.get(1)?;
            let state = by_rsk[rsk.as_str()];
            let (name, file): (String, Option<String>) = (r.get(2)?, r.get(3)?);
            let file = file.unwrap_or_default();
            let (line, end_line, feature, container): (
                Option<i64>,
                Option<i64>,
                Option<String>,
                Option<String>,
            ) = (r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?);
            let score: f64 = r.get(8)?;
            let central: i64 = r.get(9)?;
            let key = format!("{kind}:{}", pad(id));
            out.push(if kind == "file" {
                Hit {
                    key,
                    features: Vec::new(),
                    central,
                    hit: SearchHit {
                        kind: SearchKind::File,
                        title: file.clone(),
                        snippet: file.clone(),
                        score,
                        source: code_source(state, &file, None, None, SourceKind::Code),
                        status: None,
                    },
                }
            } else {
                let title = match &container {
                    Some(cn) if !cn.is_empty() => format!("{cn}.{name}"),
                    _ => name.clone(),
                };
                Hit {
                    key,
                    features: feature.into_iter().collect(),
                    central,
                    hit: SearchHit {
                        kind: SearchKind::Symbol,
                        snippet: title.clone(),
                        title,
                        score,
                        source: code_source(state, &file, line, end_line, SourceKind::Code),
                        status: None,
                    },
                }
            });
        }
    }
    Ok(out)
}
