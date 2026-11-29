//! Which repo-relative paths are indexable (mirrors `engine/walk.ts`).

use crate::lang;
use anyhow::{Context, Result};
use ctxhub_core::config::CtxhubConfig;
use regex::Regex;
use std::path::Path;
use std::sync::LazyLock;

/// Every extension of a registered language, plus the non-code kinds the index also reads.
pub static EXTENSIONS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut v: Vec<&'static str> = lang::all()
        .iter()
        .flat_map(|l| l.exts.iter().copied())
        .collect();
    v.extend([".sql", ".md", ".repx"]);
    v.sort_unstable();
    v.dedup();
    v
});

const TS_BUILD_DIRS: [&str; 3] = ["node_modules", "dist", ".next"];

/// Declaration files and TypeScript under dependency or build-output folders are never source.
fn is_typescript_noise(rel: &str) -> bool {
    if !(rel.ends_with(".ts") || rel.ends_with(".tsx")) {
        return false;
    }
    if rel.ends_with(".d.ts") {
        return true;
    }
    let mut parts = rel.split('/').collect::<Vec<_>>();
    parts.pop();
    parts.iter().any(|d| TS_BUILD_DIRS.contains(d))
}

/// True when a repo-relative posix path has an indexable extension and is not TypeScript noise.
pub fn is_indexable(rel: &str) -> bool {
    EXTENSIONS.iter().any(|x| rel.ends_with(x)) && !is_typescript_noise(rel)
}

/// A glob as a regex source: `*` and `?` stay inside a path segment, `**` crosses segments, `{a,b}` alternates.
fn glob_source(pattern: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let (mut out, mut braces, mut i) = (String::new(), 0usize, 0usize);
    while i < chars.len() {
        match chars[i] {
            '*' if chars.get(i + 1) == Some(&'*') => {
                if (i == 0 || chars[i - 1] == '/') && chars.get(i + 2) == Some(&'/') {
                    out.push_str("(?:.*/)?");
                    i += 2;
                } else {
                    out.push_str(".*");
                    i += 1;
                }
            }
            '*' => out.push_str("[^/]*"),
            '?' => out.push_str("[^/]"),
            '[' => match chars[i + 1..]
                .iter()
                .position(|c| *c == ']')
                .filter(|p| *p > 0)
            {
                Some(len) => {
                    let class: String = chars[i + 1..i + 1 + len].iter().collect();
                    let class = class
                        .strip_prefix('!')
                        .map_or(class.clone(), |rest| format!("^{rest}"));
                    out.push_str(&format!("[{}]", class.replace('\\', "\\\\")));
                    i += len + 1;
                }
                None => out.push_str("\\["),
            },
            '{' => {
                braces += 1;
                out.push_str("(?:");
            }
            '}' if braces > 0 => {
                braces -= 1;
                out.push(')');
            }
            ',' if braces > 0 => out.push('|'),
            '\\' => {
                i += 1;
                if let Some(c) = chars.get(i) {
                    out.push_str(&regex::escape(&c.to_string()));
                }
            }
            c => out.push_str(&regex::escape(&c.to_string())),
        }
        i += 1;
    }
    out
}

pub type Matcher = Box<dyn Fn(&str) -> bool + Send + Sync>;

/// Exclude patterns are gitignore-like: a pattern with no `/` matches the file name at any depth;
/// a pattern with `/` matches the repo-relative path, and also under any parent directory.
pub fn compile_exclude(patterns: &[String]) -> Matcher {
    let matchers: Vec<(bool, Regex)> = patterns
        .iter()
        .filter_map(|p| {
            let re = if p.contains('/') {
                format!("^(?:(?:.*/)?{})$", glob_source(p))
            } else {
                format!("^(?:{})$", glob_source(p))
            };
            Regex::new(&re).ok().map(|r| (p.contains('/'), r))
        })
        .collect();
    Box::new(move |rel| {
        matchers.iter().any(|(path_pattern, re)| {
            re.is_match(if *path_pattern {
                rel
            } else {
                rel.rsplit('/').next().unwrap_or(rel)
            })
        })
    })
}

/// Repo-relative posix paths of indexable files (every file with `all_extensions`), sorted ascending.
pub fn walk(repo_root: &Path, cfg: &CtxhubConfig, all_extensions: bool) -> Result<Vec<String>> {
    let excluded = compile_exclude(&cfg.exclude);
    let mut out = Vec::new();
    visit(repo_root, "", &excluded, all_extensions, &mut out)?;
    out.sort();
    Ok(out)
}

fn visit(
    root: &Path,
    rel: &str,
    excluded: &Matcher,
    all_extensions: bool,
    out: &mut Vec<String>,
) -> Result<()> {
    let dir = root.join(rel);
    for entry in
        std::fs::read_dir(&dir).with_context(|| format!("cannot read {}", dir.display()))?
    {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let child = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        let kind = entry.file_type()?;
        if kind.is_dir() {
            // a directory is pruned when a file directly inside it would be excluded (e.g. "bin/**")
            if excluded(&child) || excluded(&format!("{child}/x")) {
                continue;
            }
            visit(root, &child, excluded, all_extensions, out)?;
        } else if kind.is_file() && (all_extensions || is_indexable(&child)) && !excluded(&child) {
            out.push(child);
        }
    }
    Ok(())
}
