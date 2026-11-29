//! plugin/core/bash-rules.ts: Claude Code's own Bash permission rules (deny/ask), read from settings so the sandbox never routes a
//! rule-bound command around them.
use crate::repo::{real_path, root_of_dir};
use regex::Regex;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BashRule {
    Deny,
    Ask,
}

fn rules_in(file: &Path, kind: &str) -> Vec<String> {
    let Some(v) = std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    else {
        return vec![];
    };
    match v.get("permissions").and_then(|p| p.get(kind)) {
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(|r| r.as_str().map(String::from))
            .collect(),
        _ => vec![],
    }
}

/// The pattern inside `Bash(...)`; "" for a bare `Bash` (every command); None when the rule is for another tool.
fn pattern_of(rule: &str) -> Option<String> {
    let r = rule.trim();
    if r == "Bash" {
        return Some(String::new());
    }
    let inner = r.strip_prefix("Bash(")?.strip_suffix(')')?.trim();
    (!inner.is_empty()).then(|| inner.to_string())
}

fn matches(pattern: &str, text: &str) -> bool {
    if pattern.is_empty() {
        return true;
    }
    if let Some(prefix) = pattern.strip_suffix(":*") {
        return text == prefix
            || text
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with(' '));
    }
    if !pattern.contains('*') {
        return text == pattern;
    }
    let body: Vec<String> = pattern.split('*').map(regex::escape).collect();
    Regex::new(&format!("(?s)^{}$", body.join(".*"))).is_ok_and(|re| re.is_match(text))
}

/// Trims, collapses white space and drops the quotes around a leading quoted run (`"git" push` -> `git push`).
fn normalise(s: &str) -> String {
    static WS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
    let collapsed = WS.replace_all(s.trim(), " ").into_owned();
    let mut chars = collapsed.chars();
    if let Some(q @ ('"' | '\'')) = chars.next() {
        let rest = chars.as_str();
        if let Some(end) = rest.find(['"', '\'']) {
            if rest[end..].starts_with(q) {
                return format!("{}{}", &rest[..end], &rest[end + 1..]);
            }
        }
    }
    collapsed
}

/// Splits on `&&`, `||`, `|&`, `;`, `|`, `&` and newlines (the regex alternation of the TS, in its order).
fn segments(command: &str) -> Vec<&str> {
    static SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&&|\|\||\|&|;|\||&|\n").unwrap());
    SPLIT.split(command).collect()
}

/// "deny" or "ask" when a Bash rule in the user's or the repo's settings covers the command or one of its `&& || ; | &` segments (deny
/// wins); else None. User rules come from every user settings file of this process's environment and `home`
/// ([ctxhub_core::config::claude_user_settings_files]: CLAUDE_SETTINGS_PATH, $CLAUDE_CONFIG_DIR/settings.json, ~/.claude/settings.json).
/// Project rules come from `project_dir` (the bridge's start directory) when given, otherwise from the repo around `cwd`.
pub fn bash_rule_for(
    command: &str,
    cwd: &Path,
    home: &Path,
    project_dir: Option<&Path>,
) -> Option<BashRule> {
    let mut files: Vec<PathBuf> =
        ctxhub_core::config::claude_user_settings_files(&|k| std::env::var(k).ok(), home);
    let mut roots: Vec<PathBuf> = vec![];
    match project_dir {
        Some(pd) => {
            for r in [Some(real_path(pd)), root_of_dir(pd)].into_iter().flatten() {
                if !roots.contains(&r) {
                    roots.push(r);
                }
            }
        }
        None => roots.extend(root_of_dir(cwd)),
    }
    for root in &roots {
        files.push(root.join(".claude").join("settings.json"));
        files.push(root.join(".claude").join("settings.local.json"));
    }
    let candidates: Vec<String> = std::iter::once(command)
        .chain(segments(command))
        .map(normalise)
        .filter(|c| !c.is_empty())
        .collect();
    for (kind, name) in [(BashRule::Deny, "deny"), (BashRule::Ask, "ask")] {
        for file in &files {
            for rule in rules_in(file, name) {
                if let Some(pattern) = pattern_of(&rule) {
                    if candidates.iter().any(|c| matches(&pattern, c)) {
                        return Some(kind);
                    }
                }
            }
        }
    }
    None
}
