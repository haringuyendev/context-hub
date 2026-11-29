//! Reading Rust sources for the axum and actix-web extractors: the text with comments and strings masked, call chains
//! (`Router::new().route(..).nest(..)`) and the router tree they form. Everything comes from the parsed symbols and the
//! source text already held in `ParsedFiles`; nothing is parsed again.
//!
//! A chain starts at a constructor (`Router::new()`, `App::new()`, `web::scope(..)`) or at a variable already known to be a
//! router (`app = app.route(..)`, `cfg: &mut ServiceConfig`) and goes on with `.call(..)` links. A link can mount another
//! chain (an inline one, a variable of the same function, or the chains a function builds), which adds a prefix.

use super::text::dedupe;
use crate::resolve::ParsedFiles;
use crate::route_path::{join, line_at, normalize};
use crate::tags::FileFacts;
use ctxhub_core::format::{GRoute, Symbol};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

const MAX_DEPTH: usize = 8;
pub(crate) const VERBS: [&str; 8] = [
    "get", "post", "put", "patch", "delete", "head", "options", "trace",
];

static HANDLER_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:[A-Za-z_]\w*\s*::\s*)*[A-Za-z_]\w*$").unwrap());
static CALLEE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^((?:[A-Za-z_]\w*\s*::\s*)*[A-Za-z_]\w*)\s*(?:::\s*<[^()]*>)?\s*\(").unwrap()
});
static LEAD_CALL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:[A-Za-z_]\w*\s*::\s*)*([A-Za-z_]\w*)\s*\(").unwrap());
static TURBOFISH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"::\s*<[^()]*?>").unwrap());
static BIND: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\w+)\s*(?::[^=;{}]*)?=\s*$").unwrap());
static SPLAT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/\*\w*").unwrap());

/// A Rust file the indexer parsed: its path, generic facts, and its text twice: `code` has the comments blanked, `skel`
/// also the insides of string and char literals. Offsets are the same in both, so structure is read from `skel` and values from `code`.
pub(crate) struct RsFile<'a> {
    pub path: &'a str,
    pub facts: &'a FileFacts,
    pub code: String,
    pub skel: String,
}

pub(crate) fn rs_files(files: &ParsedFiles) -> Vec<RsFile<'_>> {
    files
        .generic
        .iter()
        .filter(|(p, _)| p.ends_with(".rs"))
        .map(|(p, facts)| {
            let (code, skel) = mask(files.sources.get(p).map_or("", String::as_str));
            RsFile {
                path: p.as_str(),
                facts,
                code,
                skel,
            }
        })
        .collect()
}

/// Whether some Rust source uses the crate: `use name::..`, `name::path`, `extern crate name`.
pub(crate) fn uses_crate(files: &ParsedFiles, name: &str) -> bool {
    let re = Regex::new(&format!(r"(?m)\b{name}::|^[ \t]*(?:pub[ \t]+)?use[ \t]+(?:::)?{name}[ \t]*(?:;|as\b)|^[ \t]*extern[ \t]+crate[ \t]+{name}\b")).unwrap();
    files
        .sources
        .iter()
        .any(|(p, text)| p.ends_with(".rs") && re.is_match(text))
}

fn blank(v: &mut [u8], from: usize, to: usize) {
    for b in &mut v[from.min(to)..to] {
        if *b != b'\n' {
            *b = b' ';
        }
    }
}

