//! The feature regexes of the repos a call is about. There is no hub-wide regex: a code is a feature code only where an
//! enrolled repo declares a `feature_regex` that finds it ("" turns codes off for that repo).
use anyhow::Result;
use rusqlite::{params, Connection};

/// The distinct non-empty `feature_regex` values of the repos in scope, in enrolment order:
/// project and repo -> that repo's; project only -> every repo of the project; no project -> every repo.
pub fn feature_patterns(
    c: &Connection,
    project: Option<i64>,
    repo: Option<&str>,
) -> Result<Vec<String>> {
    let mut q = c.prepare_cached(
        "SELECT feature_regex FROM repos
         WHERE feature_regex <> '' AND (?1 IS NULL OR project_id = ?1) AND (?1 IS NULL OR ?2 IS NULL OR name = ?2)
         ORDER BY id",
    )?;
    let mut out: Vec<String> = Vec::new();
    for r in q.query_map(params![project, repo], |r| r.get::<_, String>(0))? {
        let r = r?;
        if !out.contains(&r) {
            out.push(r);
        }
    }
    Ok(out)
}

/// True when at least one enrolled repo is in scope (same scope rules as `feature_patterns`).
pub fn has_repos(c: &Connection, project: Option<i64>, repo: Option<&str>) -> Result<bool> {
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM repos
         WHERE (?1 IS NULL OR project_id = ?1) AND (?1 IS NULL OR ?2 IS NULL OR name = ?2))",
        params![project, repo],
        |r| r.get(0),
    )?)
}

/// `patterns` as the `&str` slice `codes_in` takes.
pub fn as_strs(patterns: &[String]) -> Vec<&str> {
    patterns.iter().map(String::as_str).collect()
}
