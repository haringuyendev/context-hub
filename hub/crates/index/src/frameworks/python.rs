//! Reading Python sources for the framework extractors: decorators, call arguments and the router tree that
//! FastAPI (`FastAPI`/`APIRouter`) and Flask (`Flask`/`Blueprint`) share. Everything comes from the parsed symbols
//! and the source text already held in `ParsedFiles`; nothing is parsed again.

use super::text::dedupe;
use crate::resolve::ParsedFiles;
use crate::route_path::{join, line_at, normalize};
use crate::tags::FileFacts;
use ctxhub_core::format::{GRoute, Symbol};
use regex::Regex;
use std::sync::LazyLock;

const MAX_DEPTH: usize = 8;
const VERBS: [&str; 7] = ["get", "post", "put", "patch", "delete", "head", "options"];

static DECORATOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^[ \t]*@([\w.]+)").unwrap());
static DEFINITION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^[ \t]*(?:async[ \t]+)?(?:def|class)[ \t]+(\w+)").unwrap());
static KEYWORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\w+)\s*=([^=][\s\S]*)?$").unwrap());
static LITERAL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^(?i:[rbu])?(?:"([^"]*)"|'([^']*)')$"#).unwrap());
static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""([^"]*)"|'([^']*)'"#).unwrap());
static ANGLE_PARAM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());

/// A Python file the indexer parsed: its path, source text and generic facts.
pub(crate) struct PyFile<'a> {
    pub path: &'a str,
    pub text: &'a str,
    pub facts: &'a FileFacts,
}

pub(crate) fn py_files(files: &ParsedFiles) -> Vec<PyFile<'_>> {
    files
        .generic
        .iter()
        .filter(|(p, _)| p.ends_with(".py"))
        .map(|(p, facts)| PyFile {
            path: p.as_str(),
            text: files.sources.get(p).map_or("", String::as_str),
            facts,
        })
        .collect()
}

/// Whether some Python source imports `package` (`from package...`, `import package`).
pub(crate) fn imports_package(files: &ParsedFiles, package: &str) -> bool {
    let re = Regex::new(&format!(r"(?m)^[ \t]*(?:from|import)[ \t]+{package}\b")).unwrap();
    files
        .sources
        .iter()
        .any(|(p, text)| p.ends_with(".py") && re.is_match(text))
}

/// The text inside the parentheses that open at byte `open` and the offset just after the closing one.
pub(crate) fn balanced(text: &str, open: usize) -> Option<(&str, usize)> {
    let bytes = text.as_bytes();
    let (mut depth, mut quote, mut i) = (0usize, None, open);
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) => {
                if b == b'\\' {
                    i += 1;
                } else if b == q {
                    quote = None;
                }
            }
            None => match b {
                b'"' | b'\'' => quote = Some(b),
                b'#' => {
                    while i < bytes.len() && bytes[i] != b'\n' {
                        i += 1;
                    }
                    continue;
                }
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some((&text[open + 1..i], i + 1));
                    }
                }
                _ => {}
            },
        }
        i += 1;
    }
    None
}

/// `s` split at the commas that sit outside quotes and brackets.
fn split_top(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let (mut depth, mut quote, mut start) = (0usize, None, 0);
    let mut parts = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) => {
                if b == b'\\' {
                    i += 1;
                } else if b == q {
                    quote = None;
                }
            }
            None => match b {
                b'"' | b'\'' => quote = Some(b),
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth = depth.saturating_sub(1),
                b',' if depth == 0 => {
                    parts.push(&s[start..i]);
                    start = i + 1;
                }
                _ => {}
            },
        }
        i += 1;
    }
    parts.push(&s[start..]);
    parts
}

/// The content of a plain string literal (`"/x"`, `'/x'`, `r"/x"`); an f-string or any other expression gives None.
pub(crate) fn str_lit(s: &str) -> Option<String> {
    let c = LITERAL.captures(s.trim())?;
    c.get(1)
        .or_else(|| c.get(2))
        .map(|m| m.as_str().to_string())
}

/// Every string literal in `raw` (a list such as `["GET", "POST"]`).
pub(crate) fn quoted(raw: &str) -> Vec<String> {
    QUOTED
        .captures_iter(raw)
        .filter_map(|c| {
            c.get(1)
                .or_else(|| c.get(2))
                .map(|m| m.as_str().to_string())
        })
        .collect()
}

/// The arguments of a call or decorator: positional texts and `name=value` pairs.
#[derive(Debug, Default)]
pub(crate) struct Args {
    pub pos: Vec<String>,
    pub kw: Vec<(String, String)>,
}