/// The text twice with the same offsets: comments blanked (`code`), and string and char literal contents blanked too (`skel`).
fn mask(text: &str) -> (String, String) {
    let b = text.as_bytes();
    let n = b.len();
    let (mut code, mut skel) = (b.to_vec(), b.to_vec());
    let mut i = 0;
    while i < n {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let end = b[i..].iter().position(|&c| c == b'\n').map_or(n, |p| i + p);
                blank(&mut code, i, end);
                blank(&mut skel, i, end);
                i = end;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let (mut depth, mut j) = (1, i + 2);
                while j < n && depth > 0 {
                    if b[j] == b'/' && b.get(j + 1) == Some(&b'*') {
                        depth += 1;
                        j += 2;
                    } else if b[j] == b'*' && b.get(j + 1) == Some(&b'/') {
                        depth -= 1;
                        j += 2;
                    } else {
                        j += 1;
                    }
                }
                blank(&mut code, i, j);
                blank(&mut skel, i, j);
                i = j;
            }
            b'"' => {
                let mut j = i + 1;
                while j < n && b[j] != b'"' {
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                let end = j.min(n);
                blank(&mut skel, i + 1, end);
                i = (end + 1).min(n);
            }
            b'r' if (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_'))
                && raw_string(b, i).is_some() =>
            {
                let (open, close) = raw_string(b, i).unwrap();
                blank(&mut skel, open, close);
                i = close;
            }
            b'\'' => {
                // a char literal, or a lifetime (which has no closing quote)
                if b.get(i + 1) == Some(&b'\\') {
                    let end = b
                        .iter()
                        .enumerate()
                        .skip(i + 3)
                        .find(|(_, &c)| c == b'\'')
                        .map_or(n, |(k, _)| k);
                    blank(&mut skel, i + 1, end);
                    i = (end + 1).min(n);
                } else if let Some(c) = text.get(i + 1..).and_then(|t| t.chars().next()) {
                    let len = c.len_utf8();
                    if b.get(i + 1 + len) == Some(&b'\'') {
                        blank(&mut skel, i + 1, i + 1 + len);
                        i += 2 + len;
                    } else {
                        i += 1;
                    }
                } else {
                    i += 1;
                }
            }
            _ => i += 1,
        }
    }
    (
        String::from_utf8(code).unwrap_or_default(),
        String::from_utf8(skel).unwrap_or_default(),
    )
}

/// For a raw string literal starting at `r` (offset `at`): the offsets of its contents and of the end of its closing delimiter.
fn raw_string(b: &[u8], at: usize) -> Option<(usize, usize)> {
    let hashes = b[at + 1..].iter().take_while(|&&c| c == b'#').count();
    let open = at + 1 + hashes;
    if b.get(open) != Some(&b'"') {
        return None;
    }
    let mut close = vec![b'"'];
    close.extend(std::iter::repeat_n(b'#', hashes));
    let start = open + 1;
    let end = b[start..]
        .windows(close.len())
        .position(|w| w == close.as_slice())
        .map_or(b.len(), |p| start + p + close.len());
    Some((start, end.saturating_sub(close.len()).max(start)))
}

/// The offset of the bracket that closes the one open at `open`.
pub(crate) fn close_of(skel: &str, open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, &c) in skel.as_bytes().iter().enumerate().skip(open) {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// The trimmed, non-empty ranges of `skel[from..to]` between the commas outside brackets. `angles` also keeps `<..>` together (types);
/// a turbofish `::<..>` always is.
pub(crate) fn split_top(skel: &str, from: usize, to: usize, angles: bool) -> Vec<(usize, usize)> {
    let b = skel.as_bytes();
    let (mut depth, mut angle, mut start) = (0usize, 0usize, from);
    let mut out = Vec::new();
    let mut push = |a: usize, z: usize| {
        let seg = &skel[a..z];
        let lead = seg.len() - seg.trim_start().len();
        let trimmed = seg.trim();
        if !trimmed.is_empty() {
            out.push((a + lead, a + lead + trimmed.len()));
        }
    };
    for i in from..to {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b'<' if angles || (i >= 2 && &b[i - 2..i] == b"::") => angle += 1,
            b'>' if angle > 0 && !(i > 0 && (b[i - 1] == b'-' || b[i - 1] == b'=')) => angle -= 1,
            b',' if depth == 0 && angle == 0 => {
                push(start, i);
                start = i + 1;
            }
            _ => {}
        }
    }
    push(start, to);
    out
}

/// One `.name(args)` link of a chain (or the first call of an expression); `args` are ranges into the file's text.
pub(crate) struct Call {
    pub name: String,
    pub args: Vec<(usize, usize)>,
    /// Offset where the call starts: its `.`, or the start of the expression for a leading call.
    pub at: usize,
}

fn skip_ws(b: &[u8], mut p: usize) -> usize {
    while p < b.len() && b[p].is_ascii_whitespace() {
        p += 1;
    }
    p
}

