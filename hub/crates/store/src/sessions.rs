//! Session log (src/sessions.ts): the typed records a plugin sends in batches (what the human asked, what the agent concluded,
//! commands, edits as file and line range, compactions). Every `text` and `file` passes the secret masker before it is stored;
//! records older than the window (365 days, `CTXHUB_SESSION_DAYS`) are deleted when the hub opens. Only dev and admin read or write
//! this log. Times are epoch milliseconds (`now` is injected by the tests).
use crate::auth::{HttpError, Role, User};
use crate::candidates::note_reversal;
use crate::queries::common::find_project;
use crate::queries::history::{iso_of, log_tool, parse_date_ms};
use crate::session_mask::mask_session_text_keep;
use crate::Store;
use anyhow::Result;
use rusqlite::{params, Connection, TransactionBehavior};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicI64, Ordering};

pub const DEFAULT_SESSION_DAYS: f64 = 365.0;
/// Most records one request may carry; the plugin sends batches of at most this many.
pub const MAX_BATCH_RECORDS: usize = 200;
/// A stored `text` is cut here (the plugin cuts at 2000 characters; this only guards the table).
const MAX_TEXT_CHARS: usize = 8000;
/// Masking looks at no more than this many characters (its rules are not linear on adversarial text in the JS engine); the rest is
/// not kept anyway.
const MASK_WINDOW_CHARS: usize = 16_384;
/// Raw characters at the end of a cut window that are never stored: a secret cut at the window edge may not match there.
const MASK_EDGE_CHARS: usize = 512;
const PURGE_EVERY_MS: i64 = 60 * 60 * 1000;
const DAY_MS: f64 = 86_400_000.0;

const KINDS: [&str; 5] = ["user", "conclusion", "command", "edit", "compaction"];
const LABELS: [&str; 4] = ["human", "agent", "tool", "repo-note"];

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

/// The retention window in days: `CTXHUB_SESSION_DAYS` when it is a positive number, else 365.
pub fn session_days() -> f64 {
    std::env::var("CTXHUB_SESSION_DAYS")
        .ok()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|n| n.is_finite() && *n > 0.0)
        .unwrap_or(DEFAULT_SESSION_DAYS)
}

pub fn can_read_sessions(user: &User) -> bool {
    matches!(user.role, Role::Dev | Role::Admin)
}

fn denied(user: &User) -> anyhow::Error {
    HttpError::new(403, format!("role {} không được phép", user.role)).into()
}

/// Deletes records the hub received more than `days` ago and the sessions left empty; returns how many records went. Server time
/// decides, never the `at` a client wrote (a record dated in the future would never expire).
pub fn purge_expired(c: &mut Connection, now: i64, days: f64) -> Result<usize> {
    let cutoff = iso_of(now - (days * DAY_MS) as i64);
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute("DELETE FROM session_record_fts WHERE rowid IN (SELECT id FROM session_record WHERE received_at < ?1)", [&cutoff])?;
    let removed = tx.execute(
        "DELETE FROM session_record WHERE received_at < ?1",
        [&cutoff],
    )?;
    tx.execute("DELETE FROM session WHERE last_at < ?1 AND NOT EXISTS (SELECT 1 FROM session_record r WHERE r.session_id = session.id)", [&cutoff])?;
    // Candidates not accepted are session-derived text too; an accepted one became knowledge and stays.
    tx.execute(
        "DELETE FROM candidate WHERE state IN ('pending','rejected') AND created_at < ?1",
        [&cutoff],
    )?;
    tx.commit()?;
    Ok(removed)
}

/// `purge_expired` at most once an hour per store (`clock` is the store's); every session read and the server timer call it, so an
/// idle hub still forgets.
pub fn purge_if_due(c: &mut Connection, clock: &AtomicI64, now: i64) -> Result<()> {
    if now - clock.load(Ordering::Relaxed) < PURGE_EVERY_MS {
        return Ok(());
    }
    clock.store(now, Ordering::Relaxed);
    purge_expired(c, now, session_days())?;
    Ok(())
}