impl Args {
    pub fn parse(inner: &str) -> Args {
        let mut args = Args::default();
        for part in split_top(inner)
            .into_iter()
            .map(str::trim)
            .filter(|p| !p.is_empty())
        {
            match KEYWORD.captures(part) {
                Some(c) => args.kw.push((
                    c[1].to_string(),
                    c.get(2).map_or("", |m| m.as_str()).trim().to_string(),
                )),
                None => args.pos.push(part.to_string()),
            }
        }
        args
    }

    pub fn kw(&self, key: &str) -> Option<&str> {
        self.kw
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// The route string: the first positional argument, else `path=`/`rule=`; None when it is not a literal.
    pub fn path(&self) -> Option<String> {
        let raw = self
            .pos
            .first()
            .map(String::as_str)
            .or_else(|| self.kw("path"))
            .or_else(|| self.kw("rule"))?;
        str_lit(raw)
    }

    /// The strings of a list given as `key=[...]`.
    pub fn strings(&self, key: &str) -> Vec<String> {
        self.kw(key).map(quoted).unwrap_or_default()
    }
}

/// A function or class with one of its decorators.
pub(crate) struct Decorated<'a> {
    /// Dotted decorator name: `router.get`.
    pub name: String,
    pub args: Args,
    pub symbol: &'a Symbol,
}

/// Every decorator of the file paired with the symbol it decorates, found by the line of the following `def`/`class`.
pub(crate) fn decorated<'a>(file: &PyFile<'a>) -> Vec<Decorated<'a>> {
    let facts: &'a FileFacts = file.facts;
    let mut out = Vec::new();
    for hit in DECORATOR.captures_iter(file.text) {
        let mut end = hit.get(0).unwrap().end();
        let mut args = Args::default();
        if file.text[end..].starts_with('(') {
            if let Some((inner, next)) = balanced(file.text, end) {
                args = Args::parse(inner);
                end = next;
            }
        }
        let Some(def) = DEFINITION.captures_at(file.text, end) else {
            continue;
        };
        let line = line_at(file.text, def.get(1).unwrap().start());
        if let Some(symbol) = facts
            .symbols
            .iter()
            .find(|s| s.loc.line == line && s.name == def[1])
        {
            out.push(Decorated {
                name: hit[1].to_string(),
                args,
                symbol,
            });
        }
    }
    out
}

/// `/items/<int:id>`, `/items/{id}` as the shared route form (Django and Flask angle parameters first).
pub(crate) fn py_normalize(path: &str) -> String {
    normalize(&ANGLE_PARAM.replace_all(path, "{}"))
}

/// File name without folder and extension; an `__init__.py` is named after its folder.
pub(crate) fn module_stem(path: &str) -> &str {
    let mut parts = path.rsplit('/');
    let file = parts.next().unwrap_or(path);
    let stem = file.strip_suffix(".py").unwrap_or(file);
    if stem == "__init__" {
        parts.next().unwrap_or(stem)
    } else {
        stem
    }
}

/// `get` -> [GET], or None when `attr` is not an HTTP verb.
pub(crate) fn verb_of(attr: &str) -> Option<String> {
    VERBS.contains(&attr).then(|| attr.to_uppercase())
}

/// What differs between the two router frameworks.
pub(crate) struct RouterSpec {
    pub framework: &'static str,
    /// Regex alternation of the constructors that make a router: `FastAPI|APIRouter`.
    pub ctors: &'static str,
    pub prefix_kw: &'static str,
    /// Regex alternation of the calls that mount a router on another.
    pub mount_calls: &'static str,
    pub mount_prefix_kw: &'static str,
    /// A prefix given at the mount replaces the router's own (Flask) instead of being put before it (FastAPI).
    pub override_prefix: bool,
    /// The HTTP verbs a decorator attribute stands for (`get`, `route`).
    pub verbs: fn(attr: &str, args: &Args) -> Vec<String>,
}

struct Decl<'a> {
    file: &'a str,
    name: String,
    prefix: String,
}

struct Mount<'a> {
    file: &'a str,
    parent: String,
    child: String,
    prefix: Option<String>,
}

struct Link {
    child: usize,
    parent: usize,
    prefix: Option<String>,
}

