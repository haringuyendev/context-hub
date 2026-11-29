//! Negative knowledge (src/candidates.ts): a stored session sentence that says an approach was reverted becomes a pending
//! candidate, with the nearest earlier command (and its exit code) and the files edited just before it as evidence. A dev or admin
//! accepts it (it becomes a knowledge item that remembers its session) or rejects it. Only stored, masked text is ever looked at.
use crate::auth::{require_role, HttpError, Role, User};
use crate::knowledge::{put_knowledge_in, repo_enrolled};
use crate::queries::common::find_project;
use crate::submit::discard_payload;
use crate::Store;
use anyhow::Result;
use fancy_regex::Regex;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

/// Whole words only (`(?<!\p{L})…(?!\p{L})`), any case. "lỗi", "hỏng", "failed" and "broken" are deliberately absent.
fn whole(p: &str) -> Regex {
    Regex::new(&format!(r"(?i)(?<!\p{{L}})(?:{p})(?!\p{{L}})")).unwrap()
}

pub static REVERSAL_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"đã\s+revert",
        r"revert\s+lại",
        "rollback",
        r"bỏ\s+cách\s+này",
        r"quay\s+lại\s+cách\s+cũ",
        r"không\s+dùng\s+[^.!?\n]{1,80}?\s+nữa",
        "reverted",
        r"rolled\s+back",
        r"gave\s+up\s+on",
        r"backed\s+out",
        r"dropped\s+the\s+approach",
    ]
    .iter()
    .map(|p| whole(p))
    .collect()
});

