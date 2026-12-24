//! The session record log (plugin/core/session-log.ts): typed records of what a session said and did, kept in the journal (newest 300),
//! appended by hooks without a lock as one file per batch under <workdir>/sessions, merged into the journal under its lock, queued in
//! <workdir>/session-outbox.jsonl and sent to the hub in batches. Nothing here prints, and a log line carries counts only, never text.
use crate::hub_client::{HubClient, Method};
use crate::journal::{
    load_journal, now_iso, rand_base36, safe_session_id, update_journal, with_lock, Journal,
};
use crate::local::session_context;
use crate::repo::RepoContext;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Who said a line: the label every line of an injected block carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceLabel {
    Human,
    Agent,
    Tool,
    RepoNote,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RecordKind {
    User,
    Conclusion,
    Command,
    Edit,
    Compaction,
}

impl RecordKind {
    fn label(self) -> SourceLabel {
        match self {
            RecordKind::User => SourceLabel::Human,
            RecordKind::Conclusion | RecordKind::Compaction => SourceLabel::Agent,
            RecordKind::Command | RecordKind::Edit => SourceLabel::Tool,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRecord {
    pub kind: RecordKind,
    pub label: SourceLabel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    pub at: String,
}

/// What a hook saw, before it becomes a record (the `Partial<SessionRecord>` of the TS `toRecord`).
#[derive(Debug, Clone, Default)]
pub struct RawRecord {
    pub label: Option<SourceLabel>,
    pub text: Option<String>,
    pub file: Option<String>,
    pub line: Option<i64>,
    pub end_line: Option<i64>,
    pub exit_code: Option<i64>,
    pub at: Option<String>,
}

impl RawRecord {
    pub fn text(text: &str) -> RawRecord {
        RawRecord {
            text: Some(text.to_string()),
            ..Default::default()
        }
    }
}

/// CTXHUB_SESSION_LOG=0 turns the session log off: no records are written or sent, no handoff packet is asked for (the bench sets it so a
/// run neither fills the real log nor reads an earlier run).
pub fn session_log_enabled() -> bool {
    std::env::var("CTXHUB_SESSION_LOG")
        .map(|v| v != "0")
        .unwrap_or(true)
}

pub const MAX_RECORD_CHARS: usize = 2000;
pub const CUT_MARKER: &str = "…[cắt]";
/// The journal keeps the newest records only, so a very long session cannot make every hook rewrite a huge file.
pub const MAX_RECORDS_PER_JOURNAL: usize = 300;
/// ...and their text at about 256 KB in all; the oldest go first.
pub const MAX_RECORD_BYTES: usize = 256 * 1024;
/// A session whose records nobody merges (no later prompt, edit or stop) takes no more than this on disk.
const MAX_PENDING_BYTES: usize = 512 * 1024;
/// ...and no more than this many pending batch files, so the one readdir every append does stays short.
pub const MAX_PENDING_FILES: usize = 500;
/// The queue file is cut from the front (oldest first) past this size.
pub const MAX_QUEUE_BYTES: usize = 1024 * 1024;
/// Records per request.
pub const BATCH_RECORDS: usize = 200;
/// Bytes of records per request, so 200 long records do not make one huge body.
const BATCH_BYTES: usize = 1024 * 1024;
const ABANDONED_TMP: Duration = Duration::from_secs(60);

/// .env*, *.pem, *.key, *.pfx, id_rsa*, id_ed25519*, id_ecdsa* (by file name, whatever the folder).
fn sensitive_name(name: &str) -> bool {
    static KEY: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)^\.env|\.(pem|key|pfx)$|^id_(rsa|ed25519|ecdsa)").unwrap()
    });
    KEY.is_match(name)
}

pub fn is_sensitive_path(path: &str) -> bool {
    sensitive_name(path.rsplit(['/', '\\']).next().unwrap_or(""))
}

/// A shell command that names such a file anywhere (reads it, copies it, prints it).
pub fn is_sensitive_command(command: &str) -> bool {
    command
        .split(|c: char| c.is_whitespace() || "'\"<>|;&()=,\u{60}{}\\".contains(c))
        .any(|t| !t.is_empty() && is_sensitive_path(t))
}

fn positive(n: Option<i64>) -> Option<i64> {
    n.filter(|n| *n > 0)
}

/// `text` cut at MAX_RECORD_CHARS UTF-16 units (as the JS string length counts them) and marked; a surrogate pair is never split.
pub fn cut(text: &str) -> String {
    if text.encode_utf16().count() <= MAX_RECORD_CHARS {
        return text.to_string();
    }
    let mut out = String::new();
    let mut units = 0;
    for c in text.chars() {
        units += c.len_utf16();
        if units > MAX_RECORD_CHARS {
            break;
        }
        out.push(c);
    }
    out.push_str(CUT_MARKER);
    out
}

/// A typed record from what a hook saw. Text is cut at MAX_RECORD_CHARS and marked; an edit carries only the file and line range, never
/// content. None when there is nothing to record, or when the file (or a command naming such a file) is sensitive.
pub fn to_record(kind: RecordKind, raw: RawRecord) -> Option<SessionRecord> {
    let mut rec = SessionRecord {
        kind,
        label: raw.label.unwrap_or_else(|| kind.label()),
        text: None,
        file: None,
        line: None,
        end_line: None,
        exit_code: None,
        at: raw.at.clone().unwrap_or_else(now_iso),
    };
    if kind == RecordKind::Edit {
        let file = raw
            .file
            .filter(|f| !f.is_empty() && !is_sensitive_path(f))?;
        rec.file = Some(file);
        if let Some(line) = positive(raw.line) {
            rec.line = Some(line);
            rec.end_line = positive(raw.end_line).filter(|e| *e >= line);
        }
        return Some(rec);
    }
    let text = raw.text.as_deref().map(str::trim).unwrap_or("");
    if text.is_empty() {
        return None;
    }
    if kind == RecordKind::Command {
        if is_sensitive_command(text) {
            return None;
        }
        rec.exit_code = raw.exit_code;
    }
    rec.text = Some(cut(text));
    Some(rec)
}

/// A short random id for one journal.
pub fn new_epoch() -> String {
    let mut b = [0u8; 8];
    let _ = getrandom::fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Records a change staged inside `update_journal`; they join the send queue once the journal that holds their seq is saved.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StagedBatch {
    epoch: String,
    base: u64,
    recs: Vec<SessionRecord>,
}

fn text_bytes(v: &Value) -> usize {
    v.get("text").and_then(Value::as_str).map_or(0, str::len)
}

/// Puts recs in the journal's list (newest MAX_RECORDS_PER_JOURNAL, about MAX_RECORD_BYTES of text) and hands out their seq; returns the
/// first seq - 1 and the epoch.
fn place(j: &mut Journal, recs: &[SessionRecord]) -> (u64, String) {
    let base = j
        .next_seq
        .unwrap_or_else(|| j.records.as_ref().map_or(0, |r| r.len() as u64));
    j.next_seq = Some(base + recs.len() as u64);
    let epoch = j.epoch.get_or_insert_with(new_epoch).clone(); // a journal written before epochs existed
    let mut all = j.records.take().unwrap_or_default();
    all.extend(recs.iter().filter_map(|r| serde_json::to_value(r).ok()));
    if all.len() > MAX_RECORDS_PER_JOURNAL {
        all.drain(..all.len() - MAX_RECORDS_PER_JOURNAL);
    }
    let mut bytes: usize = all.iter().map(text_bytes).sum();
    let mut drop = 0;
    while bytes > MAX_RECORD_BYTES && drop + 1 < all.len() {
        bytes -= text_bytes(&all[drop]);
        drop += 1;
    }
    all.drain(..drop);
    j.records = Some(all);
    (base, epoch)
}

/// Adds recs to a journal in place. With ctx the records also join the send queue at once (the caller holds the journal lock).
pub fn push_records(j: &mut Journal, recs: Vec<SessionRecord>, ctx: Option<&RepoContext>) {
    if recs.is_empty() {
        return;
    }
    let (base, epoch) = place(j, &recs);
    if let Some(ctx) = ctx {
        enqueue_records(ctx, &j.session_id, &epoch, base, &recs);
    }
}

/// As `push_records` for a hook that changes the journal inside `update_journal`: the records join the send queue only once the journal that
/// holds their seq is saved (`commit_staged`). A save that fails then leaves nothing queued under a seq that the next update would hand to
/// a different record.
pub fn stage_records(j: &mut Journal, recs: Vec<SessionRecord>) {
    if recs.is_empty() || !session_log_enabled() {
        return;
    }
    let (base, epoch) = place(j, &recs);
    j.staged.push(StagedBatch { epoch, base, recs });
}

/// Queues what `stage_records` staged; call after a successful save, under the journal lock.
pub fn commit_staged(ctx: &RepoContext, j: &mut Journal) {
    if !session_log_enabled() {
        return;
    }
    for it in std::mem::take(&mut j.staged) {
        enqueue_records(ctx, &j.session_id, &it.epoch, it.base, &it.recs);
    }
}

fn sessions_dir(ctx: &RepoContext) -> PathBuf {
    ctx.workdir.join("sessions")
}

/// One file per appended batch: <id>.rec.<ms13>-<pid>-<n>-<rand>-s<bytes>.jsonl, written as .tmp and renamed when complete.
fn rec_prefix(session_id: &str) -> String {
    format!("{}.rec.", safe_session_id(session_id))
}

/// Files of builds before one-file-per-batch: <id>.records.jsonl and its .merging asides. Read once, then removed.
fn is_legacy(id: &str, name: &str) -> bool {
    name == format!("{id}.records.jsonl")
        || (name.starts_with(&format!("{id}.records.jsonl.")) && name.ends_with(".merging"))
}

/// Records refused by either cap: one "<count>\n" line per refused batch, appended (O_APPEND, no lock); the merge adds them to records_dropped.
fn dropped_file(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.dropped"))
}

/// The batch's byte size, carried in its file name (-s<bytes>); 0 for a name from before sizes were in it.
fn size_of_name(name: &str) -> usize {
    name.strip_suffix(".jsonl")
        .and_then(|n| n.rsplit_once("-s"))
        .and_then(|(_, n)| n.parse().ok())
        .unwrap_or(0)
}

static APPEND_COUNT: AtomicUsize = AtomicUsize::new(0);

fn dir_names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|d| {
            d.filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Adds records for the session: each call writes its batch to a brand-new file (.tmp, then renamed to .jsonl so it appears complete), so
/// no file is ever written by two processes and no merge can read one half-way. No lock, so parallel hooks never wait on each other. The
/// records join the journal (and get their seq) at the next locked update, see `merge_pending`. Nothing happens for a session with no
/// journal yet, or past the pending size cap; a failed write is skipped: a lost record must not break a hook. Never panics. Returns the
/// file written.
pub fn append_records(
    ctx: &RepoContext,
    session_id: &str,
    recs: Vec<SessionRecord>,
) -> Option<PathBuf> {
    if recs.is_empty() || !session_log_enabled() {
        return None;
    }
    let dir = sessions_dir(ctx);
    let id = safe_session_id(session_id);
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let stem = format!(
        "{id}.rec.{now_ms:013}-{}-{:06}-{}",
        std::process::id(),
        APPEND_COUNT.fetch_add(1, Ordering::Relaxed),
        rand_base36(5)
    );
    if !dir.join(format!("{id}.json")).exists() {
        return None;
    }
    // Both caps from one readdir and the names alone, never a stat per file: each batch file carries its byte size in its name, so the
    // pending size is a sum over names.
    let body: String = recs
        .iter()
        .filter_map(|r| serde_json::to_string(r).ok())
        .map(|l| l + "\n")
        .collect();
    let prefix = rec_prefix(&id);
    let (mut count, mut pending) = (0usize, 0usize);
    for n in dir_names(&dir)
        .iter()
        .filter(|n| n.starts_with(&prefix) && n.ends_with(".jsonl"))
    {
        count += 1;
        pending += size_of_name(n);
    }
    if count >= MAX_PENDING_FILES || pending > MAX_PENDING_BYTES {
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dropped_file(&dir, &id))
        {
            let _ = writeln!(f, "{}", recs.len()); // the count is best effort
        }
        return None;
    }
    let tmp = dir.join(format!("{stem}.tmp"));
    std::fs::write(&tmp, &body).ok()?;
    let file = dir.join(format!("{stem}-s{}.jsonl", body.len()));
    std::fs::rename(&tmp, &file).ok()?;
    Some(file)
}

/// Moves the session's appended records into `j` and returns the step that finishes the move, or None when nothing is pending. Call it only
/// under the journal lock (`update_journal` does), then save `j`, and call the returned function only if the save worked: it removes
/// exactly the files that were read (a file that appeared meanwhile waits for the next merge). A failed save leaves them and next_seq
/// unsaved, so the retry hands the same seq to the same records.
///
/// seq is assigned here, under the lock, not at append time: one serialised assigner keeps it increasing per epoch, where a counter file
/// would need a lock of its own. Files are read in name order (time, then process, then call), legacy files first. A .tmp file is a batch
/// still being written and is left alone, unless it is over a minute old (abandoned).
pub fn merge_pending(ctx: &RepoContext, j: &mut Journal) -> Option<Box<dyn FnOnce()>> {
    if !session_log_enabled() {
        return None;
    }
    let dir = sessions_dir(ctx);
    let id = safe_session_id(&j.session_id);
    let mut names = dir_names(&dir);
    let prefix = rec_prefix(&id);
    for n in names
        .iter()
        .filter(|n| n.starts_with(&prefix) && n.ends_with(".tmp"))
    {
        let old = std::fs::metadata(dir.join(n))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|a| a > ABANDONED_TMP);
        if old {
            let _ = std::fs::remove_file(dir.join(n));
        }
    }
    let mut legacy: Vec<String> = names
        .iter()
        .filter(|n| is_legacy(&id, n))
        .cloned()
        .collect();
    legacy.sort();
    let mut recs_files: Vec<String> = names
        .iter()
        .filter(|n| n.starts_with(&prefix) && n.ends_with(".jsonl"))
        .cloned()
        .collect();
    recs_files.sort();
    let files: Vec<String> = legacy.into_iter().chain(recs_files).collect();
    // Dropped-record counts: the live file is renamed aside under the lock and read; an aside left by a failed save is read first and the
    // live file waits, so no count is read twice or lost.
    let drop_aside = format!("{id}.dropped.merging");
    if !names.contains(&drop_aside)
        && names.contains(&format!("{id}.dropped"))
        && std::fs::rename(dropped_file(&dir, &id), dir.join(&drop_aside)).is_ok()
    {
        names.push(drop_aside.clone());
    }
    let mut dropped = 0u64;
    if names.contains(&drop_aside) {
        if let Ok(text) = std::fs::read_to_string(dir.join(&drop_aside)) {
            dropped = text
                .split('\n')
                .filter_map(|l| l.parse::<u64>().ok())
                .filter(|n| *n > 0)
                .sum();
        }
        if dropped > 0 {
            j.records_dropped = Some(j.records_dropped.unwrap_or(0) + dropped);
        }
    }
    let aside: Vec<String> = if names.contains(&drop_aside) {
        vec![drop_aside]
    } else {
        vec![]
    };
    if files.is_empty() && aside.is_empty() {
        return None;
    }
    let mut recs: Vec<SessionRecord> = vec![];
    for name in &files {
        let raw = std::fs::read_to_string(dir.join(name)).unwrap_or_default(); // unreadable: nothing to merge from it
        for line in raw.split('\n').filter(|l| !l.is_empty()) {
            if let Ok(r) = serde_json::from_str::<SessionRecord>(line) {
                recs.push(r); // a half-written line is skipped
            }
        }
    }
    stage_records(j, recs);
    let all: Vec<PathBuf> = files.iter().chain(&aside).map(|n| dir.join(n)).collect();
    Some(Box::new(move || {
        for f in all {
            let _ = std::fs::remove_file(f);
        }
    }))
}

/// Merges every session's pending records into its journal; for the flush, which must see them all. Those of a journal that is still local
/// are merged as local, so they reach no queue.
fn merge_all_pending(ctx: &RepoContext) {
    static NAME: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^([A-Za-z0-9_-]+)\.(?:rec\.[^.]+\.jsonl|dropped(?:\.merging)?|records\.jsonl(?:\..+\.merging)?)$").unwrap()
    });
    let mut ids: Vec<String> = vec![];
    for n in dir_names(&sessions_dir(ctx)) {
        if let Some(c) = NAME.captures(&n) {
            if !ids.contains(&c[1].to_string()) {
                ids.push(c[1].to_string());
            }
        }
    }
    let as_local = RepoContext {
        cfg: Default::default(),
        ..ctx.clone()
    };
    for id in ids {
        let local = load_journal(ctx, &id).is_some_and(|j| j.local);
        update_journal(if local { &as_local } else { ctx }, &id, |_| {});
    }
}

