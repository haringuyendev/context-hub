//! The journal of one session (plugin/core/journal.ts): what the session touched, hinted and noted, kept in a file per session under the
//! workdir, and the outbox of work notes the hub has not taken yet. Hooks are separate short processes, so every write is atomic and a
//! read-modify-write runs under a lock file that is never waited for longer than ~200 ms.
//!
//! `update_journal` merges the pending-record files into the journal and queues the records staged by the change (session_log.rs);
//! `outbox_flush` sends the notes and then the queued records inside the same two seconds.
use crate::hub_client::{hub, Method};
use crate::repo::{git, write_atomic, RepoContext};
use crate::session_log::{commit_staged, flush_records, merge_pending, new_epoch, StagedBatch};
use crate::types::WorkNoteInput;
use ctxhub_core::config::make_workdir;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Journal {
    pub session_id: String,
    pub started_at: String,
    pub start_head: String,
    #[serde(default)]
    pub start_dirty: Vec<String>,
    #[serde(default)]
    pub edited: Vec<String>,
    #[serde(default)]
    pub injected: Vec<String>,
    #[serde(default)]
    pub file_hinted: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_note_at: Option<String>,
    #[serde(default)]
    pub noted_files: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noted_head: Option<String>,
    /// Typed session records (session-log.ts), newest last; absent in a journal written before this field existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub records: Option<Vec<Value>>,
    /// How many records this session has produced so far.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_seq: Option<u64>,
    /// A random id made with the journal, so the hub tells the records of a restarted journal from the old ones by epoch + seq.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epoch: Option<String>,
    /// Records refused by the pending-file caps of session-log.ts since the journal began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub records_dropped: Option<u64>,
    /// The session runs in a folder the hub does not know (`crate::local`). The first update under the enrolled repo ends that, see
    /// `settle_local`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local: bool,
    /// Files edited while `local`: for hub_resume only, never in a note.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_edited: Vec<String>,
    /// Records a change staged in this process (`stage_records`); queued for sending once the journal that holds their seq is saved.
    #[serde(skip)]
    pub staged: Vec<StagedBatch>,
    /// Fields of a newer journal that this build does not know are kept, not dropped.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Only `[A-Za-z0-9_-]`, at most 100 characters, so a session id can never leave its directory. (A character outside the BMP counts
/// twice, as JavaScript's UTF-16 string does.)
pub fn safe_session_id(id: &str) -> String {
    let mut out = String::new();
    for c in id.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            out.push(c);
        } else {
            out.extend(std::iter::repeat_n('_', c.len_utf16()));
        }
    }
    out.truncate(100);
    out
}

fn journal_file(ctx: &RepoContext, session_id: &str) -> PathBuf {
    ctx.workdir
        .join("sessions")
        .join(format!("{}.json", safe_session_id(session_id)))
}

fn outbox_dir(ctx: &RepoContext) -> PathBuf {
    ctx.workdir.join("outbox")
}

pub(crate) fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

pub(crate) fn rand_base36(n: usize) -> String {
    let mut b = vec![0u8; n];
    let _ = getrandom::fill(&mut b);
    b.iter()
        .map(|x| char::from_digit((*x % 36) as u32, 36).unwrap_or('0'))
        .collect()
}

pub fn journal_exists(ctx: &RepoContext, session_id: &str) -> bool {
    journal_file(ctx, session_id).is_file()
}

pub fn load_journal(ctx: &RepoContext, session_id: &str) -> Option<Journal> {
    serde_json::from_str(&std::fs::read_to_string(journal_file(ctx, session_id)).ok()?).ok()
}

/// Never panics: every hook calls it and none may fail.
pub fn save_journal(ctx: &RepoContext, j: &Journal) -> bool {
    match serde_json::to_string(j) {
        Ok(text) => write_atomic(&journal_file(ctx, &j.session_id), &text).is_ok(), // a lost journal write must not break a hook
        Err(_) => false,
    }
}