/// `purge_if_due` for a store: the server's read paths that do not otherwise write call it so an idle hub still forgets.
pub fn purge_store_if_due(store: &Store, now: i64) -> Result<()> {
    store.write(|c| purge_if_due(c, &store.last_purge, now))
}

/// `f` on a read connection, after the hourly purge when that is due. A read of the session log must not queue behind a long write
/// (an ingest holds the writer for seconds): only the purge, once an hour, takes the writer.
pub fn read_purging<T>(
    store: &Store,
    now: i64,
    f: impl FnOnce(&Connection) -> Result<T>,
) -> Result<T> {
    if now - store.last_purge.load(Ordering::Relaxed) >= PURGE_EVERY_MS {
        purge_store_if_due(store, now)?;
    }
    store.read(f)
}

/// What `Store::open` does for the session log: records past the retention window go.
pub(crate) fn on_open(c: &mut Connection) -> Result<()> {
    purge_expired(c, now_ms(), session_days())?;
    Ok(())
}

/// Masks the first window of `s`, then cuts to `max` characters; a cut that lands inside a marker goes before the marker. When `s` is
/// longer than the window, the output holds nothing from raw positions >= window - 512. Why this is safe: every raw character
/// emitted lies before that edge, and all rules ran on the whole window, so any secret that starts before the edge was seen with at
/// least 512 following characters (more than any rule needs to recognise it) and is a marker; a secret that starts at or after the
/// edge is dropped whole. Masking first and cutting the masked text would not do this, because markers shrink text and pull the cut
/// window edge into the stored part.
fn mask_and_cut(s: &str, max: usize) -> String {
    let window_end = s
        .char_indices()
        .nth(MASK_WINDOW_CHARS)
        .map_or(s.len(), |(i, _)| i);
    let window = &s[..window_end];
    let longer = window_end < s.len();
    let keep = if longer {
        window
            .char_indices()
            .nth(MASK_WINDOW_CHARS - MASK_EDGE_CHARS)
            .map_or(window.len(), |(i, _)| i)
    } else {
        window.len()
    };
    let masked = mask_session_text_keep(window, keep);
    if masked.chars().count() <= max {
        return masked;
    }
    let cut_end = masked
        .char_indices()
        .nth(max)
        .map_or(masked.len(), |(i, _)| i);
    let cut = &masked[..cut_end];
    match (cut.rfind("[ctxhub:"), cut.rfind(']')) {
        (Some(open), close) if close.is_none_or(|c| open > c) => cut[..open].to_string(),
        _ => cut.to_string(),
    }
}

fn str_field(v: &Value, name: &str) -> Result<String> {
    match v.get(name) {
        Some(Value::String(s)) if !s.is_empty() => Ok(s.clone()),
        _ => Err(HttpError::new(422, format!("missing_field:{name}")).into()),
    }
}

fn int_of(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| {
        v.as_f64()
            .filter(|f| f.fract() == 0.0 && f.abs() < 9e15)
            .map(|f| f as i64)
    })
}

fn opt_int(r: &Value, name: &str) -> Result<Option<i64>> {
    match r.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => int_of(v)
            .map(Some)
            .ok_or_else(|| HttpError::new(422, format!("invalid_field:{name}")).into()),
    }
}

fn bad(name: &str) -> anyhow::Error {
    HttpError::new(422, format!("invalid_field:{name}")).into()
}

struct Clean {
    seq: i64,
    epoch: String,
    kind: String,
    label: String,
    at: String,
    text: Option<String>,
    file: Option<String>,
    line: Option<i64>,
    end_line: Option<i64>,
    exit_code: Option<i64>,
}