/// Records for the enrolled repo that holds cwd, else for the session's local folder, appended to the journal the session already has
/// there. Cheap by design, it runs on every shell command: the folder comes from files alone (no git, no hub call), and a session without
/// a journal gets nothing.
pub fn record_at_cwd(cwd: &str, session_id: &str, recs: Vec<SessionRecord>) {
    if recs.is_empty() || cwd.is_empty() {
        return;
    }
    if let Some(ctx) = session_context(Path::new(cwd), session_id) {
        append_records(&ctx, session_id, recs);
    }
}

/// The last non-empty paragraph of text.
pub fn last_paragraph(text: &str) -> String {
    static BLANK: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\n\s*\n").unwrap());
    BLANK
        .split(text)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .last()
        .unwrap_or("")
        .to_string()
}

// ---- sending: a queue file beside the journals, flushed with the work-note outbox ----

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Queued {
    session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    epoch: Option<String>,
    seq: u64,
    #[serde(default)]
    agent: String,
    #[serde(default)]
    project: String,
    #[serde(default)]
    repo: String,
    #[serde(default)]
    branch: String,
    #[serde(default)]
    head: String,
    rec: Value,
}

fn queue_file(ctx: &RepoContext) -> PathBuf {
    ctx.workdir.join("session-outbox.jsonl")
}