/// The `.name(args)` links that follow `from` (an expression's end): `.await`, `?` and field accesses end the chain, `?` is skipped.
pub(crate) fn chain_after(skel: &str, from: usize) -> Vec<Call> {
    let b = skel.as_bytes();
    let mut calls = Vec::new();
    let mut p = from;
    loop {
        p = skip_ws(b, p);
        if b.get(p) == Some(&b'?') {
            p = skip_ws(b, p + 1);
        }
        if b.get(p) != Some(&b'.') {
            break;
        }
        let dot = p;
        p = skip_ws(b, p + 1);
        let name_end = p + b[p..]
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric() || **c == b'_')
            .count();
        if name_end == p {
            break;
        }
        let name = skel[p..name_end].to_string();
        p = skip_ws(b, name_end);
        if skel[p..].starts_with("::") {
            let q = skip_ws(b, p + 2);
            if b.get(q) != Some(&b'<') {
                break;
            }
            let mut depth = 0;
            let mut k = q;
            while k < b.len() {
                match b[k] {
                    b'<' => depth += 1,
                    b'>' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                k += 1;
            }
            p = skip_ws(b, k + 1);
        }
        if b.get(p) != Some(&b'(') {
            break;
        }
        let Some(close) = close_of(skel, p) else {
            break;
        };
        calls.push(Call {
            name,
            args: split_top(skel, p + 1, close, false),
            at: dot,
        });
        p = close + 1;
    }
    calls
}

/// The calls of an expression such as `axum::routing::get(h).post(g).layer(l)`: the leading call (its last path segment is the name), then the links.
pub(crate) fn method_calls(skel: &str, range: (usize, usize)) -> Vec<Call> {
    let (start, end) = range;
    let Some(m) = LEAD_CALL.captures(&skel[start..end]) else {
        return Vec::new();
    };
    let open = start + m.get(0).unwrap().end() - 1;
    let Some(close) = close_of(skel, open) else {
        return Vec::new();
    };
    let mut calls = vec![Call {
        name: m[1].to_string(),
        args: split_top(skel, open + 1, close, false),
        at: start,
    }];
    calls.extend(
        chain_after(skel, close + 1)
            .into_iter()
            .filter(|c| c.at < end),
    );
    calls
}

/// The content of a plain string literal (`"/x"`, `r"/x"`, `r#"/x"#`); a constant or any other expression gives None.
pub(crate) fn lit(code: &str, range: (usize, usize)) -> Option<String> {
    let t = code[range.0..range.1].trim();
    let t = t.strip_prefix('r').map_or(t, |r| r.trim_start_matches('#'));
    let t = t.strip_prefix('"')?;
    let t = t.trim_end_matches('#').strip_suffix('"')?;
    Some(t.to_string())
}

/// `/files/*path`, `/u/{id:\d{3}}`, `/u/:id` as the shared route form: every parameter is `{}`. A parameter may hold a regex with braces of its own.
pub(crate) fn rs_normalize(path: &str) -> String {
    let (mut flat, mut depth) = (String::new(), 0usize);
    for c in path.chars() {
        match c {
            '{' => {
                if depth == 0 {
                    flat.push_str("{}");
                }
                depth += 1;
            }
            '}' if depth > 0 => depth -= 1,
            _ if depth == 0 => flat.push(c),
            _ => {}
        }
    }
    normalize(&SPLAT.replace_all(&flat, "/{}"))
}

/// The function or method that encloses `line`.
fn enclosing(facts: &FileFacts, line: u32) -> Option<&Symbol> {
    facts
        .symbols
        .iter()
        .filter(|s| {
            matches!(s.kind.as_str(), "function" | "method")
                && s.loc.line <= line
                && line <= s.loc.end_line.unwrap_or(s.loc.line)
        })
        .min_by_key(|s| s.loc.end_line.unwrap_or(s.loc.line) - s.loc.line)
}

/// File name without folder and extension; `mod.rs` is named after its folder.
pub(crate) fn module_stem(path: &str) -> &str {
    let mut parts = path.rsplit('/');
    let file = parts.next().unwrap_or(path);
    let stem = file.strip_suffix(".rs").unwrap_or(file);
    if stem == "mod" {
        parts.next().unwrap_or(stem)
    } else {
        stem
    }
}

