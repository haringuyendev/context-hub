//! Express `app`/`Router()` handlers, with the prefixes the routers are mounted under.
//! Port of engine/graph/entry-express.ts.

use super::{Framework, Repo};
use crate::resolve::ParsedFiles;
use crate::route_path::{all_caps, first_caps, fre, group, join, line_at, normalize, resolve_spec};
use ctxhub_core::format::GRoute;
use fancy_regex::Regex;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::LazyLock;

const IDENT: &str = r"[A-Za-z_$][\w$]*";
const MAX_DEPTH: usize = 8;

static ROUTER_DECL: LazyLock<Regex> = LazyLock::new(|| {
    fre(
        r"\b(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*(?::[^=;]+)?=\s*(express\s*\(\s*\)|(?:express\.)?Router\s*\()",
    )
});
static VERB_CALL: LazyLock<Regex> = LazyLock::new(|| {
    fre(
        r#"\b([A-Za-z_$][\w$]*)\.(get|post|put|patch|delete)\(\s*(?:(["'])((?:(?!\3).)*)\3|`([^`$]*)`)"#,
    )
});
static MOUNT_CONST: LazyLock<Regex> = LazyLock::new(|| {
    fre(&format!(
        r#"\b({IDENT})\.use\(\s*(?:(["'])((?:(?!\2).)*)\2|`([^`$]*)`)\s*,\s*(?:[^,()]+,\s*)*({IDENT})\s*\)"#
    ))
});
static MOUNT_BARE: LazyLock<Regex> =
    LazyLock::new(|| fre(&format!(r"\b({IDENT})\.use\(\s*({IDENT})\s*\)")));
static MOUNT_DYNAMIC: LazyLock<Regex> = LazyLock::new(|| {
    fre(&format!(
        r#"\b({IDENT})\.use\(\s*[^"'`\s)][^,()]*,\s*(?:[^,()]+,\s*)*({IDENT})\s*\)"#
    ))
});
static DETECT: LazyLock<Regex> = LazyLock::new(|| fre(r"\b(express\s*\(|Router\s*\()"));
static EXPRESS_CALL: LazyLock<Regex> = LazyLock::new(|| fre(r"^express\s*\("));
static EXPORT_DEFAULT: LazyLock<Regex> =
    LazyLock::new(|| fre(r"export\s+default\s+([A-Za-z_$][\w$]*)"));
static NAMED_ARG: LazyLock<Regex> =
    LazyLock::new(|| fre(r"^\s*,\s*(?:[\w$.]+\s*,\s*)*([A-Za-z_$][\w$]*)\s*\)"));
static INLINE_ID: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"^(\w+) (.*):(\d+)$").unwrap());

struct Call {
    receiver: String,
    verb: String,
    path: String,
    line: u32,
    end: usize,
    handler: Option<String>,
}

/// A router or app: its name in a file.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Node {
    file: String,
    name: String,
}

/// `prefix` None: mounted under a path that is not a constant.
struct Mount {
    parent: Node,
    child: Node,
    prefix: Option<String>,
}

type Routers = BTreeMap<String, BTreeSet<String>>;

fn is_js_ext(path: &str) -> bool {
    let Some(dot) = path.rfind('.') else {
        return false;
    };
    let ext = &path[dot + 1..];
    let ext = ext.strip_prefix(['c', 'm']).unwrap_or(ext);
    matches!(ext, "js" | "jsx" | "ts" | "tsx")
}

pub struct Express;

impl Framework for Express {
    fn id(&self) -> &'static str {
        "express"
    }

    fn detect(&self, files: &ParsedFiles) -> bool {
        files
            .sources
            .iter()
            .any(|(f, text)| is_js_ext(f) && DETECT.is_match(text).unwrap_or(false))
    }

    fn routes(&self, files: &ParsedFiles) -> Vec<GRoute> {
        let repo = Repo::new(files);
        let parsed: BTreeSet<&str> = repo.paths.iter().copied().collect();
        let mut routers = Routers::new();
        // `express()` apps keep their local path; a `Router()` needs a recognised mount
        let mut apps: HashSet<Node> = HashSet::new();
        for file in repo.ts_paths().filter(|f| is_js_ext(f)) {
            let decls = all_caps(&ROUTER_DECL, repo.read(file));
            for d in &decls {
                if EXPRESS_CALL.is_match(&d[2]).unwrap_or(false) {
                    apps.insert(Node {
                        file: file.to_string(),
                        name: d[1].to_string(),
                    });
                }
            }
            if !decls.is_empty() {
                routers.insert(
                    file.to_string(),
                    decls.iter().map(|d| d[1].to_string()).collect(),
                );
            }
        }
        let mounts = mounts_of(&repo, &routers, &parsed);
        let prefixes_of = |node: &Node| prefixes(&mounts, &apps, node, 0);

        let mut routes = Vec::new();
        for (file, names) in &routers {
            let text = repo.read(file);
            let mut calls: Vec<Call> = all_caps(&VERB_CALL, text)
                .iter()
                .filter(|m| names.contains(&m[1]))
                .map(|m| Call {
                    receiver: m[1].to_string(),
                    verb: m[2].to_string(),
                    path: group(m, 4)
                        .or_else(|| group(m, 5))
                        .unwrap_or("")
                        .to_string(),
                    line: line_at(text, m.get(0).unwrap().start()),
                    end: m.get(0).unwrap().end(),
                    handler: None,
                })
                .collect();
            for (id, verb, path, line) in inline_handlers(&repo, file) {
                // the last inline function of a call is the handler, earlier ones middleware
                if let Some(call) = calls
                    .iter_mut()
                    .rev()
                    .find(|c| c.verb == verb && c.path == path && c.line <= line)
                {
                    call.handler = Some(id);
                }
            }
            for call in &calls {
                let after = &text[call.end..floor_boundary(text, call.end + 300)];
                let Some(handler) = call
                    .handler
                    .clone()
                    .or_else(|| named_handler(&repo, file, after, &parsed))
                else {
                    continue;
                };
                for prefix in prefixes_of(&Node {
                    file: file.clone(),
                    name: call.receiver.clone(),
                }) {
                    let Some(prefix) = prefix else { continue };
                    routes.push(GRoute {
                        verb: call.verb.to_uppercase(),
                        path: normalize(&join(&[&prefix, &call.path])),
                        handler: handler.clone(),
                        framework: "express".into(),
                    });
                }
            }
        }
        dedupe(routes)
    }
}

