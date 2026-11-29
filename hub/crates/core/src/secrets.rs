//! Secret scanning and redaction; same rules, same order as engine/secrets.ts.
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretHit {
    pub line: usize,
    pub rule: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redacted {
    pub text: String,
    pub count: usize,
}

pub struct Rule {
    pub name: &'static str,
    pub re: Regex,
    /// A match counts only when this returns true.
    pub accept: Option<fn(&str) -> bool>,
}

/// C# literal keywords assigned as defaults (`CancellationToken cancellationToken = default`), not secrets.
const LITERAL_KEYWORDS: [&str; 6] = [
    "default",
    "null",
    "true",
    "false",
    "string.Empty",
    "String.Empty",
];

/// Rust regex has no look-ahead: a keyword counts only when no identifier character follows it.
fn starts_with_literal_keyword(value: &str) -> bool {
    LITERAL_KEYWORDS.iter().any(|k| {
        value.strip_prefix(k).is_some_and(|rest| {
            !rest
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    })
}

/// Documented exception of `password_assign`: the assigned value is a C# literal keyword.
fn not_literal_assignment(m: &str) -> bool {
    static ASSIGNED_VALUE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"[=:]\s*["']?(.*)$"#).unwrap());
    let value = ASSIGNED_VALUE
        .captures(m)
        .and_then(|c| c.get(1))
        .map_or("", |g| g.as_str());
    !starts_with_literal_keyword(value)
}

/// The rules of the code-index scan, in order; the session masker of the store reuses them as they are.
pub static RULES: LazyLock<Vec<Rule>> = LazyLock::new(|| {
    let rule = |name, re: &str, accept| Rule {
        name,
        re: Regex::new(re).unwrap(),
        accept,
    };
    vec![
        rule("aws_key", r"AKIA[0-9A-Z]{16}", None),
        rule("private_key", r"-----BEGIN [A-Z ]*PRIVATE KEY-----", None),
        rule(
            "password_assign",
            r#"(?i)(password|passwd|pwd|secret|token|api[_-]?key)\s*[=:]\s*["']?[^\s"']{8,}"#,
            Some(not_literal_assignment),
        ),
        rule(
            "connection_string",
            r"(Server|Data Source|Host)=.*;.*(Password|Pwd)=",
            None,
        ),
        rule("bearer", r"Bearer [A-Za-z0-9\-_\.]{20,}", None),
    ]
});

/// Lines mentioning these are documentation samples, not secrets.
static IGNORE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)example|placeholder|xxx").unwrap());

fn has_hit(line: &str, rule: &Rule) -> bool {
    match rule.accept {
        None => rule.re.is_match(line),
        Some(accept) => rule.re.find_iter(line).any(|m| accept(m.as_str())),
    }
}

/// One hit per (line, rule); `line` is 1-based within `text`. Never returns the matched text.
pub fn scan_secrets(text: &str) -> Vec<SecretHit> {
    let mut hits = vec![];
    for (i, raw) in text.split('\n').enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if IGNORE.is_match(line) {
            continue;
        }
        for rule in RULES.iter().filter(|r| has_hit(line, r)) {
            hits.push(SecretHit {
                line: i + 1,
                rule: rule.name.to_string(),
            });
        }
    }
    hits
}

pub struct RedactedLines {
    pub text: String,
    /// One entry per redacted line (the first rule on it).
    pub hits: Vec<SecretHit>,
}

/// Replaces every line with a hit by `marker(rule)`, keeping the line count and any `\r`.
pub fn redact_lines(text: &str, marker: impl Fn(&str) -> String) -> RedactedLines {
    let mut hits: Vec<SecretHit> = vec![];
    for h in scan_secrets(text) {
        if hits.last().is_none_or(|p| p.line != h.line) {
            hits.push(h);
        }
    }
    if hits.is_empty() {
        return RedactedLines {
            text: text.to_string(),
            hits,
        };
    }
    let mut lines: Vec<String> = text.split('\n').map(String::from).collect();
    for h in &hits {
        let cr = if lines[h.line - 1].ends_with('\r') {
            "\r"
        } else {
            ""
        };
        lines[h.line - 1] = format!("{}{cr}", marker(&h.rule));
    }
    RedactedLines {
        text: lines.join("\n"),
        hits,
    }
}

/// Redacts with the standard marker `[ctxhub: redacted <rule>]`; `count` is the number of redacted lines.
pub fn redact(text: &str) -> Redacted {
    let out = redact_lines(text, |rule| format!("[ctxhub: redacted {rule}]"));
    Redacted {
        text: out.text,
        count: out.hits.len(),
    }
}

pub fn contains_secret(text: &str) -> bool {
    !scan_secrets(text).is_empty()
}
