//! Projects with their current submissions, the timeline of a project, and the tool-call log (src/queries/history.ts).
use super::common::{empty, find_project, Answer, Source, SourceKind, INDEX_NODE};
use crate::auth::HttpError;
use crate::feature_scope::feature_vocab;
use anyhow::Result;
use ctxhub_core::features::codes_in;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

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

fn src(
    submission_id: i64,
    repo: Option<String>,
    branch: Option<String>,
    commit: Option<String>,
    file: String,
    line: Option<i64>,
    kind: SourceKind,
) -> Source {
    Source {
        submission_id,
        repo,
        branch,
        commit,
        file,
        line,
        end_line: None,
        kind,
    }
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
    let list: Vec<(i64, String, String)> = projects
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = Vec::new();
    for (id, slug, name) in list {
        let rows = repos.query_map([id], |r| {
            let (repo, branch, commit, sid): (String, String, String, i64) =
                (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
            let meta: Option<String> = r.get(6)?;
            let warnings = meta
                .and_then(|m| serde_json::from_str::<Value>(&m).ok())
                .and_then(|m| m.get("warnings").cloned())
                .unwrap_or(Value::from(0));
            Ok(RepoSummary {
                source: src(
                    sid,
                    Some(repo.clone()),
                    Some(branch.clone()),
                    Some(commit.clone()),
                    "summary.md".into(),
                    Some(1),
                    SourceKind::Note,
                ),
                repo,
                branch,
                commit,
                submission_id: sid,
                submitted_at: r.get(4)?,
                submitter: r.get(7)?,
                divergent: r.get::<_, i64>(5)? == 1,
                warnings,
            })
        })?;
        out.push(ProjectSummary {
            slug,
            name,
            repos: rows.collect::<rusqlite::Result<_>>()?,
        });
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

/// An ISO 8601 date or date-time as epoch ms, accepting what JS `Date.parse` does for these forms: `YYYY-MM-DD`, then `T` or a
/// space, `HH:MM`, optional `:SS` and `.fff`, and a zone of `Z`, `+HH`, `+HHMM` or `+HH:MM` (none means UTC). Hour 24 is allowed.
/// The calendar date is checked by chrono.
pub fn parse_date_ms(s: &str) -> Option<i64> {
    let s = s.trim();
    let date = chrono::NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok()?;
    let mut ms = date
        .and_time(chrono::NaiveTime::MIN)
        .and_utc()
        .timestamp_millis();
    let rest = &s[10..];
    if rest.is_empty() {
        return Some(ms);
    }
    let rest = rest.strip_prefix('T').or_else(|| rest.strip_prefix(' '))?;
    let b = rest.as_bytes();
    let two = |at: usize| -> Option<i64> {
        let d = b.get(at..at + 2)?;
        d.iter()
            .all(u8::is_ascii_digit)
            .then(|| i64::from(d[0] - b'0') * 10 + i64::from(d[1] - b'0'))
    };
    if b.get(2) != Some(&b':') {
        return None;
    }
    let (h, mi) = (two(0)?, two(3)?);
    if h > 24 || mi > 59 {
        return None;
    }
    ms += h * 3_600_000 + mi * 60_000;
    let mut i = 5;
    if b.get(i) == Some(&b':') {
        let sec = two(i + 1)?;
        if sec > 59 {
            return None;
        }
        ms += sec * 1000;
        i += 3;
        if b.get(i) == Some(&b'.') {
            let frac: String = rest[i + 1..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            if frac.is_empty() {
                return None;
            }
            ms += format!("{:0<3}", &frac[..frac.len().min(3)])
                .parse::<i64>()
                .ok()?;
            i += 1 + frac.len();
        }
    }
    match &rest[i..] {
        "" | "Z" | "z" => Some(ms),
        tz if tz.starts_with(['+', '-']) => {
            let sign = if tz.starts_with('-') { -1 } else { 1 };
            let digits: String = tz[1..].chars().filter(|c| *c != ':').collect();
            if !matches!(digits.len(), 2 | 4) || !digits.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let oh: i64 = digits[..2].parse().ok()?;
            let om: i64 = if digits.len() == 4 {
                digits[2..].parse().ok()?
            } else {
                0
            };
            Some(ms - sign * (oh * 3_600_000 + om * 60_000))
        }
        _ => None,
    }
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ`, like JS `Date.toISOString`.
pub fn iso_of(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .unwrap_or_default()
}

fn since_ms(since: Option<&str>) -> Result<Option<i64>> {
    match since {
        None => Ok(None),
        Some(s) => parse_date_ms(s)
            .map(Some)
            .ok_or_else(|| HttpError::new(422, "invalid_since").into()),
    }
}

/// Submissions (newest first) and git commits of a project. `author` is the hub user name (exact) for submissions and a
/// case-insensitive substring of the git author for commits. `since` is an ISO date; an unparseable one is a 422 `invalid_since`.
pub fn timeline(
    c: &Connection,
    project: &str,
    filter: &TimelineFilter,
) -> Result<Answer<Timeline>> {
    let Some(p) = find_project(c, project)? else {
        return Ok(Answer::empty("project_not_found"));
    };
    let code = filter.feature.as_ref().map(|f| f.to_uppercase()); // compared with upper(...) and, without case, with codes
    let since = since_ms(filter.since.as_deref())?;
    let mut q = c.prepare(
        "SELECT s.id, s.kind, s.repo, s.branch, s.\"commit\", s.created_at, s.summary, s.meta_json, u.name,
           (SELECT c.id FROM chunk c WHERE c.submission_id = s.id AND c.origin != 'repo-doc' ORDER BY c.id LIMIT 1),
           (SELECT k.key FROM knowledge k WHERE k.submission_id = s.id), (SELECT k.title FROM knowledge k WHERE k.submission_id = s.id),
           (?4 IS NOT NULL AND EXISTS (SELECT 1 FROM chunk c, json_each(c.features) WHERE c.submission_id = s.id AND upper(value) = ?4))
         FROM submissions s LEFT JOIN users u ON u.id = s.submitter_id
         WHERE s.project_id = ?1 AND (?2 IS NULL OR u.name = ?2) AND (?3 IS NULL OR datetime(s.created_at) >= datetime(?3))
           AND (?4 IS NULL OR instr(upper(coalesce(s.summary, '')), ?4) > 0 OR EXISTS (
             SELECT 1 FROM chunk c WHERE c.submission_id = s.id
               AND (instr(upper(c.text), ?4) > 0 OR EXISTS (SELECT 1 FROM json_each(c.features) WHERE upper(value) = ?4))))
           -- the substring test above only narrows; a row counts when it is tagged with the feature or names it as a whole word
         ORDER BY s.created_at DESC, s.id DESC",
    )?;
    let mut chunk_q = c.prepare("SELECT file, line, text FROM chunk WHERE id = ?1")?;
    let mut submissions = Vec::new();
    // feature vocabularies by submission repo ("" = the project: a document has no repo)
    let mut vocabs: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut rows = q.query(params![p.id, filter.author, since.map(iso_of), code])?;
    while let Some(r) = rows.next()? {
        let (id, kind, repo, branch, commit, created): (
            i64,
            String,
            String,
            String,
            String,
            String,
        ) = (
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
        );
        let submitter: Option<String> = r.get(8)?;
        if let Some(code) = &code {
            let tagged: bool = r.get::<_, Option<bool>>(12)?.unwrap_or(false);
            let first_text: Option<String> = match r.get::<_, Option<i64>>(9)? {
                Some(cid) => chunk_q
                    .query_row([cid], |x| x.get::<_, Option<String>>(2))
                    .optional()?
                    .flatten(),
                None => None,
            };
            let summary_text = r.get::<_, Option<String>>(6)?.unwrap_or_default();
            let named = [summary_text.as_str(), first_text.as_deref().unwrap_or("")]
                .iter()
                .any(|t| names_whole(t, code));
            // a note or document counts by the tags the hub stored (what its row shows); only a code index, which
            // carries no tags of its own, counts by naming the code in its summary
            let counts = if kind == "code-index" {
                tagged || named
            } else {
                tagged
            };
            if !counts {
                continue;
            }
        }
        if kind == "knowledge" {
            submissions.push(TimelineSubmission {
                id,
                kind,
                source: src(
                    id,
                    some(repo.clone()),
                    None,
                    None,
                    r.get::<_, Option<String>>(10)?.unwrap_or_default(),
                    None,
                    SourceKind::Knowledge,
                ),
                repo,
                branch,
                commit,
                submitter,
                submitted_at: created,
                summary: r.get::<_, Option<String>>(11)?.unwrap_or_default(),
                features: Vec::new(),
            });
            continue;
        }
        let chunk: Option<(String, Option<i64>, String)> = match r.get::<_, Option<i64>>(9)? {
            None => None,
            Some(cid) => Some(chunk_q.query_row([cid], |x| {
                Ok((
                    x.get(0)?,
                    x.get(1)?,
                    x.get::<_, Option<String>>(2)?.unwrap_or_default(),
                ))
            })?),
        };
        let summary: String = match r.get::<_, Option<String>>(6)? {
            Some(s) => s,
            None => chunk.as_ref().map(|c| c.2.clone()).unwrap_or_default(),
        };
        let file = if kind == "code-index" {
            "summary.md".to_string()
        } else {
            chunk
                .as_ref()
                .map(|c| c.0.clone())
                .or_else(|| {
                    let meta: Option<String> = r.get(7).ok().flatten();
                    meta.and_then(|m| serde_json::from_str::<Value>(&m).ok())
                        .and_then(|m| {
                            m.get("filename")
                                .and_then(Value::as_str)
                                .map(str::to_string)
                        })
                })
                .unwrap_or_default()
        };
        let line = if kind == "code-index" {
            Some(1)
        } else {
            chunk.as_ref().and_then(|c| c.1)
        };
        let source = src(
            id,
            some(repo.clone()),
            some(branch.clone()),
            some(commit.clone()),
            file,
            line,
            if kind == "document" {
                SourceKind::Doc
            } else {
                SourceKind::Note
            },
        );
        submissions.push(TimelineSubmission {
            id,
            features: {
                // a note or document shows the features the hub tagged it with when stored
                let mut stored: Vec<String> = Vec::new();
                if kind != "code-index" {
                    let mut tags = c.prepare_cached(
                        "SELECT value FROM chunk c, json_each(c.features) WHERE c.submission_id = ?1 ORDER BY c.id, json_each.key",
                    )?;
                    for t in tags.query_map([id], |x| x.get::<_, String>(0))? {
                        let t = t?;
                        if !stored.contains(&t) {
                            stored.push(t);
                        }
                    }
                }
                if !stored.is_empty() {
                    stored
                } else {
                if !vocabs.contains_key(&repo) {
                    let scoped = (!repo.is_empty()).then_some(repo.as_str());
                    vocabs.insert(repo.clone(), feature_vocab(c, Some(p.id), scoped)?);
                }
                codes_in(&summary, &vocabs[&repo])
                }
            },
            summary,
            kind,
            repo,
            branch,
            commit,
            submitter,
            submitted_at: created,
            source,
        });
    }
    let commits = commits_of(c, p.id, filter.author.as_deref(), code.as_deref(), since)?;
    if submissions.is_empty() && commits.is_empty() {
        return Ok(Answer::Empty(empty("no_match")));
    }
    Ok(Answer::Found(Timeline {
        submissions,
        commits,
    }))
}

/// Commits of every repo-branch of the project, newest first, one per hash.
fn commits_of(
    c: &Connection,
    project_id: i64,
    raw_author: Option<&str>,
    code: Option<&str>,
    since: Option<i64>,
) -> Result<Vec<TimelineCommit>> {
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
        let list = |k: &str| -> Vec<String> {
            attrs
                .get(k)
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        };
        let text = |k: &str| {
            attrs
                .get(k)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let features = list("features");
        if seen.contains(&hash) {
            continue;
        }
        if author
            .as_ref()
            .is_some_and(|a| !text("author").to_lowercase().contains(a))
        {
            continue;
        }
        if code.is_some_and(|code| !features.iter().any(|f| f.eq_ignore_ascii_case(code))) {
            continue;
        }
        if let Some(since) = since {
            if parse_date_ms(&text("date")).is_none_or(|d| d < since) {
                continue;
            }
        }
        seen.insert(hash.clone());
        let (repo, branch, sid, state_commit): (String, String, i64, String) =
            (r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?);
        out.push(TimelineCommit {
            date: text("date"),
            author: text("author"),
            message: text("message"),
            features,
            jira: list("jira"),
            files: list("files"),
            source: src(
                sid,
                Some(repo.clone()),
                Some(branch.clone()),
                Some(state_commit),
                hash.clone(),
                None,
                SourceKind::Commit,
            ),
            hash,
            repo,
            branch,
        });
    }
    Ok(out)
}

/// Records one MCP tool call for usage stats.
pub fn log_tool(c: &Connection, user_id: i64, tool: &str, args: &Value, count: i64) -> Result<()> {
    c.execute(
        "INSERT INTO tool_log(user_id, tool, args_json, result_count) VALUES (?1, ?2, ?3, ?4)",
        params![user_id, tool, serde_json::to_string(args)?, count],
    )?;
    Ok(())
}

/// True when `text` holds `code` (upper case) as a whole word: not inside a longer word (`store` in `restore`).
fn names_whole(text: &str, code: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    text.split(|c: char| !word(c))
        .any(|w| w.to_uppercase() == code)
}
