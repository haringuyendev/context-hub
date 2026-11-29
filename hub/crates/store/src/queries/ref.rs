//! A short string standing for a source, and the citation shown beside a hit (src/ref.ts).
use super::common::{Source, SourceKind};
use crate::auth::HttpError;
use base64::alphabet;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::DecodePaddingMode;
use base64::Engine;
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

/// Like Node's `Buffer.from(s, "base64url")`: no padding, trailing bits ignored.
const BASE64URL: GeneralPurpose = GeneralPurpose::new(
    &alphabet::URL_SAFE,
    GeneralPurposeConfig::new()
        .with_encode_padding(false)
        .with_decode_padding_mode(DecodePaddingMode::Indifferent)
        .with_decode_allow_trailing_bits(true),
);

pub(crate) fn base64url_encode(bytes: &[u8]) -> String {
    BASE64URL.encode(bytes)
}

pub(crate) fn base64url_decode(s: &str) -> Option<Vec<u8>> {
    BASE64URL.decode(s).ok()
}

/// `<kind letter>.<submission_id>.<line or 0>.<file as base64url>`. The file slot holds whatever `get_source` looks the item
/// up by, so a knowledge source carries its key there and a commit source its hash. Repo, branch, commit and end_line are
/// not carried: `get_source` reads the first three from the submission.
pub fn encode_ref(s: &Source) -> String {
    format!(
        "{}.{}.{}.{}",
        letter(s.kind),
        s.submission_id,
        s.line.unwrap_or(0),
        base64url_encode(s.file.as_bytes())
    )
}

fn invalid() -> HttpError {
    HttpError::new(422, "invalid_field:ref")
}

/// Inverse of `encode_ref`; anything that is not a ref is `invalid_field:ref`.
pub fn decode_ref(r: &str) -> Result<Source, HttpError> {
    let parts: Vec<&str> = r.split('.').collect();
    let [k, sid, line, file] = parts[..] else {
        return Err(invalid());
    };
    let mut kc = k.chars();
    let (Some(kind), None) = (kc.next().and_then(kind_of), kc.next()) else {
        return Err(invalid());
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let safe = |s: &str| {
        digits(s)
            .then(|| s.parse::<i64>().ok().filter(|n| *n < (1i64 << 53)))
            .flatten()
    };
    let (Some(submission_id), Some(line)) = (safe(sid), safe(line)) else {
        return Err(invalid());
    };
    let bytes = base64url_decode(file).ok_or_else(invalid)?;
    let file = String::from_utf8_lossy(&bytes).into_owned();
    if file.is_empty() {
        return Err(invalid());
    }
    Ok(Source {
        submission_id,
        repo: None,
        branch: None,
        commit: None,
        file,
        line: (line > 0).then_some(line),
        end_line: None,
        kind,
    })
}

/// A human-readable place for a source, shown beside a hit.
pub fn at_of(s: &Source) -> String {
    let repo = s.repo.as_deref().unwrap_or("");
    match s.kind {
        SourceKind::Code => format!(
            "{repo}@{}:{}:{}",
            s.commit
                .as_deref()
                .unwrap_or("")
                .chars()
                .take(7)
                .collect::<String>(),
            s.file,
            s.line.unwrap_or(0)
        ),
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
