//! Keyword search over the features of a project (src/feature-search.ts). The Bun `feature_search` table is keyed by project and
//! code, not by repo-branch, so it keeps a table of its own here: `feature_text` (+ `feature_text_fts`). The text of a feature is its
//! code, module, the words of its endpoints (controller, method, route), handlers (handler, request), the tables its symbols touch,
//! the headings of the documents that name it and the titles of the active knowledge items that reference it.
use crate::ingest::project_rsk_bounds;
use crate::queries::common::{scope_of, Project, RepoState, INDEX_NODE};
use crate::queries::links::table_links;
use anyhow::Result;
use ctxhub_core::text::{fold_text, fts_terms, split_identifier};
use rusqlite::{params, Connection};
use std::collections::BTreeMap;

/// Most distinct words of a query that reach the keyword search; the rest of a long query is ignored.
const MAX_QUERY_TERMS: usize = 32;

/// The words of a query, lower-cased and distinct, at most 32 (the rest of a long query is ignored).
pub fn capped_query(query: &str) -> String {
    let mut seen: Vec<String> = Vec::new();
    for word in query.split_whitespace() {
        let w = word.to_lowercase();
        if !seen.contains(&w) {
            seen.push(w);
        }
    }
    seen.truncate(MAX_QUERY_TERMS);
    seen.join(" ")
}

#[derive(Debug, Clone, PartialEq)]
pub struct FeatureHit {
    pub code: String,
    pub score: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FeatureName {
    pub title: String,
    pub agent: Option<String>,
    pub updated_at: String,
}

/// Feature code -> its folded words, in the order they were added.
type Words = BTreeMap<String, Vec<String>>;

fn add_words(words: &mut Words, code: Option<&str>, identifiers: &[Option<&str>]) {
    let Some(set) = code.and_then(|c| words.get_mut(c)) else {
        return;
    };
    for id in identifiers.iter().flatten().filter(|s| !s.is_empty()) {
        for w in split_identifier(id) {
            let w = fold_text(&w);
            if !set.contains(&w) {
                set.push(w);
            }
        }
    }
}

/// Every repo-branch the project holds nodes for, as the scope the table links read through.
fn project_states(c: &Connection, project_id: i64) -> Result<Vec<RepoState>> {
    // One index seek per repo-branch (each step jumps to the next rsk), not a walk over every node of the project.
    let mut q = c.prepare(
        "WITH RECURSIVE r(rsk) AS (
           SELECT min(rsk) FROM node WHERE rsk >= ?1 AND rsk < ?2
           UNION ALL SELECT (SELECT min(rsk) FROM node WHERE rsk > r.rsk AND rsk < ?2) FROM r WHERE r.rsk IS NOT NULL
         ) SELECT rsk FROM r WHERE rsk IS NOT NULL ORDER BY rsk",
    )?;
    let (lo, hi) = project_rsk_bounds(project_id);
    let rsks = q
        .query_map([&lo, &hi], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rsks
        .into_iter()
        .map(|rsk| {
            let mut parts = rsk.splitn(3, '|').skip(1);
            let (repo, branch) = (
                parts.next().unwrap_or("").to_string(),
                parts.next().unwrap_or("").to_string(),
            );
            RepoState {
                repo,
                branch,
                submission_id: 0,
                commit: String::new(),
                rsk,
            }
        })
        .filter(|s| !s.repo.is_empty())
        .collect())
}

/// A feature reference of an active knowledge item: the code as written, the title, the agent and the time of the submission.
type ActiveName = (String, String, Option<String>, String);