fn clean_or_throw(r: &Value) -> Result<Clean> {
    let Value::Object(o) = r else {
        return Err(bad("records"));
    };
    let seq = o
        .get("seq")
        .and_then(int_of)
        .filter(|s| *s >= 1)
        .ok_or_else(|| bad("seq"))?;
    let kind = o
        .get("kind")
        .and_then(Value::as_str)
        .filter(|k| KINDS.contains(k))
        .ok_or_else(|| bad("kind"))?;
    let label = o
        .get("label")
        .and_then(Value::as_str)
        .filter(|k| LABELS.contains(k))
        .ok_or_else(|| bad("label"))?;
    let at = o
        .get("at")
        .and_then(Value::as_str)
        .and_then(parse_date_ms)
        .ok_or_else(|| bad("at"))?;
    let string_or_absent = |name: &str| match o.get(name) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(mask_and_cut(s, MAX_TEXT_CHARS))),
        Some(_) => Err(bad(name)),
    };
    let text = string_or_absent("text")?;
    let file = string_or_absent("file")?;
    let epoch = match o.get("epoch") {
        None => String::new(),
        Some(Value::String(e)) if e.encode_utf16().count() <= 64 => e.clone(),
        Some(_) => return Err(bad("epoch")),
    };
    Ok(Clean {
        seq,
        epoch,
        kind: kind.into(),
        label: label.into(),
        at: iso_of(at),
        text,
        file,
        line: opt_int(r, "line")?,
        end_line: opt_int(r, "end_line")?,
        exit_code: opt_int(r, "exit_code")?,
    })
}

