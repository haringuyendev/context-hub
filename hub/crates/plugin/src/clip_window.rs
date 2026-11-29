//! plugin/core/clip-window.ts: cut an over-long text down to a window around the first place where the query matches, "…" marking what is
//! gone. Positions count UTF-16 units, as the TS does.
use regex::Regex;
use std::sync::LazyLock;

/// The terms of a query: the query as a whole and its words.
pub fn query_terms(q: &str) -> Vec<String> {
    static WORDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}_]+").unwrap());
    let raw = q.trim();
    let mut out: Vec<String> = if raw.is_empty() {
        vec![]
    } else {
        vec![raw.to_string()]
    };
    out.extend(WORDS.find_iter(q).map(|m| m.as_str().to_string()));
    out
}

fn find16(hay: &[u16], needle: &[u16]) -> Option<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Index (in UTF-16 units) of the earliest case-insensitive occurrence of any term.
fn first_match(text: &str, terms: &[String]) -> Option<usize> {
    let low: Vec<u16> = text.to_lowercase().encode_utf16().collect();
    terms
        .iter()
        .filter_map(|t| find16(&low, &t.to_lowercase().encode_utf16().collect::<Vec<u16>>()))
        .min()
}

/// `text` cut to the longest window (starting at `room` units, shrinking by a tenth) that `fits`. The window starts a little before the
/// first match; with no match it is the head. Any omitted side gets "…". Empty when nothing fits.
pub fn clip_around(text: &str, q: &str, room: i64, fits: impl Fn(&str) -> bool) -> String {
    let hit = first_match(text, &query_terms(q));
    let units: Vec<u16> = text.encode_utf16().collect();
    let total = units.len() as i64;
    let mut len = total.min(room.max(0));
    while len > 0 {
        let start = match hit {
            None => 0,
            Some(h) => (h as i64 - len / 4).min(total - len).max(0),
        };
        let end = start + len;
        let out = format!(
            "{}{}{}",
            if start > 0 { "…" } else { "" },
            String::from_utf16_lossy(&units[start as usize..end as usize]),
            if end < total { "…" } else { "" }
        );
        if fits(&out) {
            return out;
        }
        len = (len as f64 * 0.9).floor() as i64 - i64::from(len < 10);
    }
    String::new()
}