/// Newest version of every knowledge item of a project that is active, once for each feature code in its refs (as written).
fn active_names(c: &Connection, project_id: i64, code: Option<&str>) -> Result<Vec<ActiveName>> {
    let mut q = c.prepare(
        "SELECT j.value, k.title, k.agent, s.created_at
         FROM knowledge k JOIN submissions s ON s.id = k.submission_id, json_each(k.refs_json, '$.features') j
         WHERE k.project_id = ?1 AND k.status = 'active' AND (?2 IS NULL OR upper(j.value) = upper(?2))
           AND k.version = (SELECT max(m.version) FROM knowledge m WHERE m.project_id = k.project_id AND m.repo = k.repo AND m.key = k.key)
         ORDER BY s.created_at, k.submission_id",
    )?;
    let rows = q.query_map(params![project_id, code], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Search text of the features of one project (only `codes` when given), written to `feature_text`. `codes` match
/// case-insensitively. Features that no longer exist lose their row. Runs inside the caller's transaction when there is one.
pub fn rebuild_feature_search(
    c: &Connection,
    project_id: i64,
    codes: Option<&[String]>,
) -> Result<()> {
    c.execute_batch("SAVEPOINT feature_text")?;
    match rebuild(c, project_id, codes) {
        Ok(()) => Ok(c.execute_batch("RELEASE feature_text")?),
        Err(e) => {
            let _ = c.execute_batch("ROLLBACK TO feature_text; RELEASE feature_text");
            Err(e)
        }
    }
}

fn rebuild(c: &Connection, project_id: i64, codes: Option<&[String]>) -> Result<()> {
    let states = project_states(c, project_id)?;
    let only: Option<String> = codes.map(serde_json::to_string).transpose()?;
    let mut words: Words = BTreeMap::new();
    if !states.is_empty() {
        let rsks =
            serde_json::to_string(&states.iter().map(|s| s.rsk.as_str()).collect::<Vec<_>>())?;
        let read = |kind: &str,
                    cols: &str,
                    n: usize,
                    code_col: &str|
         -> Result<Vec<Vec<Option<String>>>> {
            let mut q = c.prepare(&format!(
                "SELECT {cols} FROM node n WHERE n.kind = ?3 AND n.rsk IN (SELECT value FROM json_each(?1)) AND {INDEX_NODE}
                   AND (?2 IS NULL OR upper({code_col}) IN (SELECT upper(value) FROM json_each(?2)))"
            ))?;
            let rows = q.query_map(params![rsks, only, kind], |r| {
                (0..n)
                    .map(|i| r.get::<_, Option<String>>(i))
                    .collect::<rusqlite::Result<Vec<_>>>()
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        };
        let features = read("feature", "n.key, n.module", 2, "n.key")?;
        for f in &features {
            if let Some(code) = &f[0] {
                words.entry(code.clone()).or_default();
            }
        }
        for f in &features {
            add_words(
                &mut words,
                f[0].as_deref(),
                &[f[0].as_deref(), f[1].as_deref()],
            );
        }
        for e in read("endpoint", "n.feature, json_extract(n.attrs, '$.controller'), json_extract(n.attrs, '$.method'), json_extract(n.attrs, '$.route')", 4, "n.feature")? {
            add_words(&mut words, e[0].as_deref(), &[e[1].as_deref(), e[2].as_deref(), e[3].as_deref()]);
        }
        for h in read("handler", "n.feature, n.name, n.qualified", 3, "n.feature")? {
            add_words(
                &mut words,
                h[0].as_deref(),
                &[h[1].as_deref(), h[2].as_deref()],
            );
        }
        let project = Project {
            id: project_id,
            slug: String::new(),
            name: String::new(),
            default_branch: String::new(),
        };
        let scope = scope_of(project, states.clone());
        let single = codes.filter(|c| c.len() == 1).map(|c| c[0].as_str());
        let links = table_links(c, &scope, single)?;
        let known: Vec<String> = words.keys().cloned().collect();
        for state in &states {
            for code in &known {
                let tables: Vec<String> = {
                    let mut t: Vec<String> = links.tables(state, code).iter().cloned().collect();
                    t.sort();
                    t
                };
                let refs: Vec<Option<&str>> = tables.iter().map(|t| Some(t.as_str())).collect();
                add_words(&mut words, Some(code), &refs);
            }
        }
    }

    let mut heading_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
    {
        // `+ch.id`: ordering by the bare rowid made SQLite walk every chunk in id order instead of the project's rows through idx_chunk_rsk.
        let mut q = c.prepare(
            "SELECT DISTINCT j.value, ch.heading, ch.id FROM chunk ch, json_each(ch.features) j
             WHERE ch.rsk >= ?1 AND ch.rsk < ?2 AND ch.origin IN ('document', 'repo-doc') AND ch.heading != ''
               AND (?3 IS NULL OR upper(j.value) IN (SELECT upper(value) FROM json_each(?3))) ORDER BY +ch.id",
        )?;
        let (lo, hi) = project_rsk_bounds(project_id);
        let rows = q.query_map(params![lo, hi, only], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (code, heading) = row?;
            let list = heading_of.entry(code).or_default();
            let h = fold_text(&heading);
            if !list.contains(&h) {
                list.push(h);
            }
        }
    }
    let by_upper: BTreeMap<String, String> = words
        .keys()
        .map(|c| (c.to_uppercase(), c.clone()))
        .collect();
    let mut title_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (reference, title, _, _) in active_names(c, project_id, None)? {
        if let Some(code) = by_upper.get(&reference.to_uppercase()) {
            title_of
                .entry(code.clone())
                .or_default()
                .push(fold_text(&title));
        }
    }
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    for (code, set) in &words {
        let mut parts: Vec<&str> = set.iter().map(String::as_str).collect();
        parts.extend(
            heading_of
                .get(code)
                .into_iter()
                .flatten()
                .map(String::as_str),
        );
        parts.extend(title_of.get(code).into_iter().flatten().map(String::as_str));
        texts.insert(code.clone(), parts.join(" "));
    }

    let stale: Vec<(i64, String)> = {
        let mut q = c.prepare("SELECT id, code FROM feature_text WHERE project_id = ?1 AND (?2 IS NULL OR upper(code) IN (SELECT upper(value) FROM json_each(?2)))")?;
        let rows = q.query_map(params![project_id, only], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for (id, code) in &stale {
        if !texts.contains_key(code) {
            c.execute("DELETE FROM feature_text_fts WHERE rowid = ?1", [id])?;
            c.execute("DELETE FROM feature_text WHERE id = ?1", [id])?;
        }
    }
    for (code, text) in &texts {
        match stale.iter().find(|(_, c)| c == code) {
            None => {
                c.execute(
                    "INSERT INTO feature_text(project_id, code, text) VALUES (?1, ?2, ?3)",
                    params![project_id, code, text],
                )?;
                c.execute(
                    "INSERT INTO feature_text_fts(rowid, text) VALUES (?1, ?2)",
                    params![c.last_insert_rowid(), text],
                )?;
            }
            Some((id, _)) => {
                c.execute("DELETE FROM feature_text_fts WHERE rowid = ?1", [id])?;
                c.execute(
                    "UPDATE feature_text SET text = ?1 WHERE id = ?2",
                    params![text, id],
                )?;
                c.execute(
                    "INSERT INTO feature_text_fts(rowid, text) VALUES (?1, ?2)",
                    params![id, text],
                )?;
            }
        }
    }
    Ok(())
}

/// Features that have no search text yet (a hub indexed before the table existed) get their row. A hub that is up to date returns
/// without taking a write transaction.
pub fn ensure_feature_search(c: &mut Connection) -> Result<()> {
    const GAP: &str = "SELECT DISTINCT CAST(substr(n.rsk, 1, instr(n.rsk, '|') - 1) AS INTEGER), n.key FROM node n
       WHERE n.kind = 'feature' AND substr(n.key, 1, 10) <> 'discovery:'
         AND NOT EXISTS (SELECT 1 FROM feature_text s WHERE s.project_id = CAST(substr(n.rsk, 1, instr(n.rsk, '|') - 1) AS INTEGER) AND s.code = n.key)";
    let gaps = |c: &Connection| -> Result<Vec<(i64, String)>> {
        let mut q = c.prepare(GAP)?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    };
    if gaps(c)?.is_empty() {
        return Ok(());
    }
    // Read again under the write lock: another process opening the database now may have filled the gap already.
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let mut by_project: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    for (p, code) in gaps(&tx)? {
        by_project.entry(p).or_default().push(code);
    }
    for (project_id, codes) in by_project {
        rebuild_feature_search(&tx, project_id, Some(&codes))?;
    }
    tx.commit()?;
    Ok(())
}

/// Feature codes of a project matching any word of `query`, best first.
pub fn search_feature_codes(
    c: &Connection,
    project_id: i64,
    query: &str,
) -> Result<Vec<FeatureHit>> {
    let Some(terms) = fts_terms(query) else {
        return Ok(Vec::new());
    };
    let mut q = c.prepare(
        "SELECT s.code, bm25(feature_text_fts) AS rank FROM feature_text_fts JOIN feature_text s ON s.id = feature_text_fts.rowid
         WHERE feature_text_fts MATCH ?1 AND s.project_id = ?2 ORDER BY rank, s.code",
    )?;
    let rows = q.query_map(params![terms, project_id], |r| {
        Ok(FeatureHit {
            code: r.get(0)?,
            score: -r.get::<_, f64>(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The names knowledge items give a feature: title, the agent that wrote it (when known) and when, oldest first.
pub fn feature_names(c: &Connection, project_id: i64, code: &str) -> Result<Vec<FeatureName>> {
    Ok(active_names(c, project_id, Some(code))?
        .into_iter()
        .map(|(_, title, agent, updated_at)| FeatureName {
            title,
            agent: agent.filter(|a| !a.is_empty()),
            updated_at,
        })
        .collect())
}
