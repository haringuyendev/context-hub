//! Projects with their current submissions, the timeline of a project, and the tool-call log (src/queries/history.ts).
use super::common::{config, empty, find_project, Answer, Source, SourceKind, INDEX_NODE};
use crate::auth::HttpError;
use anyhow::Result;
use ctxhub_core::features::extract_feature_codes;
use rusqlite::{params, Connection};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Debug, Serialize)]
pub struct RepoSummary {
    pub repo: String,
    pub branch: String,
    pub commit: String,
    pub submission_id: i64,
    pub submitted_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submitter: Option<String>,
    pub divergent: bool,
    pub warnings: Value,
    pub source: Source,
}

#[derive(Debug, Serialize)]
pub struct ProjectSummary {
    pub slug: String,
    pub name: String,
    pub repos: Vec<RepoSummary>,
}

fn src(submission_id: i64, repo: Option<String>, branch: Option<String>, commit: Option<String>, file: String, line: Option<i64>, kind: SourceKind) -> Source {
    Source { submission_id, repo, branch, commit, file, line, end_line: None, kind }
}

fn some(s: String) -> Option<String> {
    (!s.is_empty()).then_some(s)
}

/// Every project with the current submission of each repo-branch.
pub fn list_projects(c: &Connection) -> Result<Vec<ProjectSummary>> {
    let mut projects = c.prepare("SELECT id, slug, name FROM projects ORDER BY slug")?;
    let mut repos = c.prepare(
        "SELECT rs.repo, rs.branch, rs.\"commit\", rs.submission_id, s.created_at, s.divergent, s.meta_json, u.name
         FROM repo_state rs JOIN submissions s ON s.id = rs.submission_id LEFT JOIN users u ON u.id = s.submitter_id
         WHERE rs.project_id = ?1 ORDER BY rs.repo, rs.branch",
    )?;
    let list: Vec<(i64, String, String)> = projects.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut out = Vec::new();
    for (id, slug, name) in list {
        let rows = repos.query_map([id], |r| {
            let (repo, branch, commit, sid): (String, String, String, i64) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
            let meta: Option<String> = r.get(6)?;
            let warnings = meta.and_then(|m| serde_json::from_str::<Value>(&m).ok()).and_then(|m| m.get("warnings").cloned()).unwrap_or(Value::from(0));
            Ok(RepoSummary {
                source: src(sid, Some(repo.clone()), Some(branch.clone()), Some(commit.clone()), "summary.md".into(), Some(1), SourceKind::Note),
                repo, branch, commit, submission_id: sid, submitted_at: r.get(4)?, submitter: r.get(7)?, divergent: r.get::<_, i64>(5)? == 1, warnings,
            })
        })?;
        out.push(ProjectSummary { slug, name, repos: rows.collect::<rusqlite::Result<_>>()? });
    }
    Ok(out)
}