/// What a link of a chain adds.
pub(crate) enum Item {
    /// A path (relative to the chain) with the handlers of each verb: `(verb, handler expression)`.
    Route {
        path: String,
        handlers: Vec<(String, String)>,
    },
    /// Another chain, or the function that builds it or declares a handler, mounted under a prefix.
    Mount {
        prefix: Option<String>,
        target: Target,
    },
}

/// The expression a link mounts: its offset in the file and its text.
pub(crate) struct Target {
    pub start: usize,
    pub text: String,
}

impl Target {
    pub fn of(code: &str, range: (usize, usize)) -> Target {
        Target {
            start: range.0,
            text: code[range.0..range.1].trim().to_string(),
        }
    }
}

pub(crate) struct Chain {
    file: usize,
    start: usize,
    fn_id: Option<String>,
    /// The type of the enclosing method, for `Self::handler`.
    self_type: Option<String>,
    bind: Option<String>,
    own: String,
    items: Vec<Item>,
}

/// What differs between the frameworks: how a chain starts and what its links mean.
pub(crate) struct Syntax<'a> {
    pub framework: &'static str,
    /// Constructor patterns ending in `(`; the flag says the first argument is the chain's own path prefix.
    pub ctors: &'a [(&'a Regex, bool)],
    /// Parameters that are a router already: group 1 is the name.
    pub params: &'a Regex,
    pub items: fn(&Call, &RsFile) -> Vec<Item>,
}

/// Every chain of the files, in file order.
pub(crate) fn chains(files: &[RsFile], syntax: &Syntax) -> Vec<Chain> {
    let mut out = Vec::new();
    for (fi, f) in files.iter().enumerate() {
        let mut vars: HashSet<String> = syntax
            .params
            .captures_iter(&f.skel)
            .map(|c| c[1].to_string())
            .collect();
        let mut starts: Vec<(usize, usize, String, Option<String>)> = Vec::new();
        for (re, has_own) in syntax.ctors {
            for m in re.find_iter(&f.skel) {
                if m.start() > 0 && f.skel.as_bytes()[m.start() - 1] == b'.' {
                    continue;
                }
                let open = m.end() - 1;
                let Some(close) = close_of(&f.skel, open) else {
                    continue;
                };
                let own = if *has_own {
                    split_top(&f.skel, open + 1, close, false)
                        .first()
                        .and_then(|r| lit(&f.code, *r))
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                let mut from = m.start().saturating_sub(200);
                while !f.skel.is_char_boundary(from) {
                    from += 1;
                }
                let bind = BIND
                    .captures(&f.skel[from..m.start()])
                    .map(|c| c[1].to_string());
                vars.extend(bind.clone());
                starts.push((m.start(), close + 1, own, bind));
            }
        }
        if !vars.is_empty() {
            let alt = vars
                .iter()
                .map(|v| regex::escape(v))
                .collect::<Vec<_>>()
                .join("|");
            let re = Regex::new(&format!(r"(?:^|[^\w.:])({alt})\s*\.\s*[A-Za-z_]")).unwrap();
            for c in re.captures_iter(&f.skel) {
                let name = c.get(1).unwrap();
                starts.push((
                    name.start(),
                    name.end(),
                    String::new(),
                    Some(name.as_str().to_string()),
                ));
            }
        }
        starts.sort_by_key(|s| s.0);
        for (start, end, own, bind) in starts {
            let calls = chain_after(&f.skel, end);
            let owner = enclosing(f.facts, line_at(&f.code, start));
            out.push(Chain {
                file: fi,
                start,
                fn_id: owner.map(|s| s.id.clone()),
                self_type: owner.and_then(|s| s.container.clone()),
                bind,
                own,
                items: calls.iter().flat_map(|c| (syntax.items)(c, f)).collect(),
            });
        }
    }
    out
}

/// A function or method of the repo with the file it is in.
type Found<'a> = (usize, &'a Symbol);

