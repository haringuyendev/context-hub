//! Masks secrets in free text before a session record is stored (src/session-mask.ts). Unlike the code-index scan it has no
//! "example" escape hatch (a real secret on a line that says "example" is still a secret), it also knows token shapes and prose
//! ("set the password to ..."), and it replaces the value rather than the whole line so the rest stays readable. The core rules
//! are reused as they are.
//!
//! Every rule looks at the original text. The spans they find are merged where they overlap and replaced once, so one rule never
//! matches inside another rule's marker and the output holds only whole, well-formed markers. The `regex` crate has no
//! look-behind: a rule that had one in the TS version checks the character before the match and, when it is refused, searches
//! again one character after the match start, which finds what the look-behind would have found.
use regex::{Regex, RegexBuilder};
use std::sync::LazyLock;

/// `groups`: replace only the first of these capture groups that matched, else the whole match.
/// `not_after`: a match counts only when the character before it is not one of these (the TS look-behind).
struct Span {
    name: &'static str,
    re: Regex,
    groups: &'static [usize],
    accept: Option<fn(&str) -> bool>,
    when: Option<fn(&str) -> bool>,
    not_after: Option<fn(char) -> bool>,
}

fn has_upper_and_lower(s: &str) -> bool {
    s.chars().any(|c| c.is_ascii_uppercase()) && s.chars().any(|c| c.is_ascii_lowercase())
}

/// A bare 40-character token: with `/` or `+`, or mixed case that is not hex. A git SHA (hex only) is not a secret.
fn looks_like_aws_secret(s: &str) -> bool {
    s.contains(['/', '+']) || (has_upper_and_lower(s) && !s.chars().all(|c| c.is_ascii_hexdigit()))
}

fn mentions_mysql(t: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?-u:\b)(?:mysql|mysqldump|mysqladmin|mariadb|mariadb-dump)(?-u:\b)")
            .unwrap()
    });
    RE.is_match(t)
}

