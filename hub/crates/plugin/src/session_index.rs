//! Which repos a session has touched, kept beside the hub config (<config dir>/sessions/<session_id>.json, owner-only); plugin/core/
//! session-index.ts. Holds roots and timestamps only. unknown: roots the hub did not know, with when that was last asked.
use crate::journal::{rand_base36, safe_session_id};
use ctxhub_core::config::config_dir;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Entry {
    #[serde(default)]
    touched_at: String,
    #[serde(default)]
    state_shown: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    state_tried_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SessionIndex {
    #[serde(default)]
    roots: BTreeMap<String, Entry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unknown: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    handoff_shown: Option<BTreeMap<String, bool>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    compactions: Option<u64>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// How long a root the hub did not know stays unasked: a repo enrolled meanwhile is picked up after this.
const UNKNOWN_RETRY_MS: i64 = 10 * 60 * 1000;
/// How long after a state fetch that failed the next one may be tried: a hub that keeps failing costs a call a minute, not one per touch.
const STATE_RETRY_MS: i64 = 60 * 1000;

fn index_file(session_id: &str) -> PathBuf {
    config_dir()
        .join("sessions")
        .join(format!("{}.json", safe_session_id(session_id)))
}

fn load(session_id: &str) -> SessionIndex {
    // none yet, or unreadable: start empty
    std::fs::read_to_string(index_file(session_id))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn iso(now: chrono::DateTime<chrono::Utc>) -> String {
    now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn parse_ms(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|t| t.timestamp_millis())
}

/// Reloads the index, applies a small change and writes it back atomically, all synchronously (no wait between the read and the write),
/// as update_journal does. Never fails: a lost write must not break a hook.
fn update<T>(session_id: &str, change: impl FnOnce(&mut SessionIndex) -> T) -> T {
    let mut ix = load(session_id);
    let out = change(&mut ix);
    let _ = (|| -> std::io::Result<()> {
        let file = index_file(session_id);
        let dir = file.parent().unwrap().to_path_buf();
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        let tmp = PathBuf::from(format!(
            "{}.{}.{}.tmp",
            file.display(),
            std::process::id(),
            rand_base36(6)
        ));
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(serde_json::to_string(&ix)?.as_bytes())?;
        drop(f);
        std::fs::rename(&tmp, &file).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
    })();
    out
}

/// Records a touch of root; true when the session had not touched it before.
pub fn touch_repo(session_id: &str, root: &str, now: chrono::DateTime<chrono::Utc>) -> bool {
    update(session_id, |ix| {
        let entry = ix.roots.get(root).cloned();
        let first = entry.is_none();
        let e = entry.unwrap_or_default();
        ix.roots.insert(
            root.to_string(),
            Entry {
                touched_at: iso(now),
                state_shown: e.state_shown,
                state_tried_at: e.state_tried_at,
            },
        );
        if let Some(u) = ix.unknown.as_mut() {
            u.remove(root);
        }
        first
    })
}

/// The roots the session touched, the most recent first.
pub fn session_roots(session_id: &str) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = load(session_id)
        .roots
        .into_iter()
        .map(|(root, e)| (root, e.touched_at))
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v
}

/// Whether the state block of root is due (not shown yet, no try in the last minute); when it is, the try is recorded in the same write,
/// so two hooks at once do not both fetch it.
pub fn claim_state_attempt(
    session_id: &str,
    root: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> bool {
    let due = |ix: &SessionIndex| match ix.roots.get(root) {
        Some(e) if !e.state_shown => e
            .state_tried_at
            .as_deref()
            .and_then(parse_ms)
            .is_none_or(|t| now.timestamp_millis() - t >= STATE_RETRY_MS),
        _ => false,
    };
    if !due(&load(session_id)) {
        return false; // the usual case: one read, no write
    }
    update(session_id, |ix| {
        if !due(ix) {
            return false;
        }
        if let Some(e) = ix.roots.get_mut(root) {
            e.state_tried_at = Some(iso(now));
        }
        true
    })
}

pub fn mark_state_shown(session_id: &str, root: &str) {
    update(session_id, |ix| {
        if let Some(e) = ix.roots.get_mut(root) {
            e.state_shown = true;
        }
    });
}

/// Whether the hub was asked about root in this session a short while ago and did not know it.
pub fn recently_unknown(session_id: &str, root: &str, now: chrono::DateTime<chrono::Utc>) -> bool {
    load(session_id)
        .unknown
        .and_then(|u| u.get(root).and_then(|t| parse_ms(t)))
        .is_some_and(|at| now.timestamp_millis() - at < UNKNOWN_RETRY_MS)
}

pub fn mark_unknown(session_id: &str, root: &str, now: chrono::DateTime<chrono::Utc>) {
    update(session_id, |ix| {
        ix.unknown
            .get_or_insert_with(BTreeMap::new)
            .insert(root.to_string(), iso(now));
    });
}

/// Which handoff packets this session was already shown, by kind: previous (the last session at session start) and compact:<n> (its own
/// packet after its n-th compaction). Kept beside the roots, per session.
pub fn handoff_shown(session_id: &str, kind: &str) -> bool {
    load(session_id)
        .handoff_shown
        .is_some_and(|m| m.get(kind) == Some(&true))
}

pub fn mark_handoff_shown(session_id: &str, kind: &str) {
    update(session_id, |ix| {
        ix.handoff_shown
            .get_or_insert_with(BTreeMap::new)
            .insert(kind.to_string(), true);
    });
}

/// Counts one more compaction of the session and returns its number; a hub that was down at one compaction does not make the next one the
/// same.
pub fn next_compaction(session_id: &str) -> u64 {
    update(session_id, |ix| {
        let n = ix.compactions.unwrap_or(0) + 1;
        ix.compactions = Some(n);
        n
    })
}
