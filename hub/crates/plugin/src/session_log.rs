//! The session record log (plugin/core/session-log.ts). Task 21 ports the rest (typed records, the pending file, the queue and its
//! flush); this holds what Task 20's modules already lean on: the source labels of a frame, the epoch of a journal and the tail read of a
//! transcript.
use std::io::{Read, Seek, SeekFrom};

/// Who said a line: the label every line of an injected block carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceLabel {
    Human,
    Agent,
    Tool,
    RepoNote,
}

/// A short random id for one journal.
pub fn new_epoch() -> String {
    let mut b = [0u8; 8];
    let _ = getrandom::fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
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
        let Ok(entry) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let role = entry.pointer("/message/role").or_else(|| entry.get("type")).and_then(|r| r.as_str());
        let content = entry.pointer("/message/content");
        if role == Some("user") {
            let is_prompt = match content {
                Some(serde_json::Value::String(_)) => true,
                Some(serde_json::Value::Array(a)) => a.iter().any(|b| b.get("type").and_then(|t| t.as_str()) == Some("text")),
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
            Some(serde_json::Value::Array(a)) => a.iter().filter(|b| b.get("type").and_then(|t| t.as_str()) == Some("text")).filter_map(|b| b.get("text")?.as_str()).collect::<Vec<_>>().join("\n"),
            _ => String::new(),
        };
        if !text.trim().is_empty() {
            return Some(text);
        }
    }
    None
}
