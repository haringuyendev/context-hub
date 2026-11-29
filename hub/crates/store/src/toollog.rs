//! `tool_log` keeps sizes, not content: rewrites old rows (from before the size-only logging) into that shape.
use crate::Store;
use anyhow::Result;
use serde_json::{Map, Value};

/// Payload arguments logged as their size only, for every tool: free text (queries included) and files, never the content.
pub const PAYLOAD_ARGS: [&str; 10] = [
    "content",
    "index_gz_base64",
    "text",
    "summary",
    "note",
    "q",
    "query",
    "error_line",
    "message",
    "discovery_graph_json",
];
/// Object arguments logged as their size only (the knowledge item of `hub_submit`, the sections of `hub_note`).
pub const PAYLOAD_OBJECT_ARGS: [&str; 2] = ["knowledge", "sections"];

fn size_only(bytes: usize) -> Value {
    let mut m = Map::new();
    m.insert("bytes".into(), Value::from(bytes));
    Value::Object(m)
}

fn is_size_only(v: &Value) -> bool {
    matches!(v, Value::Object(m) if m.len() == 1 && m.get("bytes").is_some_and(Value::is_number))
}

/// Tool arguments as they are logged: the payload ones replaced by `{"bytes": n}`, the rest (mode, project, repo...) kept.
pub fn logged_args(args: &Map<String, Value>) -> Map<String, Value> {
    let mut out = args.clone();
    for key in PAYLOAD_ARGS.iter().chain(PAYLOAD_OBJECT_ARGS.iter()) {
        let bytes = match out.get(*key) {
            Some(Value::String(s)) => s.len(),
            Some(v @ (Value::Object(_) | Value::Array(_))) => v.to_string().len(),
            _ => continue, // numbers, booleans, null and absent keys stay as they are
        };
        out.insert((*key).to_string(), size_only(bytes));
    }
    out
}

/// The size-only `args_json` for one stored value, or None when it already is in the current shape.
pub fn scrub_args_json(raw: &str) -> Option<String> {
    let marker = || Some(size_only(raw.len()).to_string());
    let Ok(Value::Object(args)) = serde_json::from_str::<Value>(raw) else {
        return marker();
    };
    let mut pending = Map::new();
    for key in PAYLOAD_OBJECT_ARGS.iter().chain(PAYLOAD_ARGS.iter()) {
        if let Some(v) = args.get(*key) {
            if !is_size_only(v) {
                pending.insert((*key).to_string(), v.clone());
            }
        }
    }
    let mut next = args.clone();
    next.extend(logged_args(&pending));
    if next == args {
        return None;
    }
    // same text as before means the same shape (key order is kept by preserve_order)
    Some(Value::Object(next).to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrubCounts {
    pub examined: usize,
    pub rewritten: usize,
}

/// Rewrites every old row in one transaction; with `dry_run` only counts. Returns counts, never content.
pub fn scrub_tool_log(store: &Store, dry_run: bool) -> Result<ScrubCounts> {
    store.write(|c| {
        let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let rows: Vec<(i64, Option<String>)> = {
            let mut st = tx.prepare("SELECT id, args_json FROM tool_log")?;
            let v = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            v
        };
        let mut rewritten = 0;
        for (id, args) in &rows {
            let Some(next) = args.as_deref().and_then(scrub_args_json) else {
                continue;
            };
            rewritten += 1;
            if !dry_run {
                tx.execute(
                    "UPDATE tool_log SET args_json = ?1 WHERE id = ?2",
                    rusqlite::params![next, id],
                )?;
            }
        }
        tx.commit()?;
        Ok(ScrubCounts {
            examined: rows.len(),
            rewritten,
        })
    })
}
