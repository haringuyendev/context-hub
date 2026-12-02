//! The feature codes the hub knows for the repos a call is about. Codes come from the indexes (clusters of the code graph,
//! or the codes an older index carried); text names a feature when it holds one of these codes (`codes_in`), so no pattern
//! is configured anywhere.
use anyhow::Result;
use rusqlite::{params, Connection};

/// The distinct feature codes in scope, sorted: project and repo -> the features of that repo's indexes (every branch);
/// project only -> every feature of the project; no project -> every feature the hub knows.
pub fn feature_vocab(c: &Connection, project: Option<i64>, repo: Option<&str>) -> Result<Vec<String>> {
    let codes: Vec<String> = match (project, repo) {
        (Some(pid), Some(repo)) => {
            // rsk = "<project>|<repo>|<branch>": a range on the rsk prefix uses the node index
            let from = format!("{pid}|{repo}|");
            let to = format!("{pid}|{repo}}}");
            let mut q = c.prepare_cached(
                "SELECT DISTINCT key FROM node WHERE rsk >= ?1 AND rsk < ?2 AND kind = 'feature' ORDER BY key",
            )?;
            let rows = q.query_map(params![from, to], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        }
        (Some(pid), None) => {
            let mut q = c.prepare_cached("SELECT code FROM feature_text WHERE project_id = ?1 ORDER BY code")?;
            let rows = q.query_map([pid], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        }
        (None, _) => {
            let mut q = c.prepare_cached("SELECT DISTINCT code FROM feature_text ORDER BY code")?;
            let rows = q.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        }
    };
    Ok(codes)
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