static AGENT: Mutex<Option<String>> = Mutex::new(None);

/// Sets the agent whose hook this process is (the TS reads --agent <id> from argv); without it records carry Claude Code, like the stop hook.
pub fn set_agent(id: &str) {
    *AGENT.lock().unwrap_or_else(|e| e.into_inner()) = Some(id.to_string());
}

fn agent_id() -> String {
    AGENT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| "claude-code".to_string())
}

/// Appends one line per record (seq = base + 1 + index); nothing for a folder the hub does not know. Never panics.
fn enqueue_records(
    ctx: &RepoContext,
    session_id: &str,
    epoch: &str,
    base: u64,
    recs: &[SessionRecord],
) {
    if ctx.is_local() {
        return;
    }
    let agent = agent_id();
    let lines: String = recs
        .iter()
        .enumerate()
        .filter_map(|(i, rec)| {
            let q = Queued {
                session: session_id.to_string(),
                epoch: Some(epoch.to_string()),
                seq: base + 1 + i as u64,
                agent: agent.clone(),
                project: ctx.cfg.project.clone(),
                repo: ctx.cfg.repo.clone(),
                branch: ctx.branch.clone(),
                head: ctx.head.clone(),
                rec: serde_json::to_value(rec).ok()?,
            };
            serde_json::to_string(&q).ok().map(|l| l + "\n")
        })
        .collect();
    let file = queue_file(ctx);
    with_lock(&PathBuf::from(format!("{}.lock", file.display())), || {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&file)
            .ok()?;
        f.write_all(lines.as_bytes()).ok()?;
        if std::fs::metadata(&file).ok()?.len() as usize > MAX_QUEUE_BYTES {
            trim_queue(&file, ctx);
        }
        Some(())
    });
}

