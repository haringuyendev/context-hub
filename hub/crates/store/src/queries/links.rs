//! Which entity tables each feature touches, and the doc chunks a feature can cite (src/queries/links.ts).
use super::common::{json_list, RepoState, Scope, Source, SourceKind, INDEX_NODE, IN_JSON};
use anyhow::Result;
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// Computed once per call: a table belongs to a feature when its name appears as a whole word in the body of one of the
/// feature's symbols.
pub struct TableLinks {
    counts: HashMap<String, HashMap<String, i64>>,
    words: HashSet<String>,
    /// Table names that are not plain identifiers, longest first, matched by substring with word boundaries.
    others: Vec<String>,
    links: HashMap<(String, String), HashSet<String>>,
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

impl TableLinks {
    /// Tables of `code` in this repo_state.
    pub fn tables(&self, state: &RepoState, code: &str) -> &HashSet<String> {
        static EMPTY: OnceLock<HashSet<String>> = OnceLock::new();
        self.links
            .get(&(state.rsk.clone(), code.to_string()))
            .unwrap_or_else(|| EMPTY.get_or_init(HashSet::new))
    }

    /// Entity table names mentioned (whole word) in `text`.
    pub fn mentioned(&self, text: &str) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        let mut add = |t: &str| {
            if !found.iter().any(|f| f == t) {
                found.push(t.to_string());
            }
        };
        for token in text
            .split(|c: char| !is_word_char(c))
            .filter(|t| !t.is_empty())
        {
            if self.words.contains(token) {
                add(token);
            }
        }
        for name in &self.others {
            for (i, _) in text.match_indices(name.as_str()) {
                let before = text[..i].chars().next_back();
                let after = text[i + name.len()..].chars().next();
                if !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char) {
                    add(name);
                    break;
                }
            }
        }
        found
    }

    /// Number of entity rows per table name in this repo_state.
    pub fn entity_count(&self, state: &RepoState, table: &str) -> i64 {
        self.counts
            .get(&state.rsk)
            .and_then(|m| m.get(table))
            .copied()
            .unwrap_or(0)
    }
}

pub fn table_links(c: &Connection, scope: &Scope, code: Option<&str>) -> Result<TableLinks> {
    let mut counts: HashMap<String, HashMap<String, i64>> = HashMap::new();
    let mut names: Vec<String> = Vec::new();
    {
        let mut q = c.prepare(&format!(
            "SELECT n.rsk, n.name, COUNT(*) FROM node n WHERE n.kind = 'entity' AND substr(n.key, 1, 6) = 'table:' AND n.rsk {IN_JSON} AND {INDEX_NODE}
               AND n.name IS NOT NULL AND n.name != '' GROUP BY n.rsk, n.name"
        ))?;
        let mut rows = q.query(params![scope.rsks])?;
        while let Some(r) = rows.next()? {
            let (rsk, name, n): (String, String, i64) = (r.get(0)?, r.get(1)?, r.get(2)?);
            if !names.contains(&name) {
                names.push(name.clone());
            }
            counts.entry(rsk).or_default().insert(name, n);
        }
    }
    let is_word = |n: &str| !n.is_empty() && n.chars().all(is_word_char);
    let words: HashSet<String> = names.iter().filter(|n| is_word(n)).cloned().collect();
    let mut others: Vec<String> = names.into_iter().filter(|n| !is_word(n)).collect();
    others.sort_by_key(|n| std::cmp::Reverse(n.len()));

    let mut out = TableLinks {
        counts,
        words,
        others,
        links: HashMap::new(),
    };
    let mut q = c.prepare(&format!(
        "SELECT n.rsk, n.feature, json_extract(n.attrs, '$.body') FROM node n
         WHERE n.kind = 'symbol' AND n.rsk {IN_JSON} AND {INDEX_NODE} AND n.feature IS NOT NULL AND json_extract(n.attrs, '$.body') IS NOT NULL
           AND (?2 IS NULL OR n.feature = ?2)"
    ))?;
    let mut rows = q.query(params![scope.rsks, code])?;
    while let Some(r) = rows.next()? {
        let (rsk, feature, body): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
        let Some(own) = out.counts.get(&rsk) else {
            continue;
        };
        let hit: Vec<String> = out
            .mentioned(&body)
            .into_iter()
            .filter(|t| own.contains_key(t))
            .collect();
        out.links.entry((rsk, feature)).or_default().extend(hit);
    }
    Ok(out)
}

/// A doc chunk a feature can cite.
#[derive(Debug, Clone)]
pub struct DocRow {
    pub file: String,
    pub heading: String,
    pub text: String,
    pub features: Vec<String>,
    pub source: Source,
}

/// Chunks a feature can cite: documents of the project and the current repo-docs of the scope.
fn doc_rows(c: &Connection, scope: &Scope) -> Result<Vec<DocRow>> {
    let sids = json_list(
        &scope
            .states
            .iter()
            .map(|s| s.submission_id)
            .collect::<Vec<_>>(),
    );
    let mut q = c.prepare(&format!(
        "SELECT c.submission_id, c.file, c.heading, c.text, c.features, c.line, s.repo, s.branch, s.\"commit\"
         FROM chunk c JOIN submissions s ON s.id = c.submission_id
         WHERE s.project_id = ?1 AND (c.origin = 'document' OR (c.origin = 'repo-doc' AND c.submission_id {IN_JSON}))
         ORDER BY c.id"
    ))?;
    let nonempty = |s: Option<String>| s.filter(|x| !x.is_empty());
    let rows = q.query_map(params![scope.project.id, sids], |r| {
        let features: Option<String> = r.get(4)?;
        let file: String = r.get(1)?;
        Ok(DocRow {
            file: file.clone(),
            heading: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            text: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            features: features
                .and_then(|f| serde_json::from_str(&f).ok())
                .unwrap_or_default(),
            source: Source {
                submission_id: r.get(0)?,
                repo: nonempty(r.get(6)?),
                branch: nonempty(r.get(7)?),
                commit: nonempty(r.get(8)?),
                file,
                line: r.get(5)?,
                end_line: None,
                kind: SourceKind::Doc,
            },
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Doc chunks carrying `code` in their features.
pub fn docs_of(c: &Connection, scope: &Scope, code: &str) -> Result<Vec<DocRow>> {
    Ok(doc_rows(c, scope)?
        .into_iter()
        .filter(|r| r.features.iter().any(|f| f == code))
        .collect())
}

/// Number of doc chunks per feature code, in one pass.
pub fn doc_counts(c: &Connection, scope: &Scope) -> Result<HashMap<String, i64>> {
    let mut counts: HashMap<String, i64> = HashMap::new();
    for r in doc_rows(c, scope)? {
        for code in r.features.iter().collect::<HashSet<_>>() {
            *counts.entry(code.clone()).or_default() += 1;
        }
    }
    Ok(counts)
}