fn callables<'a>(files: &'a [RsFile], name: &str) -> Vec<Found<'a>> {
    files
        .iter()
        .enumerate()
        .flat_map(|(i, f)| f.facts.symbols.iter().map(move |s| (i, s)))
        .filter(|(_, s)| s.name == name && matches!(s.kind.as_str(), "function" | "method"))
        .collect()
}

/// The function or method an expression names (`show`, `users::show`, `Handlers::show`, `Self::show`). An unqualified or module
/// qualified name means a free function; a type qualified one a method. One candidate in the file of the use wins, else the only one.
pub(crate) fn resolve_fn<'a>(
    files: &'a [RsFile],
    from: usize,
    self_type: Option<&str>,
    expr: &str,
) -> Option<Found<'a>> {
    let expr = TURBOFISH
        .replace_all(expr.trim().trim_start_matches('&'), "")
        .replace(char::is_whitespace, "");
    if !HANDLER_PATH.is_match(&expr) {
        return None;
    }
    let segments: Vec<&str> = expr.split("::").collect();
    let name = segments[segments.len() - 1];
    let qualifier = (segments.len() > 1)
        .then(|| segments[segments.len() - 2])
        .filter(|q| !matches!(*q, "crate" | "self" | "super"));
    let candidates: Vec<Found> = callables(files, name)
        .into_iter()
        .filter(|(i, s)| match qualifier {
            None => s.container.is_none(),
            Some("Self") => s.container.is_some() && s.container.as_deref() == self_type,
            Some(q) => {
                s.container.as_deref() == Some(q)
                    || (s.container.is_none() && module_stem(files[*i].path) == q)
            }
        })
        .collect();
    let same: Vec<Found> = candidates
        .iter()
        .copied()
        .filter(|(i, _)| *i == from)
        .collect();
    match (same.as_slice(), candidates.as_slice()) {
        ([one], _) => Some(*one),
        (_, [one]) => Some(*one),
        _ => None,
    }
}

/// The route macros of the handlers (actix): symbol id -> (verb, path) pairs.
pub(crate) type Attrs = HashMap<String, Vec<(String, String)>>;

struct Link {
    parent: usize,
    child: usize,
    prefix: Option<String>,
}

/// What a mount's target stands for.
struct Resolved<'a> {
    chains: Vec<usize>,
    handlers: Vec<&'a Symbol>,
}

