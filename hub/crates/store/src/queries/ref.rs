//! A short string standing for a source, and the citation shown beside a hit (src/ref.ts).
use super::common::{Source, SourceKind};
use crate::auth::HttpError;
use serde::Serialize;
use serde_json::Value;

fn letter(k: SourceKind) -> char {
    match k {
        SourceKind::Code => 'c',
        SourceKind::Doc => 'd',
        SourceKind::Note => 'n',
        SourceKind::Commit => 'm',
        SourceKind::Knowledge => 'k',
    }
}

fn kind_of(c: char) -> Option<SourceKind> {
    Some(match c {
        'c' => SourceKind::Code,
        'd' => SourceKind::Doc,
        'n' => SourceKind::Note,
        'm' => SourceKind::Commit,
        'k' => SourceKind::Knowledge,
        _ => return None,
    })
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub(crate) fn base64url_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |a, (i, b)| a | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..=chunk.len() {
            out.push(B64[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// Lenient like Node's `Buffer.from(s, "base64url")`: trailing bits are dropped; a character outside the alphabet is the caller's check.
pub(crate) fn base64url_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for ch in s.bytes() {
        let v = B64.iter().position(|b| *b == ch)? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// `<kind letter>.<submission_id>.<line or 0>.<file as base64url>`. The file slot holds whatever `get_source` looks the item
/// up by, so a knowledge source carries its key there and a commit source its hash. Repo, branch, commit and end_line are
/// not carried: `get_source` reads the first three from the submission.
pub fn encode_ref(s: &Source) -> String {
    format!("{}.{}.{}.{}", letter(s.kind), s.submission_id, s.line.unwrap_or(0), base64url_encode(s.file.as_bytes()))
}

fn invalid() -> HttpError {
    HttpError::new(422, "invalid_field:ref")
}

/// Inverse of `encode_ref`; anything that is not a ref is `invalid_field:ref`.
pub fn decode_ref(r: &str) -> Result<Source, HttpError> {
    let parts: Vec<&str> = r.split('.').collect();
    let [k, sid, line, file] = parts[..] else { return Err(invalid()) };
    let mut kc = k.chars();
    let (Some(kind), None) = (kc.next().and_then(kind_of), kc.next()) else { return Err(invalid()) };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let safe = |s: &str| digits(s).then(|| s.parse::<i64>().ok().filter(|n| *n < (1i64 << 53))).flatten();
    let (Some(submission_id), Some(line)) = (safe(sid), safe(line)) else { return Err(invalid()) };
    let bytes = base64url_decode(file).ok_or_else(invalid)?;
    let file = String::from_utf8_lossy(&bytes).into_owned();
    if file.is_empty() {
        return Err(invalid());
    }
    Ok(Source { submission_id, repo: None, branch: None, commit: None, file, line: (line > 0).then_some(line), end_line: None, kind })
}

/// A human-readable place for a source, shown beside a hit.
pub fn at_of(s: &Source) -> String {
    let repo = s.repo.as_deref().unwrap_or("");
    match s.kind {
        SourceKind::Code => format!("{repo}@{}:{}:{}", s.commit.as_deref().unwrap_or("").chars().take(7).collect::<String>(), s.file, s.line.unwrap_or(0)),
        SourceKind::Doc => match s.line {
            None => s.file.clone(),
            Some(l) => format!("{}#{l}", s.file),
        },
        SourceKind::Note => format!("note:{repo}"),
        SourceKind::Commit => format!("{repo}@{}", s.file.chars().take(7).collect::<String>()),
        SourceKind::Knowledge => format!("knowledge:{}", s.file),
    }
}

/// An item with its `source` object swapped for the short `ref` (read with hub_get) and the citation `at`; the two come last.
pub fn with_ref<T: Serialize>(item: &T) -> Value {
    let mut v = serde_json::to_value(item).unwrap_or(Value::Null);
    if let Value::Object(m) = &mut v {
        if let Some(src) = m.remove("source") {
            if let Ok(s) = serde_json::from_value::<Source>(src) {
                m.insert("ref".into(), Value::String(encode_ref(&s)));
                m.insert("at".into(), Value::String(at_of(&s)));
            }
        }
    }
    v
}