/// Drops the oldest lines until the file fits; written to a temp file and renamed. Call under the queue lock.
fn trim_queue(file: &Path, ctx: &RepoContext) {
    let Ok(text) = std::fs::read_to_string(file) else {
        return;
    };
    let lines: Vec<&str> = text.split('\n').filter(|l| !l.is_empty()).collect();
    let mut bytes: usize = lines.iter().map(|l| l.len() + 1).sum();
    let mut drop = 0;
    while bytes > MAX_QUEUE_BYTES && drop + 1 < lines.len() {
        bytes -= lines[drop].len() + 1;
        drop += 1;
    }
    let tmp = PathBuf::from(format!("{}.{}.tmp", file.display(), std::process::id()));
    let kept: String = lines[drop..].iter().map(|l| format!("{l}\n")).collect();
    if std::fs::write(&tmp, kept).is_ok() && std::fs::rename(&tmp, file).is_ok() && drop > 0 {
        log_send(
            ctx,
            &format!(
                "outbox over its size limit, {drop} oldest records dropped, {} kept",
                lines.len() - drop
            ),
        );
    }
}

fn read_queue(file: &Path) -> Vec<Queued> {
    let Ok(raw) = std::fs::read_to_string(file) else {
        return vec![];
    };
    raw.split('\n')
        .filter(|l| !l.is_empty())
        .filter_map(|l| serde_json::from_str::<Queued>(l).ok())
        .filter(|q| q.rec.is_object())
        .collect() // a half-written last line is skipped
}

