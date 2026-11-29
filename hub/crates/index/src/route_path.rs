//! Route path helpers shared by the framework extractors. Port of engine/graph/route-path.ts.

use ctxhub_core::format::GRoute;
use fancy_regex::{Captures, Regex};
use std::collections::BTreeSet;
use std::sync::LazyLock;

/// A pattern with look-around or back-references, which the `regex` crate cannot compile.
pub(crate) fn fre(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap()
}

/// Every match of `re` in `text`, with its groups.
pub(crate) fn all_caps<'t>(re: &Regex, text: &'t str) -> Vec<Captures<'t>> {
    re.captures_iter(text).filter_map(Result::ok).collect()
}

pub(crate) fn first_caps<'t>(re: &Regex, text: &'t str) -> Option<Captures<'t>> {
    re.captures(text).ok().flatten()
}

pub(crate) fn group<'t>(caps: &Captures<'t>, i: usize) -> Option<&'t str> {
    caps.get(i).map(|m| m.as_str())
}

/// The first argument of a decorator or attribute: absent, not a string constant, or that string.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Arg {
    Absent,
    Dynamic,
    Lit(String),
}

impl Arg {
    pub(crate) fn lit(&self) -> Option<&str> {
        match self {
            Arg::Lit(s) => Some(s),
            _ => None,
        }
    }
}

static PARAM: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"\[\[?\.{0,3}[^\]]*\]\]?|\{[^}]*\}|:[A-Za-z_]\w*\??").unwrap()
});
static SPEC_EXT: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"\.[cm]?[jt]sx?$").unwrap());

/// Lowercase, leading `/`, no trailing `/`, every parameter (`:id`, `{id}`, `[id]`, `[...rest]`) as `{}`.
pub fn normalize(path: &str) -> String {
    let replaced = PARAM.replace_all(path.trim(), "{}").to_lowercase();
    format!(
        "/{}",
        replaced
            .split('/')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("/")
    )
}

/// Join route pieces with single slashes; empty pieces vanish.
pub fn join(parts: &[&str]) -> String {
    parts
        .iter()
        .flat_map(|p| p.split('/'))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

/// `"<VERB> <path>"`, the node a handler's `handles_route` edge points at.
pub fn route_key(route: &GRoute) -> String {
    format!("{} {}", route.verb, route.path)
}

/// 1-based line of a byte offset.
pub fn line_at(text: &str, index: usize) -> u32 {
    1 + text.as_bytes()[..index.min(text.len())]
        .iter()
        .filter(|&&b| b == b'\n')
        .count() as u32
}

const EXTENSIONS: [&str; 8] = [
    "",
    ".ts",
    ".tsx",
    ".js",
    ".jsx",
    "/index.ts",
    "/index.tsx",
    "/index.js",
];

/// The repo file a TS import spec points at: relative paths and `@/`, `~/` aliases only.
pub fn resolve_spec(from: &str, spec: &str, files: &BTreeSet<&str>) -> Option<String> {
    let bare = SPEC_EXT.replace(spec, "");
    if spec.starts_with('.') {
        let base = crate::resolve::join_posix(crate::resolve::dirname(from), &bare);
        return EXTENSIONS
            .iter()
            .map(|e| format!("{base}{e}"))
            .find(|f| files.contains(f.as_str()));
    }
    if !(spec.starts_with("@/") || spec.starts_with("~/")) {
        return None;
    }
    let rest = &bare[2..];
    for e in EXTENSIONS {
        let exact = format!("{rest}{e}");
        let tail = format!("/{exact}");
        if let Some(f) = files.iter().find(|f| **f == exact || f.ends_with(&tail)) {
            return Some((*f).to_string());
        }
    }
    None
}