/// Routes of the decorators `@router.get("/x")` whose receiver is a router or app declared in the same file, with every
/// prefix the router is mounted under.
pub(crate) fn router_routes(spec: &RouterSpec, files: &ParsedFiles) -> Vec<GRoute> {
    let py = py_files(files);
    let decl_re = Regex::new(&format!(
        r"(?m)^[ \t]*(\w+)[ \t]*(?::[^=\n]+)?=[ \t]*(?:\w+\.)*(?:{})[ \t]*\(",
        spec.ctors
    ))
    .unwrap();
    let mount_re = Regex::new(&format!(r"(\w+)\.(?:{})[ \t]*\(", spec.mount_calls)).unwrap();
    let mut decls = Vec::new();
    let mut mounts = Vec::new();
    for f in &py {
        for c in decl_re.captures_iter(f.text) {
            let args = balanced(f.text, c.get(0).unwrap().end() - 1)
                .map(|(inner, _)| Args::parse(inner))
                .unwrap_or_default();
            let prefix = args
                .kw(spec.prefix_kw)
                .and_then(str_lit)
                .unwrap_or_default();
            decls.push(Decl {
                file: f.path,
                name: c[1].to_string(),
                prefix,
            });
        }
        for c in mount_re.captures_iter(f.text) {
            let Some((inner, _)) = balanced(f.text, c.get(0).unwrap().end() - 1) else {
                continue;
            };
            let args = Args::parse(inner);
            let child = args
                .pos
                .first()
                .map(String::as_str)
                .or_else(|| args.kw("router"))
                .or_else(|| args.kw("blueprint"))
                .unwrap_or("");
            if child.is_empty()
                || !child
                    .chars()
                    .all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '.')
            {
                continue;
            }
            let prefix = args.kw(spec.mount_prefix_kw).and_then(str_lit);
            mounts.push(Mount {
                file: f.path,
                parent: c[1].to_string(),
                child: child.to_string(),
                prefix,
            });
        }
    }
    let links: Vec<Link> = mounts
        .iter()
        .filter_map(|m| {
            let parent = decls
                .iter()
                .position(|d| d.file == m.file && d.name == m.parent)?;
            let child = child_of(&decls, m)?;
            (child != parent).then(|| Link {
                child,
                parent,
                prefix: m.prefix.clone(),
            })
        })
        .collect();

    let mut routes = Vec::new();
    for f in &py {
        for d in decorated(f) {
            let Some((receiver, attr)) = d.name.rsplit_once('.') else {
                continue;
            };
            let Some(node) = decls
                .iter()
                .position(|x| x.file == f.path && x.name == receiver)
            else {
                continue;
            };
            if !matches!(d.symbol.kind.as_str(), "function" | "method") {
                continue;
            }
            let verbs = (spec.verbs)(attr, &d.args);
            let Some(path) = d.args.path().filter(|_| !verbs.is_empty()) else {
                continue;
            };
            for prefix in prefixes(spec, &decls, &links, node, 0) {
                for verb in &verbs {
                    routes.push(GRoute {
                        verb: verb.clone(),
                        path: py_normalize(&join(&[&prefix, &path])),
                        handler: d.symbol.id.clone(),
                        framework: spec.framework.into(),
                    });
                }
            }
        }
    }
    dedupe(routes)
}

/// The router a mount names: `items.router` is the `router` declared in `items.py`; a bare name is the one in the mounting file, else the only one.
fn child_of(decls: &[Decl], m: &Mount) -> Option<usize> {
    let (qualifier, name) = match m.child.rsplit_once('.') {
        Some((q, n)) => (q.rsplit('.').next(), n),
        None => (None, m.child.as_str()),
    };
    let named: Vec<usize> = (0..decls.len())
        .filter(|&i| decls[i].name == name)
        .collect();
    let pool: Vec<usize> = match qualifier {
        Some(q) => named
            .into_iter()
            .filter(|&i| module_stem(decls[i].file) == q)
            .collect(),
        None => {
            let same: Vec<usize> = named
                .iter()
                .copied()
                .filter(|&i| decls[i].file == m.file)
                .collect();
            if same.is_empty() {
                named
            } else {
                same
            }
        }
    };
    (pool.len() == 1).then(|| pool[0])
}

fn prefixes(
    spec: &RouterSpec,
    decls: &[Decl],
    links: &[Link],
    node: usize,
    depth: usize,
) -> Vec<String> {
    let own = decls[node].prefix.as_str();
    let parents: Vec<&Link> = links.iter().filter(|l| l.child == node).collect();
    if parents.is_empty() || depth >= MAX_DEPTH {
        return vec![own.to_string()];
    }
    parents
        .iter()
        .flat_map(|l| {
            prefixes(spec, decls, links, l.parent, depth + 1)
                .into_iter()
                .map(|above| match (&l.prefix, spec.override_prefix) {
                    (Some(given), true) => join(&[&above, given]),
                    (given, _) => join(&[&above, given.as_deref().unwrap_or(""), own]),
                })
        })
        .collect()
}