/// What identifies a queued record: the same four parts the hub keys on.
fn entry_key(q: &Queued) -> String {
    format!(
        "{}\0{}\0{}\0{}",
        q.agent,
        q.session,
        q.epoch.as_deref().unwrap_or(""),
        q.seq
    )
}

/// Removes the sent entries, keeping everything queued since the queue was read.
fn drop_sent(file: &Path, sent: &std::collections::HashSet<String>) {
    with_lock(&PathBuf::from(format!("{}.lock", file.display())), || {
        let rest: String = read_queue(file)
            .iter()
            .filter(|q| !sent.contains(&entry_key(q)))
            .filter_map(|q| serde_json::to_string(q).ok())
            .map(|l| l + "\n")
            .collect();
        let tmp = PathBuf::from(format!("{}.{}.tmp", file.display(), std::process::id()));
        std::fs::write(&tmp, rest).ok()?;
        std::fs::rename(&tmp, file).ok()
    });
}

/// Answers that retrying cannot fix: the body is too large (413) or not a usable request (400, 422). A bad single record does not get here
/// (the hub skips it and stores the rest); auth, rate and unknown-project answers keep the batch.
fn refused(status: Option<u16>) -> bool {
    matches!(status, Some(400 | 413 | 422))
}

/// One line with counts only, never record text, in the repo's plugin log.
fn log_send(ctx: &RepoContext, message: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .append(true)
        .open(ctx.workdir.join("ctxhub.log"))
        .or_else(|_| {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(ctx.workdir.join("ctxhub.log"))
        })
    {
        let _ = writeln!(f, "[{}] session log: {message}", now_iso()); // a log line is never worth a failure
    }
}

