//! Provider contracts (every route) and consumer contracts (HTTP calls whose URL is built from constants) of
//! one repo. Port of engine/graph/contracts.ts.

use crate::frameworks::{is_cs_path, Repo};
use crate::resolve::ParsedFiles;
use crate::route_path::{all_caps, fre, line_at, normalize};
use ctxhub_core::format::{GContract, GRoute, GSymbol};
use fancy_regex::Regex;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

// A bare `fetch(` or window/globalThis/self.fetch; any other receiver (cache.fetch) is not HTTP. No look-behind:
// one would run the whole pattern in the backtracking VM, which took minutes on a 500 KB file; the char before a bare
// `fetch` is matched instead, and the call starts at the `fetch` group. Both call patterns use the `regex` crate:
// fancy_regex took over 5 s on the same 500 KB file for a pattern with no fancy feature.
static TS_CALL: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"(?:(?:^|[^\w$.])(fetch)|\b(?:window|globalThis|self)\s*\.\s*(fetch)|\baxios\s*\.\s*(get|post|put|patch|delete|head))\s*(?:<[^>(]*>)?\s*\(",
    )
    .unwrap()
});
static CS_CALL: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"\.\s*(Get|Post|Put|Patch|Delete)(?:String|FromJson|AsJson|ByteArray|Stream)?Async\s*(?:<[^>(]*>)?\s*\(",
    )
    .unwrap()
});
static TS_CONST: LazyLock<Regex> = LazyLock::new(|| {
    fre(
        r#"\bconst\s+([A-Za-z_$][\w$]*)\s*(?::\s*string\s*)?=\s*(["`])((?:\\.|(?!\2)[^\\])*)\2\s*(?:as\s+const\s*)?[;\n]"#,
    )
});
static CS_CONST: LazyLock<Regex> = LazyLock::new(|| {
    fre(
        r#"\b(?:const|static\s+readonly)\s+string\s+([A-Za-z_]\w*)\s*=\s*(\$?@?"(?:[^"\\]|\\.)*")\s*;"#,
    )
});
static CS_LITERAL: LazyLock<Regex> = LazyLock::new(|| fre(r#"^([$@]*)"((?:[^"\\]|\\.)*)"$"#));
static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| fre(r"\$?\{([^{}]*)\}"));
static DOTTED: LazyLock<Regex> =
    LazyLock::new(|| fre(r"^[A-Za-z_$][\w$]*(?:\s*\.\s*[A-Za-z_$][\w$]*)*$"));
static ENV_DOT: LazyLock<Regex> = LazyLock::new(|| fre(r"^(?:process|import)\."));
static ENV_WORD: LazyLock<Regex> = LazyLock::new(|| fre(r"^(?:process|import)\b"));
static PARENS: LazyLock<Regex> = LazyLock::new(|| fre(r"^\(\s*|\s*\)$"));
static OPERAND_LITERAL: LazyLock<Regex> =
    LazyLock::new(|| fre(r#"(?s)^([$@]*)(["'`])((?:\\.|(?!\2)[^\\])*)\2$"#));
static SCHEME_HOST: LazyLock<Regex> = LazyLock::new(|| fre(r"(?i)^[a-z][a-z0-9+.-]*://[^/?#]*"));
static QUERY: LazyLock<Regex> = LazyLock::new(|| fre(r"[?#].*$"));
static PATH_CHAR: LazyLock<Regex> = LazyLock::new(|| fre(r"[A-Za-z0-9{}_-]"));
static ONLY_PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| fre(r"^\s*\{\}\s*$"));
static METHOD_LITERAL: LazyLock<Regex> =
    LazyLock::new(|| fre(r#"[{,]\s*method\s*:\s*(["'`])(\w+)\1"#));
static METHOD_KEY: LazyLock<Regex> = LazyLock::new(|| fre(r"[{,]\s*method\s*[:,}]"));

fn is_match(re: &Regex, text: &str) -> bool {
    re.is_match(text).unwrap_or(false)
}

/// The text with // and block comments blanked out (strings kept, newlines kept so line numbers hold).
fn blank_comments(text: &str, csharp: bool) -> String {
    let b = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let (ch, next) = (b[i], b.get(i + 1).copied());
        if ch == b'/' && next == Some(b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            out.push(b'\n');
        } else if ch == b'/' && next == Some(b'*') {
            let end = text[i + 2..].find("*/").map_or(b.len(), |p| i + 2 + p + 2);
            out.extend(b[i..end].iter().map(|&c| if c == b'\n' { c } else { b' ' }));
            i = end - 1;
        } else if matches!(ch, b'"' | b'\'' | b'`') {
            let verbatim = csharp && ch == b'"' && i > 0 && b[i - 1] == b'@';
            let mut j = i + 1;
            while j < b.len() && b[j] != ch {
                let skip_next = if verbatim {
                    b[j] == b'"' && b.get(j + 1) == Some(&b'"')
                } else {
                    b[j] == b'\\'
                };
                if skip_next {
                    j += 1;
                } else if ch != b'`' && b[j] == b'\n' {
                    break;
                }
                j += 1;
            }
            out.extend_from_slice(&b[i..(j + 1).min(b.len())]);
            i = j;
        } else {
            out.push(ch);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Byte offset that ends the first argument (top-level `,` or the closing `)`), string aware, and where the call closes.
fn arg_end(text: &str, from: usize) -> (usize, usize) {
    let b = text.as_bytes();
    let (mut depth, mut end) = (0i32, None);
    let mut i = from;
    while i < b.len() {
        let ch = b[i];
        if matches!(ch, b'"' | b'\'' | b'`') {
            i += 1;
            while i < b.len() && b[i] != ch {
                if b[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
        } else if matches!(ch, b'(' | b'[' | b'{') {
            depth += 1;
        } else if matches!(ch, b')' | b']' | b'}') {
            if depth == 0 {
                return (end.unwrap_or(i), i);
            }
            depth -= 1;
        } else if ch == b',' && depth == 0 && end.is_none() {
            end = Some(i);
        }
        i += 1;
    }
    (end.unwrap_or(b.len()), b.len())
}

fn split_top_level(expr: &str, sep: u8) -> Vec<&str> {
    let b = expr.as_bytes();
    let (mut out, mut depth, mut start) = (Vec::new(), 0i32, 0);
    let mut i = 0;
    while i < b.len() {
        let ch = b[i];
        if matches!(ch, b'"' | b'\'' | b'`') {
            i += 1;
            while i < b.len() && b[i] != ch {
                if b[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
        } else if matches!(ch, b'(' | b'[' | b'{') {
            depth += 1;
        } else if matches!(ch, b')' | b']' | b'}') {
            depth -= 1;
        } else if ch == sep && depth == 0 {
            out.push(&expr[start..i]);
            start = i + 1;
        }
        i += 1;
    }
    out.push(&expr[start.min(expr.len())..]);
    out
}

/// A piece of a URL: text, or a value that is not known statically.
#[derive(Debug, Clone, PartialEq)]
enum Part {
    Text(String),
    Unknown,
}

type Consts = HashMap<String, String>;

/// Value of a string literal operand; `${ x}` / `{x}` placeholders are resolved from constants or become Unknown.
fn literal(raw: &str, interpolated: bool, consts: &Consts) -> Vec<Part> {
    if !interpolated {
        return vec![Part::Text(raw.to_string())];
    }
    let mut parts = Vec::new();
    let mut last = 0;
    for m in all_caps(&PLACEHOLDER, raw) {
        let whole = m.get(0).unwrap();
        if whole.start() > last {
            parts.push(Part::Text(raw[last..whole.start()].to_string()));
        }
        let inner = m[1].trim();
        let name =
            is_match(&DOTTED, inner).then(|| inner.rsplit('.').next().unwrap_or(inner).trim());
        match name.and_then(|n| consts.get(n)) {
            Some(known) if !is_match(&ENV_DOT, inner) => parts.push(Part::Text(known.clone())),
            _ => parts.push(Part::Unknown),
        }
        last = whole.end();
    }
    if last < raw.len() {
        parts.push(Part::Text(raw[last..].to_string()));
    }
    parts
}

fn operand(expr: &str, consts: &Consts, csharp: bool) -> Vec<Part> {
    let t = PARENS.replace_all(expr.trim(), "");
    let t = t.trim();
    if let Some(lit) = OPERAND_LITERAL.captures(t).ok().flatten() {
        let interpolated = if csharp {
            lit[1].contains('$')
        } else {
            &lit[2] == "`"
        };
        return literal(&lit[3], interpolated, consts);
    }
    if is_match(&DOTTED, t) && !is_match(&ENV_WORD, t) {
        if let Some(known) = consts.get(t.rsplit('.').next().unwrap_or(t).trim()) {
            return vec![Part::Text(known.clone())];
        }
    }
    vec![Part::Unknown]
}

/// The path a URL expression denotes, or None when it is not (only) built from constants.
fn eval_url(expr: &str, consts: &Consts, csharp: bool) -> Option<String> {
    let pieces: Vec<Part> = split_top_level(expr, b'+')
        .into_iter()
        .flat_map(|p| operand(p, consts, csharp))
        .collect();
    // An unknown value at the start means the base address is configuration; later unknowns are path parameters.
    if pieces.first().is_none_or(|p| *p == Part::Unknown) {
        return None;
    }
    let url: String = pieces
        .iter()
        .map(|p| match p {
            Part::Text(t) => t.as_str(),
            Part::Unknown => "{}",
        })
        .collect();
    // A cache key or id such as "user-profile" is not a URL: it must at least contain a slash.
    if !url.contains('/') {
        return None;
    }
    let url = SCHEME_HOST.replace(&url, "");
    let url = QUERY.replace(&url, "");
    if !is_match(&PATH_CHAR, &url) || is_match(&ONLY_PLACEHOLDER, &url) {
        return None;
    }
    Some(normalize(&url))
}

fn consts_of(text: &str, csharp: bool) -> Consts {
    let mut consts = Consts::new();
    if csharp {
        for m in all_caps(&CS_CONST, text) {
            let Some(lit) = CS_LITERAL.captures(&m[2]).ok().flatten() else {
                continue;
            };
            let parts = literal(&lit[2], lit[1].contains('$'), &consts);
            if !parts.contains(&Part::Unknown) {
                consts.insert(m[1].to_string(), join_text(&parts));
            }
        }
    } else {
        for m in all_caps(&TS_CONST, text) {
            let parts = literal(&m[3], &m[2] == "`", &consts);
            if !parts.contains(&Part::Unknown) {
                consts.insert(m[1].to_string(), join_text(&parts));
            }
        }
    }
    consts
}

fn join_text(parts: &[Part]) -> String {
    parts
        .iter()
        .filter_map(|p| {
            if let Part::Text(t) = p {
                Some(t.as_str())
            } else {
                None
            }
        })
        .collect()
}

fn enclosing<'a>(symbols: &[&'a GSymbol], line: u32) -> Option<&'a GSymbol> {
    let callable = |s: &GSymbol| s.kind == "method" || s.kind == "function";
    let mut best: Option<&GSymbol> = None;
    for &s in symbols {
        if line < s.line || line > s.end_line {
            continue;
        }
        let better = match best {
            None => true,
            Some(b) => {
                (callable(s) && !callable(b))
                    || (callable(s) == callable(b) && s.end_line - s.line < b.end_line - b.line)
            }
        };
        if better {
            best = Some(s);
        }
    }
    best
}

/// HTTP verb of a fetch call from its options argument; None when it cannot be known statically.
fn fetch_verb(options: &str, present: bool) -> Option<String> {
    let body = options.trim();
    if !present || body.is_empty() {
        return Some("GET".into());
    }
    if !body.starts_with('{') || body.contains("...") {
        return None;
    }
    if let Some(lit) = METHOD_LITERAL.captures(body).ok().flatten() {
        return Some(lit[2].to_uppercase());
    }
    if is_match(&METHOD_KEY, body) {
        return None;
    }
    Some("GET".into())
}

pub fn contracts(files: &ParsedFiles, routes: &[GRoute]) -> Vec<GContract> {
    let repo = Repo::new(files);
    let mut out: Vec<GContract> = routes
        .iter()
        .map(|r| GContract {
            role: "provider".into(),
            verb: r.verb.clone(),
            path: r.path.clone(),
            symbol: r.handler.clone(),
        })
        .collect();
    let mut by_file: BTreeMap<&str, Vec<&GSymbol>> = BTreeMap::new();
    for s in &repo.symbols {
        by_file.entry(s.file.as_str()).or_default().push(s);
    }
    let mut seen = HashSet::new();
    for file in repo.paths.iter().copied() {
        let csharp = is_cs_path(file);
        let text = blank_comments(repo.read(file), csharp);
        let consts = consts_of(&text, csharp);
        let calls = if csharp { &*CS_CALL } else { &*TS_CALL };
        for m in calls.captures_iter(&text) {
            let whole = m.get(0).unwrap();
            let start = whole.end();
            let (end, close) = arg_end(&text, start);
            let Some(path) = eval_url(&text[start..end], &consts, csharp) else {
                continue;
            };
            let verb = if csharp {
                Some(m[1].to_uppercase())
            } else if let Some(v) = m.get(3).map(|g| g.as_str()) {
                Some(v.to_uppercase())
            } else {
                fetch_verb(text.get(end + 1..close).unwrap_or(""), end < close)
            };
            let Some(verb) = verb else { continue };
            let line = line_at(&text, m.get(1).map_or(whole.start(), |g| g.start()));
            let symbol = enclosing(by_file.get(file).map_or(&[], Vec::as_slice), line)
                .map_or_else(|| file.to_string(), |s| s.id.clone());
            if seen.insert(format!("{verb} {path} {symbol}")) {
                out.push(GContract {
                    role: "consumer".into(),
                    verb,
                    path,
                    symbol,
                });
            }
        }
    }
    out
}