/// The routes of the chains: every path under every prefix the chain is mounted below. A handler with a route macro that no chain
/// mounts keeps its own path.
pub(crate) fn routes(
    files: &[RsFile],
    chains: &[Chain],
    attrs: &Attrs,
    framework: &'static str,
) -> Vec<GRoute> {
    let at: HashMap<(usize, usize), usize> = chains
        .iter()
        .enumerate()
        .map(|(i, c)| ((c.file, c.start), i))
        .collect();
    let mut by_fn: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, c) in chains.iter().enumerate() {
        if let Some(id) = &c.fn_id {
            by_fn.entry(id.as_str()).or_default().push(i);
        }
    }
    let mounts: Vec<(usize, Option<&String>, &Target)> = chains
        .iter()
        .enumerate()
        .flat_map(|(i, c)| {
            c.items.iter().filter_map(move |it| {
                if let Item::Mount { prefix, target } = it {
                    Some((i, prefix.as_ref(), target))
                } else {
                    None
                }
            })
        })
        .collect();

    // first what a chain of the same function names (an inline chain, a variable), which tells the chains a function builds from the ones it hands on
    let in_scope = |from: usize, target: &Target| -> Vec<usize> {
        let c = &chains[from];
        if let Some(&i) = at.get(&(c.file, target.start)) {
            return vec![i];
        }
        if target
            .text
            .chars()
            .all(|ch| ch.is_alphanumeric() || ch == '_')
        {
            return (0..chains.len())
                .filter(|&i| {
                    chains[i].file == c.file
                        && chains[i].fn_id == c.fn_id
                        && chains[i].bind.as_deref() == Some(target.text.as_str())
                        && i != from
                })
                .collect();
        }
        Vec::new()
    };
    let mut links: Vec<Link> = Vec::new();
    let mut handed: HashSet<usize> = HashSet::new();
    let mut pending: Vec<(usize, Option<String>, &Target)> = Vec::new();
    for &(parent, prefix, target) in &mounts {
        let found = in_scope(parent, target);
        if found.is_empty() {
            pending.push((parent, prefix.cloned(), target));
        }
        for child in found {
            handed.insert(child);
            links.push(Link {
                parent,
                child,
                prefix: prefix.cloned(),
            });
        }
    }
    let mut mounted_handlers: Vec<(usize, Option<String>, &Symbol)> = Vec::new();
    for (parent, prefix, target) in pending {
        let c = &chains[parent];
        let Some(callee) = CALLEE
            .captures(&target.text)
            .map(|m| m[1].to_string())
            .or_else(|| {
                HANDLER_PATH
                    .is_match(&target.text)
                    .then(|| target.text.clone())
            })
        else {
            continue;
        };
        let Some((_, symbol)) = resolve_fn(files, c.file, c.self_type.as_deref(), &callee) else {
            continue;
        };
        let built = Resolved {
            chains: by_fn
                .get(symbol.id.as_str())
                .map(|v| v.iter().copied().filter(|i| !handed.contains(i)).collect())
                .unwrap_or_default(),
            handlers: attrs
                .contains_key(&symbol.id)
                .then_some(symbol)
                .into_iter()
                .collect(),
        };
        for child in built.chains {
            links.push(Link {
                parent,
                child,
                prefix: prefix.clone(),
            });
        }
        for h in built.handlers {
            mounted_handlers.push((parent, prefix.clone(), h));
        }
    }

    let mut out = Vec::new();
    let mut registered: HashSet<&str> = HashSet::new();
    let emit = |out: &mut Vec<GRoute>, verb: &str, path: &str, handler: &str| {
        out.push(GRoute {
            verb: verb.to_string(),
            path: rs_normalize(path),
            handler: handler.to_string(),
            framework: framework.into(),
        });
    };
    for (i, c) in chains.iter().enumerate() {
        let prefixes = prefixes(chains, &links, i, 0, &mut vec![i]);
        for item in &c.items {
            let Item::Route { path, handlers } = item else {
                continue;
            };
            for (verb, expr) in handlers {
                let Some((_, h)) = resolve_fn(files, c.file, c.self_type.as_deref(), expr) else {
                    continue;
                };
                for p in &prefixes {
                    emit(&mut out, verb, &join(&[p, path]), &h.id);
                }
            }
        }
    }
    for (parent, prefix, handler) in &mounted_handlers {
        registered.insert(handler.id.as_str());
        for p in prefixes(chains, &links, *parent, 0, &mut vec![*parent]) {
            for (verb, path) in &attrs[&handler.id] {
                emit(
                    &mut out,
                    verb,
                    &join(&[&p, prefix.as_deref().unwrap_or(""), path]),
                    &handler.id,
                );
            }
        }
    }
    let mut bare: Vec<(&String, &Vec<(String, String)>)> = attrs
        .iter()
        .filter(|(id, _)| !registered.contains(id.as_str()))
        .collect();
    bare.sort();
    for (id, list) in bare {
        for (verb, path) in list {
            emit(&mut out, verb, path, id);
        }
    }
    dedupe(out)
}

/// Every prefix a chain is mounted under, its own path included; the chains above are followed up to MAX_DEPTH, never twice.
fn prefixes(
    chains: &[Chain],
    links: &[Link],
    node: usize,
    depth: usize,
    seen: &mut Vec<usize>,
) -> Vec<String> {
    let own = chains[node].own.as_str();
    let parents: Vec<&Link> = links
        .iter()
        .filter(|l| l.child == node && !seen.contains(&l.parent))
        .collect();
    if parents.is_empty() || depth >= MAX_DEPTH {
        return vec![own.to_string()];
    }
    let mut out = Vec::new();
    for l in parents {
        seen.push(l.parent);
        for above in prefixes(chains, links, l.parent, depth + 1, seen) {
            out.push(join(&[&above, l.prefix.as_deref().unwrap_or(""), own]));
        }
        seen.pop();
    }
    out
}