/// One validated, masked row of a batch; None when the record itself is malformed (the rest of the batch still counts).
fn clean_record(r: &Value) -> Option<Clean> {
    clean_or_throw(r).ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Ingested {
    pub stored: usize,
    pub duplicates: usize,
    pub rejected: usize,
}

/// Stores a batch for one agent session. `body` is the JSON of a `RecordsBody` (agent, session, project, repo, branch, head,
/// records). A record whose `seq` is already stored is skipped, so a resend changes nothing. The tool log gets the counts and sizes
/// of the batch, never its text.
pub fn ingest_records(store: &Store, user: &User, body: &Value, now: i64) -> Result<Ingested> {
    if !can_read_sessions(user) {
        return Err(denied(user));
    }
    let agent = str_field(body, "agent")?;
    let session = str_field(body, "session")?;
    let repo = str_field(body, "repo")?;
    let project_slug = str_field(body, "project")?;
    store.write(|c| {
        let project = find_project(c, &project_slug)?.ok_or_else(|| HttpError::new(404, "project_not_found"))?;
        let Some(Value::Array(records)) = body.get("records").filter(|r| r.as_array().is_some_and(|a| !a.is_empty())) else {
            return Err(HttpError::new(422, "missing_field:records").into());
        };
        if records.len() > MAX_BATCH_RECORDS {
            return Err(bad("records"));
        }
        let cleaned: Vec<Option<Clean>> = records.iter().map(clean_record).collect();
        let rows: Vec<&Clean> = cleaned.iter().flatten().collect();
        let rejected = cleaned.len() - rows.len();
        let received = iso_of(now);
        purge_if_due(c, &store.last_purge, now)?; // a long-running hub does not wait for a restart to forget
        let bytes = serde_json::to_string(records)?.len();
        if rows.is_empty() {
            log_tool(c, user.id, "session_records", &json!({ "records": cleaned.len(), "bytes": bytes, "rejected": rejected }), 0)?;
            return Ok(Ingested { stored: 0, duplicates: 0, rejected });
        }
        let branch = body.get("branch").and_then(Value::as_str).unwrap_or("");
        let head = body.get("head").and_then(Value::as_str).unwrap_or("");
        let first = rows.iter().map(|r| r.at.as_str()).min().unwrap_or("");

        let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
        // last_at is server time: it decides when an empty session goes
        tx.execute(
            "INSERT INTO session(agent_session, agent, project_id, repo, branch, head, started_at, last_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(agent, agent_session, repo) DO UPDATE SET branch = excluded.branch, head = excluded.head,
               started_at = MIN(started_at, excluded.started_at), last_at = excluded.last_at",
            params![session, agent, project.id, repo, branch, head, first, received],
        )?;
        let id: i64 = tx.query_row("SELECT id FROM session WHERE agent = ?1 AND agent_session = ?2 AND repo = ?3", params![agent, session, repo], |r| r.get(0))?;
        let mut stored = 0;
        for r in &rows {
            let changed = tx.execute(
                "INSERT OR IGNORE INTO session_record(session_id, seq, epoch, kind, label, text, file, line, end_line, exit_code, at, received_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![id, r.seq, r.epoch, r.kind, r.label, r.text, r.file, r.line, r.end_line, r.exit_code, r.at, received],
            )?;
            if changed == 0 {
                continue;
            }
            stored += 1;
            let record_id = tx.last_insert_rowid();
            if let Some(text) = r.text.as_deref().filter(|t| !t.is_empty()) {
                tx.execute("INSERT INTO session_record_fts(rowid, text) VALUES (?1, ?2)", params![record_id, text])?;
                // A stored (masked) sentence of the human or the agent that undoes an approach becomes a candidate; a resent record
                // never gets here.
                if r.kind == "user" || r.kind == "conclusion" {
                    note_reversal(&tx, project.id, &repo, id, record_id, text, &received)?;
                }
            }
        }
        tx.commit()?;
        let out = Ingested { stored, duplicates: rows.len() - stored, rejected };
        log_tool(c, user.id, "session_records", &json!({ "records": cleaned.len(), "bytes": bytes, "rejected": rejected }), stored as i64)?;
        Ok(out)
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionView {
    pub id: i64,
    pub agent: String,
    pub agent_session: String,
    pub repo: String,
    pub branch: String,
    pub head: String,
    pub started_at: String,
    pub last_at: String,
    pub records: Vec<Value>,
}

/// A stored session with its records in `seq` order (at most `limit`, from `from` on); None when there is none.
pub fn get_session(
    store: &Store,
    user: &User,
    id: i64,
    from: i64,
    limit: i64,
    now: i64,
) -> Result<Option<SessionView>> {
    if !can_read_sessions(user) {
        return Err(denied(user));
    }
    read_purging(store, now, |c| {
        let head: Option<(String, String, String, String, String, String, String)> = {
            let mut q = c.prepare("SELECT agent, agent_session, repo, branch, head, started_at, last_at FROM session WHERE id = ?1")?;
            let mut rows = q.query_map([id], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })?;
            rows.next().transpose()?
        };
        let Some((agent, agent_session, repo, branch, head, started_at, last_at)) = head else {
            return Ok(None);
        };
        let mut q = c.prepare(
            "SELECT seq, epoch, kind, label, text, file, line, end_line, exit_code, at FROM session_record WHERE session_id = ?1 AND seq > ?2 ORDER BY id LIMIT ?3",
        )?;
        let records = q
            .query_map(params![id, from, limit], |r| {
                Ok(json!({
                    "seq": r.get::<_, i64>(0)?, "epoch": r.get::<_, String>(1)?, "kind": r.get::<_, String>(2)?, "label": r.get::<_, String>(3)?,
                    "text": r.get::<_, Option<String>>(4)?, "file": r.get::<_, Option<String>>(5)?, "line": r.get::<_, Option<i64>>(6)?,
                    "end_line": r.get::<_, Option<i64>>(7)?, "exit_code": r.get::<_, Option<i64>>(8)?, "at": r.get::<_, String>(9)?,
                }))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Some(SessionView {
            id,
            agent,
            agent_session,
            repo,
            branch,
            head,
            started_at,
            last_at,
            records,
        }))
    })
}
