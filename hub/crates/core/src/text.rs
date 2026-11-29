//! Identifier splitting and Vietnamese folding; mirrors src/text.ts.
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || is_combining_mark(c)
}

/// Words of an identifier, lower-case: `AddPrescription` -> add, prescription; `_` and `-` separate too.
pub fn split_identifier(s: &str) -> Vec<String> {
    // ASCII is its own NFC form: skip the normalisation pass (the hot path of an ingest).
    let nfc: String = if s.is_ascii() {
        s.to_string()
    } else {
        s.nfc().collect()
    };
    let mut words = vec![];
    for part in nfc
        .split(|c: char| !is_word_char(c))
        .filter(|p| !p.is_empty())
    {
        let chars: Vec<char> = part.chars().collect();
        let mut start = 0;
        for i in 1..chars.len() {
            let (a, b) = (chars[i - 1], chars[i]);
            let after_lower = a.is_lowercase() && b.is_uppercase();
            let acronym_end = (a.is_alphanumeric())
                && b.is_uppercase()
                && chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            if after_lower || acronym_end {
                words.push(chars[start..i].iter().collect::<String>().to_lowercase());
                start = i;
            }
        }
        words.push(chars[start..].iter().collect::<String>().to_lowercase());
    }
    words
}

/// Lower-case without Vietnamese diacritics (đ included).
pub fn fold_text(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    s.nfd()
        .filter(|c| !is_combining_mark(*c))
        .map(|c| if c == 'đ' || c == 'Đ' { 'd' } else { c })
        .collect::<String>()
        .to_lowercase()
}

/// An FTS5 MATCH expression for a free-text query: every word folded, quoted and joined by OR.
/// `None` when the query holds no word.
pub fn fts_terms(query: &str) -> Option<String> {
    let mut words: Vec<String> = vec![];
    for w in split_identifier(query)
        .iter()
        .map(|w| fold_text(w))
        .filter(|w| !w.is_empty())
    {
        if !words.contains(&w) {
            words.push(w);
        }
    }
    (!words.is_empty()).then(|| {
        words
            .iter()
            .map(|w| format!("\"{w}\""))
            .collect::<Vec<_>>()
            .join(" OR ")
    })
}
