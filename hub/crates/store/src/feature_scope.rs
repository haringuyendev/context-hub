//! The feature codes the hub knows for the repos a call is about. Codes come from the indexes (clusters of the code graph,
//! or the codes an older index carried); text names a feature when it holds one of these codes (`codes_in`), so no pattern
//! is configured anywhere.
use anyhow::Result;
use ctxhub_core::features::distinctive;
use rusqlite::{params, Connection, OptionalExtension};

/// The words that name a feature in scope, each with its code, sorted: the code itself, and the feature's name where it
/// differs and reads as a code (`M02F00720` for `m02-m02f00720`), so text written with an older code still finds the
/// feature. Project and repo -> the features of that repo's indexes (every branch); project only -> every feature of the
/// project; no project -> every feature code the hub knows.
pub fn feature_vocab(
    c: &Connection,
    project: Option<i64>,
    repo: Option<&str>,
) -> Result<Vec<(String, String)>> {
    let rows: Vec<(String, Option<String>)> = match (project, repo) {
        (Some(pid), repo) => {
            // rsk = "<project>|<repo>|<branch>": a range on the rsk prefix uses the node index
            let (from, to) = match repo {
                Some(repo) => (format!("{pid}|{repo}|"), format!("{pid}|{repo}}}")),
                None => (format!("{pid}|"), format!("{pid}}}")),
            };
            // the rsk values of the range first, one index step each (a project holds tens of thousands of nodes
            // and only a few rsk values); then the features of each through (rsk, kind)
            let mut q = c.prepare_cached(
                "WITH RECURSIVE r(k) AS (
                   SELECT (SELECT min(rsk) FROM node WHERE rsk >= ?1 AND rsk < ?2)
                   UNION ALL
                   SELECT (SELECT min(rsk) FROM node WHERE rsk > r.k AND rsk < ?2) FROM r WHERE r.k IS NOT NULL)
                 SELECT DISTINCT n.key, n.name FROM r JOIN node n ON n.rsk = r.k AND n.kind = 'feature'
                 WHERE r.k IS NOT NULL",
            )?;
            let rows = q.query_map(params![from, to], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        }
        (None, _) => {
            let mut q = c.prepare_cached("SELECT DISTINCT code, NULL FROM feature_text")?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        }
    };
    let mut words: Vec<(String, String)> = Vec::new();
    for (code, name) in rows {
        if let Some(name) = name.filter(|n| n.as_str() != code && distinctive(n)) {
            words.push((name, code.clone()));
        }
        words.push((code.clone(), code));
    }
    words.sort();
    words.dedup();
    Ok(words)
}

/// True when at least one enrolled repo is in scope (same scope rules as `feature_vocab`).
pub fn has_repos(c: &Connection, project: Option<i64>, repo: Option<&str>) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM repos
         WHERE (?1 IS NULL OR project_id = ?1) AND (?1 IS NULL OR ?2 IS NULL OR name = ?2))",
        params![project, repo],
        |r| r.get(0),
    )?)
}

/// The feature code of each file in the index the hub holds for `repo` on `branch`, else on the repo's default branch:
/// what a new index of the repo should keep its codes from.
pub fn previous_features(
    c: &Connection,
    project: i64,
    repo: &str,
    branch: &str,
) -> Result<std::collections::BTreeMap<String, String>> {
    let default: Option<String> = c
        .query_row(
            "SELECT default_branch FROM repos WHERE project_id = ?1 AND name = ?2",
            params![project, repo],
            |r| r.get(0),
        )
        .optional()?;
    let mut q =
        c.prepare_cached("SELECT key, attrs FROM node WHERE rsk = ?1 AND kind = 'feature'")?;
    for b in std::iter::once(branch).chain(default.as_deref()) {
        let rows: Vec<(String, Option<String>)> = q
            .query_map([format!("{project}|{repo}|{b}")], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        if rows.is_empty() {
            continue;
        }
        let mut of_file = std::collections::BTreeMap::new();
        for (code, attrs) in rows {
            let files = attrs
                .and_then(|a| serde_json::from_str::<serde_json::Value>(&a).ok())
                .and_then(|v| v.get("files").cloned())
                .and_then(|f| serde_json::from_value::<Vec<String>>(f).ok())
                .unwrap_or_default();
            for f in files {
                of_file.entry(f).or_insert_with(|| code.clone());
            }
        }
        return Ok(of_file);
    }
    Ok(std::collections::BTreeMap::new())
}