/// Sends the queued records to the hub of the config dir; see `flush_records_with`.
pub fn flush_records(ctx: &RepoContext, deadline: Instant) -> usize {
    match HubClient::from_env() {
        Some(client) => flush_records_with(&client, ctx, deadline),
        None => {
            merge_all_pending(ctx);
            0
        }
    }
}

/// Sends the queued records to the hub in batches of at most 200 (one session per request, in seq order) and returns how many it accepted.
/// A batch the hub does not take stays queued for the next flush; the hub skips a seq it already holds, so a resend after a lost answer
/// stores nothing twice. Stops at `deadline`.
pub fn flush_records_with(client: &HubClient, ctx: &RepoContext, deadline: Instant) -> usize {
    if !session_log_enabled() {
        return 0;
    }
    let file = queue_file(ctx);
    merge_all_pending(ctx); // appended records reach the queue before it is read
    let queued = read_queue(&file);
    if queued.is_empty() {
        return 0;
    }
    let mut order: Vec<String> = vec![];
    let mut groups: HashMap<String, Vec<Queued>> = HashMap::new();
    for q in queued {
        let key = [
            q.session.as_str(),
            q.epoch.as_deref().unwrap_or(""),
            &q.agent,
            &q.project,
            &q.repo,
            &q.branch,
            &q.head,
        ]
        .join("\0");
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(q);
    }
    let mut done = std::collections::HashSet::new();
    let mut accepted = 0;
    'outer: for key in order {
        let mut items = groups.remove(&key).unwrap_or_default();
        items.sort_by_key(|q| q.seq);
        let mut at = 0;
        while at < items.len() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break 'outer;
            }
            let (mut end, mut bytes) = (at, 0usize);
            while end < items.len() {
                let n = items[end].rec.to_string().encode_utf16().count();
                if end - at >= BATCH_RECORDS || (end != at && bytes + n > BATCH_BYTES) {
                    break;
                }
                bytes += n;
                end += 1;
            }
            let batch = &items[at..end];
            let f = &batch[0];
            let records: Vec<Value> = batch
                .iter()
                .map(|q| {
                    let mut r = q.rec.clone();
                    r["seq"] = json!(q.seq);
                    r["epoch"] = json!(q.epoch.clone().unwrap_or_default());
                    r
                })
                .collect();
            let body = json!({"agent": f.agent, "session": f.session, "project": f.project, "repo": f.repo, "branch": f.branch, "head": f.head, "records": records});
            let res = client.clone().with_timeout(left).call(
                Method::Post,
                "/api/session/records",
                &[],
                Some(&body),
            );
            if let Some(b) = &res.body {
                accepted += batch.len();
                let rejected = b.get("rejected").and_then(Value::as_u64).unwrap_or(0);
                if rejected > 0 {
                    log_send(
                        ctx,
                        &format!("{rejected} of {} records refused by the hub", batch.len()),
                    );
                }
            } else if res.status.is_none() {
                break 'outer; // no answer at all: the hub is down, the rest waits for the next flush
            } else if !refused(res.status) {
                break; // hub busy or not allowing this one: keep this and the rest of the session for later
            }
            if res.body.is_none() {
                log_send(
                    ctx,
                    &format!(
                        "batch of {} records dropped, hub answered {}",
                        batch.len(),
                        res.status.unwrap_or(0)
                    ),
                );
            }
            done.extend(batch.iter().map(entry_key));
            at = end;
        }
    }
    if !done.is_empty() {
        drop_sent(&file, &done); // sent twice at worst, and the hub ignores repeats
    }
    accepted
}