fn floor_boundary(text: &str, index: usize) -> usize {
    let mut i = index.min(text.len());
    while !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn prefixes(
    mounts: &[Mount],
    apps: &HashSet<Node>,
    node: &Node,
    depth: usize,
) -> Vec<Option<String>> {
    let parents: Vec<&Mount> = mounts.iter().filter(|m| m.child == *node).collect();
    if parents.is_empty() {
        return vec![apps.contains(node).then(String::new)];
    }
    if depth >= MAX_DEPTH {
        return vec![None];
    }
    parents
        .iter()
        .flat_map(|m| {
            prefixes(mounts, apps, &m.parent, depth + 1)
                .into_iter()
                .map(|p| p.zip(m.prefix.as_deref()).map(|(p, own)| join(&[&p, own])))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn mounts_of(repo: &Repo, routers: &Routers, files: &BTreeSet<&str>) -> Vec<Mount> {
    let mut mounts = Vec::new();
    for (file, names) in routers {
        let text = repo.read(file);
        let mut add = |parent: &str, child: &str, prefix: Option<&str>| {
            let node = if names.contains(parent) {
                router_named(repo, file, child, routers, files)
            } else {
                None
            };
            if let Some(child) = node {
                mounts.push(Mount {
                    parent: Node {
                        file: file.clone(),
                        name: parent.to_string(),
                    },
                    child,
                    prefix: prefix.map(str::to_string),
                });
            }
        };
        for m in all_caps(&MOUNT_CONST, text) {
            add(
                &m[1],
                &m[5],
                Some(group(&m, 3).or_else(|| group(&m, 4)).unwrap_or("")),
            );
        }
        for m in all_caps(&MOUNT_BARE, text) {
            add(&m[1], &m[2], Some(""));
        }
        for m in all_caps(&MOUNT_DYNAMIC, text) {
            add(&m[1], &m[2], None);
        }
    }
    mounts
}

/// The router `name` refers to in `file`: declared there, or imported from a file that declares one.
fn router_named(
    repo: &Repo,
    file: &str,
    name: &str,
    routers: &Routers,
    files: &BTreeSet<&str>,
) -> Option<Node> {
    if routers.get(file).is_some_and(|n| n.contains(name)) {
        return Some(Node {
            file: file.to_string(),
            name: name.to_string(),
        });
    }
    for imp in repo.imports_in(file) {
        let named = imp.names.iter().any(|n| n == name);
        if !named && imp.default.as_deref() != Some(name) {
            continue;
        }
        let Some(target) = resolve_spec(file, &imp.spec, files) else {
            continue;
        };
        let Some(declared) = routers.get(&target) else {
            continue;
        };
        if named && declared.contains(name) {
            return Some(Node {
                file: target,
                name: name.to_string(),
            });
        }
        if imp.default.as_deref() == Some(name) {
            let exported = first_caps(&EXPORT_DEFAULT, repo.read(&target))
                .and_then(|c| group(&c, 1).map(str::to_string));
            return match exported {
                Some(e) if declared.contains(&e) => Some(Node {
                    file: target,
                    name: e,
                }),
                _ if declared.len() == 1 => declared.iter().next().map(|n| Node {
                    file: target.clone(),
                    name: n.clone(),
                }),
                _ => None,
            };
        }
    }
    None
}

/// Inline handlers the TypeScript parser made symbols for: `<file>#<module>.get /x:12` as (id, verb, path, line).
fn inline_handlers(repo: &Repo, file: &str) -> Vec<(String, String, String, u32)> {
    let prefix = format!("{file}#<module>.");
    repo.symbols
        .iter()
        .filter(|s| s.file == file)
        .filter_map(|s| {
            let hit = INLINE_ID.captures(s.id.strip_prefix(&prefix)?)?;
            Some((
                s.id.clone(),
                hit[1].to_string(),
                hit[2].to_string(),
                hit[3].parse().ok()?,
            ))
        })
        .collect()
}

/// `router.get("/x", auth, listUsers)`: the last argument when it is a plain identifier of this file or an import.
fn named_handler(repo: &Repo, file: &str, after: &str, files: &BTreeSet<&str>) -> Option<String> {
    let name = first_caps(&NAMED_ARG, after).and_then(|c| group(&c, 1).map(str::to_string))?;
    let own = format!("{file}#{name}");
    if repo.has_symbol(&own) {
        return Some(own);
    }
    for imp in repo.imports_in(file) {
        if !imp.names.contains(&name) && imp.default.as_deref() != Some(name.as_str()) {
            continue;
        }
        let id = resolve_spec(file, &imp.spec, files).map(|t| format!("{t}#{name}"));
        if let Some(id) = id.filter(|id| repo.has_symbol(id)) {
            return Some(id);
        }
    }
    None
}

fn dedupe(routes: Vec<GRoute>) -> Vec<GRoute> {
    let mut seen = HashSet::new();
    routes
        .into_iter()
        .filter(|r| seen.insert(format!("{} {} {}", r.verb, r.path, r.handler)))
        .collect()
}