fn alnum(c: char) -> bool {
    c.is_ascii_alphanumeric()
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn span(name: &'static str, re: &str, groups: &'static [usize]) -> Span {
    let re = RegexBuilder::new(re).size_limit(100 << 20).build().unwrap();
    Span {
        name,
        re,
        groups,
        accept: None,
        when: None,
        not_after: None,
    }
}

static SPANS: LazyLock<Vec<Span>> = LazyLock::new(|| {
    let mut v = vec![
        // a private key from its header to its footer, or to the end of the text when the footer was cut off
        span(
            "private_key",
            r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY-----.*?(?:-----END [A-Z ]*PRIVATE KEY-----|\z)",
            &[],
        ),
        // scheme://user:password@host -> only the password goes
        span(
            "url_credentials",
            r"(?i)(?-u:\b)[a-z][a-z0-9+.-]{0,31}://[^\s:/@]{1,256}:([^\s@/]{1,256})@",
            &[1],
        ),
        span("api_key", r"(?-u:\b)sk-[A-Za-z0-9_-]{16,}", &[]),
        span("github_token", r"(?-u:\b)gh[pousr]_[A-Za-z0-9]{20,}", &[]),
        span("slack_token", r"(?-u:\b)xox[abprs]-[A-Za-z0-9-]{10,}", &[]),
        span(
            "slack_webhook",
            r"hooks\.slack\.com/services/([A-Za-z0-9]+/[A-Za-z0-9]+/[A-Za-z0-9]+)",
            &[1],
        ),
        span(
            "jwt",
            r"(?-u:\b)eyJ[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}",
            &[],
        ),
        span(
            "aws_secret",
            r#"(?i)aws_?secret_?(?:access_?)?key["']?\s*[=:]\s*["']?([A-Za-z0-9/+=]{40})"#,
            &[1],
        ),
        // (the bare 40-character form has no regex: see bare_aws_secrets)
        // Azure storage and service bus connection strings
        span(
            "azure_key",
            r#"(?i)(?-u:\b)(?:AccountKey|SharedAccessKey|SharedAccessSignature)\s*=\s*([^\s;"']{8,})"#,
            &[1],
        ),
    ];
    // mysql -uroot -pS3cret, mysql -p'S3 cret': the password glued to -p (a bare -p or mkdir -p dir has none)
    let mut cli = span(
        "cli_password",
        r#"-p(?:'([^']+)'|"([^"]+)"|([^\s'"-][^\s]*))"#,
        &[1, 2, 3],
    );
    cli.when = Some(mentions_mysql);
    cli.not_after = Some(alnum);
    v.push(cli);
    // "password is X", "mật khẩu là X", "token: X", "secret to X": the word after the verb goes
    let mut prose = span(
        "password_prose",
        r#"(?i)(?:password|passwd|pwd|mật khẩu|token|secret)(?:\s+(?:is|to|là)\s+|\s*[=:]\s*)["'`]?([^\s"'`,;]{3,})"#,
        &[1],
    );
    prose.not_after = Some(word);
    v.push(prose);
    // ADO.NET connection string. The engine's rule (/(Server|Data Source|Host)=.*;.*(Password|Pwd)=/) is cubic on text such as
    // "Server=a;" repeated in the JS engine; this bounded form is linear and also takes the password value.
    v.push(span(
        "connection_string",
        r"(?:Server|Data Source|Host)=[^;\n]{0,512};[^\n]{0,1024}?(?:Password|Pwd)=[^;\n]{0,256}",
        &[],
    ));
    // the engine's other rules (password=..., bearer, AWS access key id), minus its "example" skip
    for r in ctxhub_core::secrets::RULES
        .iter()
        .filter(|r| r.name != "private_key" && r.name != "connection_string")
    {
        v.push(Span {
            name: r.name,
            re: r.re.clone(),
            groups: &[],
            accept: r.accept,
            when: None,
            not_after: None,
        });
    }
    v
});

#[derive(Clone, Copy)]
struct Found {
    start: usize,
    end: usize,
    name: &'static str,
}

fn find_all(text: &str, s: &Span, out: &mut Vec<Found>) {
    let mut pos = 0;
    while pos <= text.len() {
        let Some(caps) = s.re.captures_at(text, pos) else {
            break;
        };
        let whole = caps.get(0).unwrap();
        if let Some(bad) = s.not_after {
            if text[..whole.start()].chars().next_back().is_some_and(bad) {
                // refused by the look-behind: the next candidate starts one character later
                pos = whole.start()
                    + text[whole.start()..]
                        .chars()
                        .next()
                        .map_or(1, char::len_utf8);
                continue;
            }
        }
        pos = if whole.end() > whole.start() {
            whole.end()
        } else {
            whole.end() + 1
        };
        if s.accept.is_some_and(|f| !f(whole.as_str())) {
            continue;
        }
        let (start, end) = if s.groups.is_empty() {
            (whole.start(), whole.end())
        } else {
            match s.groups.iter().find_map(|&i| caps.get(i)) {
                Some(g) => (g.start(), g.end()),
                None => continue,
            }
        };
        if end > start {
            out.push(Found {
                start,
                end,
                name: s.name,
            });
        }
    }
}

/// A run of exactly 40 characters of [A-Za-z0-9/+] that no other character of [A-Za-z0-9/+=] touches (the TS look-behind and
/// look-ahead), when it looks like an AWS secret key.
fn bare_aws_secrets(text: &str, out: &mut Vec<Found>) {
    let b = text.as_bytes();
    let class = |c: u8| c.is_ascii_alphanumeric() || c == b'/' || c == b'+' || c == b'=';
    let mut i = 0;
    while i < b.len() {
        if !class(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && class(b[i]) {
            i += 1;
        }
        let run = &text[start..i];
        if run.len() == 40 && !run.contains('=') && looks_like_aws_secret(run) {
            out.push(Found {
                start,
                end: i,
                name: "aws_secret",
            });
        }
    }
}

/// `text` with every secret value replaced by `[ctxhub: redacted <rule>]`.
pub fn mask_session_text(text: &str) -> String {
    mask_session_text_keep(text, text.len())
}

/// Like [mask_session_text], and the output holds only what comes from `text[..keep_before]` (a byte offset on a character
/// boundary): rules still see the whole text, a span that starts before `keep_before` becomes its marker, and nothing of `text`
/// at or after `keep_before` is emitted.
pub fn mask_session_text_keep(text: &str, keep_before: usize) -> String {
    let mut found: Vec<Found> = Vec::new();
    for s in SPANS.iter() {
        if s.when.is_some_and(|w| !w(text)) {
            continue;
        }
        find_all(text, s, &mut found);
    }
    bare_aws_secrets(text, &mut found);
    if found.is_empty() {
        return text[..keep_before.min(text.len())].to_string();
    }
    found.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
    let (mut out, mut pos, mut i) = (String::new(), 0usize, 0usize);
    while i < found.len() {
        let Found { start, name, .. } = found[i];
        if start >= keep_before {
            break;
        }
        let mut end = found[i].end;
        i += 1;
        while i < found.len() && found[i].start < end {
            end = end.max(found[i].end); // overlapping spans become one
            i += 1;
        }
        out.push_str(&text[pos..start]);
        out.push_str(&format!("[ctxhub: redacted {name}]"));
        pos = end;
    }
    let tail_end = pos.max(keep_before.min(text.len()));
    out.push_str(&text[pos..tail_end]);
    out
}