/// The transcript is read from its end, this many bytes at most.
const TAIL_BYTES: u64 = 256 * 1024;

/// The last assistant answer of a Claude Code transcript (a JSONL file): the text of the last assistant entry that has any, provided no
/// user prompt comes after it (a turn that ended in a tool call has no answer).
pub fn last_assistant_text(path: &str) -> Option<String> {
    if path.is_empty() {
        return None;
    }
    let mut f = std::fs::File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    let start = size.saturating_sub(TAIL_BYTES);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf).into_owned();
    let mut lines: Vec<&str> = text.split('\n').collect();
    if start > 0 && !lines.is_empty() {
        lines.remove(0); // the first line is probably cut
    }
    for line in lines.iter().rev() {
        let Ok(entry) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let role = entry
            .pointer("/message/role")
            .or_else(|| entry.get("type"))
            .and_then(|r| r.as_str());
        let content = entry.pointer("/message/content");
        if role == Some("user") {
            let is_prompt = match content {
                Some(serde_json::Value::String(_)) => true,
                Some(serde_json::Value::Array(a)) => a
                    .iter()
                    .any(|b| b.get("type").and_then(|t| t.as_str()) == Some("text")),
                _ => false,
            };
            if is_prompt {
                return None;
            }
            continue; // a tool result
        }
        if role != Some("assistant") {
            continue;
        }
        let text = match content {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(serde_json::Value::Array(a)) => a
                .iter()
                .filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("text"))
                .filter_map(|b| b.get("text")?.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            _ => String::new(),
        };
        if !text.trim().is_empty() {
            return Some(text);
        }
    }
    None
}