/// True when `text` says an approach was undone. Curly apostrophes and composed/decomposed marks do not matter.
pub fn detect_reversal(text: &str) -> bool {
    let t: String = text
        .nfc()
        .map(|c| {
            if matches!(c, '\u{2018}' | '\u{2019}' | '\u{02bc}') {
                '\''
            } else {
                c
            }
        })
        .collect();
    REVERSAL_PATTERNS.iter().any(|p| match p.is_match(&t) {
        Ok(hit) => hit,
        Err(e) => {
            debug_assert!(false, "reversal pattern failed: {e}"); // the kind of error only, never the text
            false
        }
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandEvidence {
    pub text: String,
    pub exit_code: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<CommandEvidence>,
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    pub id: i64,
    pub project_id: i64,
    pub repo: String,
    pub session_id: i64,
    pub record_id: i64,
    pub text: String,
    pub evidence: Evidence,
    pub state: String,
    pub created_at: String,
}

/// How many records before the sentence are searched for edits.
const EDIT_WINDOW: i64 = 10;
const MAX_COMMAND_CHARS: usize = 200;
const MAX_BODY_CHARS: usize = 2000;

fn evidence_before(c: &Connection, session_id: i64, record_id: i64) -> Result<Evidence> {
    let command: Option<(Option<String>, Option<i64>)> = c
        .query_row(
            "SELECT text, exit_code FROM session_record WHERE session_id = ?1 AND id < ?2 AND kind = 'command' ORDER BY id DESC LIMIT 1",
            params![session_id, record_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let mut q = c.prepare("SELECT kind, file FROM session_record WHERE session_id = ?1 AND id < ?2 ORDER BY id DESC LIMIT ?3")?;
    let recent = q.query_map(params![session_id, record_id, EDIT_WINDOW], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
    })?;
    let mut files: Vec<String> = Vec::new();
    for row in recent {
        let (kind, file) = row?;
        if let (true, Some(f)) = (kind == "edit", file.filter(|f| !f.is_empty())) {
            if !files.contains(&f) {
                files.push(f);
            }
        }
    }
    Ok(Evidence {
        command: command.map(|(text, exit_code)| CommandEvidence {
            text: text
                .unwrap_or_default()
                .chars()
                .take(MAX_COMMAND_CHARS)
                .collect(),
            exit_code,
        }),
        files,
    })
}

/// Called by `ingest_records` for a newly stored `user` or `conclusion` record; does nothing when the text is no reversal.
pub fn note_reversal(
    c: &Connection,
    project_id: i64,
    repo: &str,
    session_id: i64,
    record_id: i64,
    text: &str,
    now: &str,
) -> Result<bool> {
    if !detect_reversal(text) {
        return Ok(false);
    }
    let evidence = evidence_before(c, session_id, record_id)?;
    let changed = c.execute(
        "INSERT OR IGNORE INTO candidate(project_id, repo, session_id, record_id, text, evidence_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![project_id, repo, session_id, record_id, text, serde_json::to_string(&evidence)?, now],
    )?;
    Ok(changed > 0)
}

const COLUMNS: &str =
    "id, project_id, repo, session_id, record_id, text, evidence_json, state, created_at";

fn view(r: &rusqlite::Row) -> rusqlite::Result<Candidate> {
    let evidence: String = r.get(6)?;
    Ok(Candidate {
        id: r.get(0)?,
        project_id: r.get(1)?,
        repo: r.get(2)?,
        session_id: r.get(3)?,
        record_id: r.get(4)?,
        text: r.get(5)?,
        evidence: serde_json::from_str(&evidence).unwrap_or_default(),
        state: r.get(7)?,
        created_at: r.get(8)?,
    })
}

pub fn list_candidates(
    c: &Connection,
    project_id: i64,
    state: Option<&str>,
) -> Result<Vec<Candidate>> {
    let mut q = c.prepare(&format!("SELECT {COLUMNS} FROM candidate WHERE project_id = ?1 AND (?2 IS NULL OR state = ?2) ORDER BY id"))?;
    let rows = q.query_map(params![project_id, state], view)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn get_candidate(c: &Connection, id: i64) -> Result<Option<Candidate>> {
    Ok(c.query_row(
        &format!("SELECT {COLUMNS} FROM candidate WHERE id = ?1"),
        [id],
        view,
    )
    .optional()?)
}

/// What a reviewer may add when accepting; the defaults are the candidate's text as body and its evidence as refs.
#[derive(Debug, Clone, Default)]
pub struct AcceptExtra {
    pub body: Option<String>,
    pub key: Option<String>,
    /// `active` (the default), `retired` or `rejected`.
    pub status: Option<String>,
    pub agent: Option<String>,
    pub files: Vec<String>,
    pub features: Vec<String>,
    pub tickets: Vec<String>,
}

fn evidence_line(e: &Evidence) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(cmd) = &e.command {
        let first = cmd.text.split('\n').next().unwrap_or("");
        let code = cmd.exit_code.map_or("?".to_string(), |c| c.to_string());
        parts.push(format!("lệnh gần nhất: {first} (mã thoát {code})"));
    }
    if !e.files.is_empty() {
        parts.push(format!("file đã sửa: {}", e.files.join(", ")));
    }
    parts.join("; ")
}

/// The candidate `id` of project `project` (slug); one of another project is reported as missing.
fn own_candidate(c: &Connection, project: &str, id: i64) -> Result<Candidate> {
    let found = get_candidate(c, id)?;
    let p = find_project(c, project)?;
    match (found, p) {
        (Some(cand), Some(p)) if cand.project_id == p.id => Ok(cand),
        _ => Err(HttpError::new(404, "candidate_not_found").into()),
    }
}

/// Turns a pending candidate of `project` into a knowledge item (kind and title are the reviewer's) and returns its key. The item
/// names the session it came from and refs the edited files of the evidence. Role: dev or admin. Unless `extra.status` says
/// otherwise the item is active. The claim and the write share one transaction, so a refused write leaves the candidate pending.
#[allow(clippy::too_many_arguments)] // the eight parameters of acceptCandidate in src/candidates.ts
pub fn accept_candidate(
    store: &Store,
    data_dir: &Path,
    user: &User,
    project: &str,
    id: i64,
    kind: &str,
    title: &str,
    extra: &AcceptExtra,
) -> Result<String> {
    require_role(user, &[Role::Dev, Role::Admin])?;
    let mut created: Option<PathBuf> = None;
    let result = store.write(|c| {
        let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let cand = own_candidate(&tx, project, id)?;
        if tx.execute(
            "UPDATE candidate SET state = 'accepted' WHERE id = ?1 AND state = 'pending'",
            [id],
        )? == 0
        {
            return Err(HttpError::new(409, "candidate_not_pending").into());
        }
        let evidence = evidence_line(&cand.evidence);
        let body = extra.body.clone().unwrap_or_else(|| {
            let full = if evidence.is_empty() {
                cand.text.clone()
            } else {
                format!("{}\n\n{evidence}", cand.text)
            };
            full.chars().take(MAX_BODY_CHARS).collect()
        });
        let mut files: Vec<String> = extra.files.clone();
        for f in &cand.evidence.files {
            if !files.contains(f) {
                files.push(f.clone());
            }
        }
        let mut input = json!({
            "project": project, "kind": kind, "title": title, "body": body,
            "refs": { "files": files, "features": extra.features, "tickets": extra.tickets },
        });
        let known = repo_enrolled(&tx, project, &cand.repo)?;
        let o = input.as_object_mut().unwrap();
        for (k, v) in [
            ("repo", known.then(|| cand.repo.clone())),
            ("key", extra.key.clone().filter(|k| !k.is_empty())),
            ("status", extra.status.clone()),
            ("agent", extra.agent.clone()),
        ] {
            if let Some(v) = v {
                o.insert(k.into(), Value::String(v));
            }
        }
        let done = put_knowledge_in(
            &tx,
            data_dir,
            user,
            &input,
            Some(cand.session_id),
            &mut created,
        )?;
        tx.commit()?;
        Ok(done.key)
    });
    if result.is_err() {
        discard_payload(created);
    }
    result
}

/// Marks a pending candidate of `project` rejected; nothing else is created. Role: dev or admin.
pub fn reject_candidate(store: &Store, user: &User, project: &str, id: i64) -> Result<()> {
    require_role(user, &[Role::Dev, Role::Admin])?;
    store.write(|c| {
        own_candidate(c, project, id)?;
        if c.execute(
            "UPDATE candidate SET state = 'rejected' WHERE id = ?1 AND state = 'pending'",
            [id],
        )? == 0
        {
            return Err(HttpError::new(409, "candidate_not_pending").into());
        }
        Ok(())
    })
}