/// Plain repo-relative paths git reports as modified or untracked right now (NUL-separated, so no quoting).
pub fn dirty_files(root: &Path) -> Vec<String> {
    let Some(out) = git(root, &["status", "--porcelain", "-z", "-uall"]).filter(|o| !o.is_empty())
    else {
        return vec![];
    };
    let records: Vec<&str> = out.split('\0').collect();
    let mut paths = vec![];
    let mut i = 0;
    while i < records.len() {
        let rec = records[i];
        if rec.chars().count() >= 4 {
            let b = rec.as_bytes();
            paths.push(rec.chars().skip(3).collect());
            if matches!(b[0], b'R' | b'C') || matches!(b[1], b'R' | b'C') {
                i += 1; // the original path is its own record
            }
        }
        i += 1;
    }
    paths
}

/// The commit and the dirty files a session's work is measured from.
fn git_base(ctx: &RepoContext) -> (String, Vec<String>) {
    if !ctx.git {
        return (ctx.head.clone(), vec![]);
    }
    let head = if ctx.head.is_empty() {
        git(&ctx.root, &["rev-parse", "HEAD"])
            .map(|h| h.trim().to_string())
            .unwrap_or_default()
    } else {
        ctx.head.clone()
    };
    (head, dirty_files(&ctx.root))
}

/// The one step from a folder the hub did not know to an enrolled repo. What the session did before stays on this machine: its records are
/// in the journal but in no queue, its edits count for no note, and its later work is measured from the repo as it is now.
fn settle_local(j: &mut Journal, base: (String, Vec<String>)) {
    j.staged.clear(); // the records merged just now were appended before this step
    j.local = false;
    j.local_edited.append(&mut j.edited);
    (j.start_head, j.start_dirty) = base;
}

/// The journal as an enrolled repo may read it for the hub: a local one is settled first, and not returned when that fails.
pub fn enrolled_journal(ctx: &RepoContext, session_id: &str) -> Option<Journal> {
    let j = load_journal(ctx, session_id)?;
    if j.local && !ctx.is_local() {
        return update_journal(ctx, session_id, |_| {});
    }
    Some(j)
}

/// Reloads the journal, applies a small change and writes it back, all synchronously: no network wait sits between the read and the write,
/// and a concurrent hook's entries are kept, not overwritten. Hooks are separate processes, so the read-modify-write runs under a lock
/// file (see `with_lock`); when the lock cannot be taken within ~200 ms the change is skipped, never waited for.
pub fn update_journal(
    ctx: &RepoContext,
    session_id: &str,
    change: impl FnOnce(&mut Journal),
) -> Option<Journal> {
    let _ = make_workdir(&ctx.workdir);
    let lock = PathBuf::from(format!("{}.lock", journal_file(ctx, session_id).display()));
    let settles = |j: &Journal| j.local && !ctx.is_local();
    // git runs before the lock is taken: other hooks wait for it only ~200 ms
    let base = load_journal(ctx, session_id)
        .filter(settles)
        .map(|_| git_base(ctx));
    with_lock(&lock, || {
        let mut j = load_journal(ctx, session_id)?;
        let finish_merge = merge_pending(ctx, &mut j); // records hooks appended without the lock join the journal here
        if settles(&j) {
            settle_local(&mut j, base.unwrap_or_else(|| git_base(ctx)));
        }
        change(&mut j);
        if save_journal(ctx, &j) {
            // the appended files go, and the records are queued, only once the journal that holds their seq is saved
            if let Some(finish) = finish_merge {
                finish();
            }
            commit_staged(ctx, &mut j);
        }
        Some(j)
    })
}

const LOCK_WAIT: Duration = Duration::from_millis(200);
const LOCK_STALE: Duration = Duration::from_millis(2000);