#[derive(Debug, Default, Clone)]
pub struct TimelineFilter {
    pub author: Option<String>,
    pub feature: Option<String>,
    pub since: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TimelineSubmission {
    pub id: i64,
    pub kind: String,
    pub repo: String,
    pub branch: String,
    pub commit: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submitter: Option<String>,
    pub submitted_at: String,
    pub summary: String,
    pub features: Vec<String>,
    pub source: Source,
}

#[derive(Debug, Serialize)]
pub struct TimelineCommit {
    pub hash: String,
    pub date: String,
    pub author: String,
    pub message: String,
    pub features: Vec<String>,
    pub jira: Vec<String>,
    pub files: Vec<String>,
    pub repo: String,
    pub branch: String,
    pub source: Source,
}

#[derive(Debug, Serialize)]
pub struct Timeline {
    pub submissions: Vec<TimelineSubmission>,
    pub commits: Vec<TimelineCommit>,
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// An ISO 8601 date or date-time (`YYYY-MM-DD`, `YYYY-MM-DDTHH:MM[:SS[.fff]]` with `Z` or an offset; no zone means UTC) as epoch ms.
pub fn parse_date_ms(s: &str) -> Option<i64> {
    let s = s.trim();
    let b = s.as_bytes();
    let num = |from: usize, len: usize| -> Option<i64> {
        let part = s.get(from..from + len)?;
        part.bytes().all(|c| c.is_ascii_digit()).then(|| part.parse().ok()).flatten()
    };
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let (y, mo, d) = (num(0, 4)?, num(5, 2)?, num(8, 2)?);
    if !(1..=12).contains(&mo) || d < 1 || d > days_from_civil(y + i64::from(mo == 12), mo % 12 + 1, 1) - days_from_civil(y, mo, 1) {
        return None;
    }
    let mut ms = days_from_civil(y, mo, d) * 86_400_000;
    let rest = &s[10..];
    if rest.is_empty() {
        return Some(ms);
    }
    let rest = rest.strip_prefix('T').or_else(|| rest.strip_prefix(' '))?;
    let rb = rest.as_bytes();
    if rb.len() < 5 || rb[2] != b':' {
        return None;
    }
    let (h, mi) = (num(11, 2)?, num(14, 2)?);
    if h > 24 || mi > 59 {
        return None;
    }
    ms += h * 3_600_000 + mi * 60_000;
    let mut i = 5;
    if rb.get(i) == Some(&b':') {
        let sec = num(17, 2)?;
        if sec > 59 {
            return None;
        }
        ms += sec * 1000;
        i += 3;
        if rb.get(i) == Some(&b'.') {
            let frac: String = rest[i + 1..].chars().take_while(char::is_ascii_digit).collect();
            if frac.is_empty() {
                return None;
            }
            let padded = format!("{:0<3}", &frac[..frac.len().min(3)]);
            ms += padded.parse::<i64>().ok()?;
            i += 1 + frac.len();
        }
    }
    match &rest[i..] {
        "" | "Z" | "z" => Some(ms),
        tz if (tz.starts_with('+') || tz.starts_with('-')) && tz.len() >= 3 => {
            let sign = if tz.starts_with('-') { -1 } else { 1 };
            let digits: String = tz[1..].chars().filter(|c| *c != ':').collect();
            if digits.len() != 2 && digits.len() != 4 || !digits.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let (oh, om): (i64, i64) = (digits[..2].parse().ok()?, if digits.len() == 4 { digits[2..].parse().ok()? } else { 0 });
            Some(ms - sign * (oh * 3_600_000 + om * 60_000))
        }
        _ => None,
    }
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ`, like JS `Date.toISOString`.
fn iso_of(ms: i64) -> String {
    let (days, rem) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z", rem / 3_600_000, rem / 60_000 % 60, rem / 1000 % 60, rem % 1000)
}

fn since_ms(since: Option<&str>) -> Result<Option<i64>> {
    match since {
        None => Ok(None),
        Some(s) => parse_date_ms(s).map(Some).ok_or_else(|| HttpError::new(422, "invalid_since").into()),
    }
}

/// Submissions (newest first) and git commits of a project. `author` is the hub user name (exact) for submissions and a
/// case-insensitive substring of the git author for commits. `since` is an ISO date; an unparseable one is a 422 `invalid_since`.
pub fn timeline(c: &Connection, project: &str, filter: &TimelineFilter) -> Result<Answer<Timeline>> {
    let Some(p) = find_project(c, project)? else { return Ok(Answer::empty("project_not_found")) };
    let code = filter.feature.as_ref().map(|f| f.to_uppercase());
    let since = since_ms(filter.since.as_deref())?;
    let mut q = c.prepare(
        "SELECT s.id, s.kind, s.repo, s.branch, s.\"commit\", s.created_at, s.summary, s.meta_json, u.name,
           (SELECT c.id FROM chunk c WHERE c.submission_id = s.id AND c.origin != 'repo-doc' ORDER BY c.id LIMIT 1),
           (SELECT k.key FROM knowledge k WHERE k.submission_id = s.id), (SELECT k.title FROM knowledge k WHERE k.submission_id = s.id)
         FROM submissions s LEFT JOIN users u ON u.id = s.submitter_id
         WHERE s.project_id = ?1 AND (?2 IS NULL OR u.name = ?2) AND (?3 IS NULL OR datetime(s.created_at) >= datetime(?3))
           AND (?4 IS NULL OR instr(upper(coalesce(s.summary, '')), ?4) > 0 OR EXISTS (
             SELECT 1 FROM chunk c WHERE c.submission_id = s.id
               AND (instr(upper(c.text), ?4) > 0 OR EXISTS (SELECT 1 FROM json_each(c.features) WHERE value = ?4))))
         ORDER BY s.created_at DESC, s.id DESC",
    )?;
    let mut chunk_q = c.prepare("SELECT file, line, text FROM chunk WHERE id = ?1")?;
    let mut submissions = Vec::new();
    let mut rows = q.query(params![p.id, filter.author, since.map(iso_of), code])?;
    while let Some(r) = rows.next()? {
        let (id, kind, repo, branch, commit, created): (i64, String, String, String, String, String) =
            (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?);
        let submitter: Option<String> = r.get(8)?;
        if kind == "knowledge" {
            submissions.push(TimelineSubmission {
                id, kind, source: src(id, some(repo.clone()), None, None, r.get::<_, Option<String>>(10)?.unwrap_or_default(), None, SourceKind::Knowledge),
                repo, branch, commit, submitter, submitted_at: created, summary: r.get::<_, Option<String>>(11)?.unwrap_or_default(), features: Vec::new(),
            });
            continue;
        }
        let chunk: Option<(String, Option<i64>, String)> = match r.get::<_, Option<i64>>(9)? {
            None => None,
            Some(cid) => Some(chunk_q.query_row([cid], |x| Ok((x.get(0)?, x.get(1)?, x.get::<_, Option<String>>(2)?.unwrap_or_default())))?),
        };
        let summary: String = match r.get::<_, Option<String>>(6)? {
            Some(s) => s,
            None => chunk.as_ref().map(|c| c.2.clone()).unwrap_or_default(),
        };
        let file = if kind == "code-index" {
            "summary.md".to_string()
        } else {
            chunk.as_ref().map(|c| c.0.clone()).or_else(|| {
                let meta: Option<String> = r.get(7).ok().flatten();
                meta.and_then(|m| serde_json::from_str::<Value>(&m).ok()).and_then(|m| m.get("filename").and_then(Value::as_str).map(str::to_string))
            }).unwrap_or_default()
        };
        let line = if kind == "code-index" { Some(1) } else { chunk.as_ref().and_then(|c| c.1) };
        let source = src(id, some(repo.clone()), some(branch.clone()), some(commit.clone()), file, line, if kind == "document" { SourceKind::Doc } else { SourceKind::Note });
        submissions.push(TimelineSubmission {
            id, features: extract_feature_codes(&summary, config()), summary, kind, repo, branch, commit, submitter, submitted_at: created, source,
        });
    }
    let commits = commits_of(c, p.id, filter.author.as_deref(), code.as_deref(), since)?;
    if submissions.is_empty() && commits.is_empty() {
        return Ok(Answer::Empty(empty("no_match")));
    }
    Ok(Answer::Found(Timeline { submissions, commits }))
}

/// Commits of every repo-branch of the project, newest first, one per hash.
fn commits_of(c: &Connection, project_id: i64, raw_author: Option<&str>, code: Option<&str>, since: Option<i64>) -> Result<Vec<TimelineCommit>> {
    let mut q = c.prepare(&format!(
        "SELECT n.key, n.attrs, rs.repo, rs.branch, rs.submission_id, rs.\"commit\" FROM node n
           JOIN repo_state rs ON n.rsk = rs.project_id || '|' || rs.repo || '|' || rs.branch
         WHERE n.kind = 'commit' AND {INDEX_NODE} AND rs.project_id = ?1 ORDER BY json_extract(n.attrs, '$.date') DESC, n.id"
    ))?;
    let author = raw_author.map(str::to_lowercase);
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    let mut rows = q.query([project_id])?;
    while let Some(r) = rows.next()? {
        let hash: String = r.get(0)?;
        let attrs: Value = serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or(Value::Null);
        let list = |k: &str| -> Vec<String> { attrs.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default() };
        let text = |k: &str| attrs.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let features = list("features");
        if seen.contains(&hash) {
            continue;
        }
        if author.as_ref().is_some_and(|a| !text("author").to_lowercase().contains(a)) {
            continue;
        }
        if code.is_some_and(|code| !features.iter().any(|f| f == code)) {
            continue;
        }
        if let Some(since) = since {
            if parse_date_ms(&text("date")).is_none_or(|d| d < since) {
                continue;
            }
        }
        seen.insert(hash.clone());
        let (repo, branch, sid, state_commit): (String, String, i64, String) = (r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?);
        out.push(TimelineCommit {
            date: text("date"), author: text("author"), message: text("message"), features, jira: list("jira"), files: list("files"),
            source: src(sid, Some(repo.clone()), Some(branch.clone()), Some(state_commit), hash.clone(), None, SourceKind::Commit),
            hash, repo, branch,
        });
    }
    Ok(out)
}

/// Records one MCP tool call for usage stats.
pub fn log_tool(c: &Connection, user_id: i64, tool: &str, args: &Value, count: i64) -> Result<()> {
    c.execute("INSERT INTO tool_log(user_id, tool, args_json, result_count) VALUES (?1, ?2, ?3, ?4)", params![user_id, tool, serde_json::to_string(args)?, count])?;
    Ok(())
}