/// Runs `f` while holding an exclusive lock file (cross-process: hooks are separate processes). The file holds a random token and only its
/// owner removes it. Waits up to ~200 ms; a lock older than 2 s is taken over by renaming it away (the rename is the claim, so two waiters
/// cannot both win). Any failure to create the lock other than "it exists" (read-only folder, disk full, no handles) ends at once. When the
/// lock cannot be taken in time `f` is skipped and None returned: a hook never blocks.
pub fn with_lock<T>(lock: &Path, f: impl FnOnce() -> Option<T>) -> Option<T> {
    let end = Instant::now() + LOCK_WAIT;
    let token = format!("{}.{}.{}", std::process::id(), rand_base36(8), now_ms());
    std::fs::create_dir_all(lock.parent()?).ok()?;
    loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(lock)
        {
            Ok(mut fd) => {
                let _ = fd.write_all(token.as_bytes());
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return None, // nothing here will get better within the wait
        }
        reap_stale(lock);
        if Instant::now() >= end {
            return None;
        }
        std::thread::sleep(Duration::from_millis(
            2 + u64::from(rand_base36(1).as_bytes()[0] % 6),
        ));
    }
    let out = f();
    if std::fs::read_to_string(lock).is_ok_and(|t| t == token) {
        let _ = std::fs::remove_file(lock);
    }
    out
}

/// Removes `lock` when it is older than the stale limit; the winner of the rename is the only one who removes it.
fn reap_stale(lock: &Path) {
    let age = |p: &Path| {
        std::fs::metadata(p)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
    };
    if age(lock).is_none_or(|a| a <= LOCK_STALE) {
        return;
    }
    let aside = PathBuf::from(format!(
        "{}.stale.{}.{}",
        lock.display(),
        std::process::id(),
        rand_base36(6)
    ));
    if std::fs::rename(lock, &aside).is_err() {
        return; // gone, or another waiter won the rename
    }
    if age(&aside).is_some_and(|a| a <= LOCK_STALE) {
        // it was a fresh lock taken over just now: put it back if the place is free
        let _ = std::fs::hard_link(&aside, lock);
    }
    let _ = std::fs::remove_file(&aside);
}

/// The session's journal; an existing one is returned untouched (a resumed session or a hook that runs twice), except that it follows the
/// folder: local while the hub does not know it, settled once it does.
pub fn start_journal(ctx: &RepoContext, session_id: &str) -> Journal {
    if let Some(existing) = load_journal(ctx, session_id) {
        if existing.local == ctx.is_local() {
            return existing;
        }
        return update_journal(ctx, session_id, |j| j.local = ctx.is_local()).unwrap_or(existing);
    }
    let _ = make_workdir(&ctx.workdir);
    let j = Journal {
        session_id: session_id.to_string(),
        started_at: now_iso(),
        start_head: ctx.head.clone(),
        epoch: Some(new_epoch()),
        local: ctx.is_local(),
        start_dirty: if ctx.git {
            dirty_files(&ctx.root)
        } else {
            vec![]
        },
        ..Default::default()
    };
    if let Some(raced) = load_journal(ctx, session_id) {
        return raced; // another hook may have created it while git status ran
    }
    save_journal(ctx, &j);
    j
}

pub fn outbox_add(ctx: &RepoContext, note: &WorkNoteInput) {
    if ctx.is_local() {
        return;
    }
    // a lost note must not break a hook
    if let Ok(text) = serde_json::to_string(note) {
        let _ = write_atomic(
            &outbox_dir(ctx).join(format!("{}-{}.json", now_ms(), rand_base36(6))),
            &text,
        );
    }
}

/// Sends the queued notes; returns how many the hub accepted. Failures stay queued. A hook has two seconds at most, across all of them.
/// The queued session records go in the same two seconds.
pub fn outbox_flush(ctx: &RepoContext) -> usize {
    let started = Instant::now();
    let sent = flush_notes(ctx, started);
    flush_records(ctx, started + Duration::from_millis(2000));
    sent
}

fn flush_notes(ctx: &RepoContext, started: Instant) -> usize {
    let Ok(dir) = std::fs::read_dir(outbox_dir(ctx)) else {
        return 0;
    };
    let mut names: Vec<String> = dir
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".json"))
        .collect();
    names.sort();
    let mut sent = 0;
    for name in names {
        let left = 2000u64.saturating_sub(started.elapsed().as_millis() as u64);
        if left == 0 {
            break;
        }
        let file = outbox_dir(ctx).join(&name);
        let Some(note) = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        else {
            continue;
        };
        if hub(Method::Post, "/api/note", Some(&note), left).is_none() {
            continue;
        }
        let _ = std::fs::remove_file(&file); // already sent
        sent += 1;
    }
    sent
}
