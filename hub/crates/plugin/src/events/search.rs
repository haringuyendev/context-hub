//! The name an agent's own search looks for (plugin/core/events/search.ts): grep, rg, git grep, find -name, Grep and Glob, and the hub
//! lookup (`on_search`) the hint after such a search is made of.
use std::collections::HashSet;
use std::sync::LazyLock;

const MIN_TERM: usize = 3;

/// Longest run of identifier characters (3 or more) in `text`; the first of equals.
fn longest_run(text: &str) -> Option<String> {
    let mut best: Option<&str> = None;
    for run in text.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
        let n = run.chars().count();
        if n >= MIN_TERM && best.is_none_or(|b| n > b.chars().count()) {
            best = Some(run);
        }
    }
    best.map(String::from)
}

/// `text` with every `open ... close` span replaced by one space (`[...]` and `{...}` of a pattern).
fn blank_spans(text: &str, open: char, close: char) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != open {
            out.push(c);
            continue;
        }
        let rest: String = chars.clone().collect();
        match rest.find(close) {
            Some(at) => {
                for _ in 0..rest[..at].chars().count() + 1 {
                    chars.next();
                }
                out.push(' ');
            }
            None => out.push(c),
        }
    }
    out
}

/// A backslash and the character after it become a space (`\\.` of a regex).
fn blank_escapes(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.clone().next().is_some_and(|n| n != '\n') {
            chars.next();
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}

/// The name in a regular expression: the longest literal run of 3 or more characters; None for a pure regex.
pub fn regex_term(pattern: &str) -> Option<String> {
    longest_run(&blank_escapes(&blank_spans(pattern, '[', ']')))
}

/// The name in a file glob (`*Prescription*.cs`): the longest literal run of 3 or more characters.
pub fn glob_term(glob: &str) -> Option<String> {
    longest_run(&blank_spans(&blank_spans(glob, '[', ']'), '{', '}'))
}

/// Words of a shell line split at `| && || ;` outside quotes; quotes and backslashes resolved.
fn segments(command: &str) -> Vec<Vec<String>> {
    let chars: Vec<char> = command.chars().collect();
    let mut out: Vec<Vec<String>> = vec![vec![]];
    let (mut word, mut has, mut quote) = (String::new(), false, None::<char>);
    let end_word = |out: &mut Vec<Vec<String>>, word: &mut String, has: &mut bool| {
        if *has {
            out.last_mut().unwrap().push(std::mem::take(word));
        }
        word.clear();
        *has = false;
    };
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else if ch == '\\' && q == '"' && i + 1 < chars.len() {
                i += 1;
                word.push(chars[i]);
            } else {
                word.push(ch);
            }
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
            has = true;
        } else if ch == '\\' && i + 1 < chars.len() {
            i += 1;
            word.push(chars[i]);
            has = true;
        } else if ch.is_whitespace() {
            end_word(&mut out, &mut word, &mut has); // a newline too: it is whitespace before it could be a separator
        } else if matches!(ch, '|' | ';' | '&') {
            end_word(&mut out, &mut word, &mut has);
            if !out.last().unwrap().is_empty() {
                out.push(vec![]);
            }
        } else {
            word.push(ch);
            has = true;
        }
        i += 1;
    }
    end_word(&mut out, &mut word, &mut has);
    out.into_iter().filter(|s| !s.is_empty()).collect()
}

const GREP_VALUE_SHORT: &str = "ABCmfdDe";
const RG_VALUE_SHORT: &str = "tTgABCmfjMe";
static GREP_VALUE_LONG: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    [
        "include",
        "exclude",
        "exclude-dir",
        "exclude-from",
        "label",
        "max-count",
        "context",
        "after-context",
        "before-context",
        "file",
        "regexp",
        "devices",
        "directories",
        "binary-files",
        "color",
        "colour",
        "type",
        "type-not",
        "glob",
        "iglob",
        "threads",
        "sort",
        "sortr",
        "pre",
        "path-separator",
        "max-depth",
        "max-columns",
        "replace",
        "encoding",
        "engine",
        "ignore-file",
        "type-add",
        "max-filesize",
        "maximum-line-length",
    ]
    .into_iter()
    .collect()
});
const WRAPPERS: [&str; 6] = ["sudo", "time", "nice", "env", "command", "builtin"];

/// The pattern a grep-like command (grep, egrep, fgrep, rg, ag, ack, git grep) searches for, as the regex it is.
fn grep_pattern(words: &[String], short: &str) -> Option<String> {
    let mut positional: Vec<&String> = vec![];
    let mut i = 0;
    while i < words.len() {
        let w = &words[i];
        if w == "--" {
            positional.extend(&words[i + 1..]);
            break;
        }
        if let Some(long) = w.strip_prefix("--") {
            let (name, val) = match long.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (long, None),
            };
            if name == "regexp" {
                return val.map(String::from).or_else(|| words.get(i + 1).cloned());
            }
            if val.is_none() && GREP_VALUE_LONG.contains(name) {
                i += 1;
            }
        } else if w.starts_with('-') && w.chars().count() > 1 {
            let cs: Vec<char> = w.chars().collect();
            for j in 1..cs.len() {
                if !short.contains(cs[j]) {
                    continue;
                }
                let attached: String = cs[j + 1..].iter().collect();
                let value = if attached.is_empty() {
                    words.get(i + 1).cloned()
                } else {
                    Some(attached.clone())
                };
                if cs[j] == 'e' {
                    return value;
                }
                if attached.is_empty() {
                    i += 1;
                }
                break;
            }
        } else {
            positional.push(w);
        }
        i += 1;
    }
    positional.first().map(|s| (*s).clone())
}

/// The glob after `-name`, `-iname` or `-path` of a `find`.
fn find_glob(words: &[String]) -> Option<String> {
    (0..words.len().saturating_sub(1))
        .find(|&i| {
            ["-name", "-iname", "-path", "-ipath", "-wholename"].contains(&words[i].as_str())
        })
        .map(|i| words[i + 1].clone())
}

fn is_env_assignment(w: &str) -> bool {
    let mut cs = w.chars();
    cs.next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && w.contains('=')
        && w.split('=')
            .next()
            .unwrap()
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The name in one command's words (env assignments and wrappers skipped), or None.
fn term_of(words: &[String]) -> Option<String> {
    let mut i = 0;
    while i < words.len() && (is_env_assignment(&words[i]) || WRAPPERS.contains(&words[i].as_str()))
    {
        i += 1;
    }
    if words.get(i).is_some_and(|w| w == "xargs") {
        i += 1;
        while words.get(i).is_some_and(|w| w.starts_with('-')) {
            i += 1;
        }
    }
    let base = words
        .get(i)
        .map(|w| w.rsplit('/').next().unwrap_or("").to_string())
        .unwrap_or_default();
    let rest = &words[(i + 1).min(words.len())..];
    match base.as_str() {
        "git" => {
            let mut k = 0;
            while k < rest.len() && rest[k].starts_with('-') {
                k += if rest[k] == "-C" || rest[k] == "-c" {
                    2
                } else {
                    1
                };
            }
            if rest.get(k).map(String::as_str) != Some("grep") {
                return None;
            }
            regex_term(&grep_pattern(&rest[k + 1..], GREP_VALUE_SHORT)?)
        }
        "grep" | "egrep" | "fgrep" | "zgrep" | "ag" | "ack" => {
            let p = grep_pattern(rest, GREP_VALUE_SHORT)?;
            if base == "fgrep" {
                longest_run(&p)
            } else {
                regex_term(&p)
            }
        }
        "rg" => regex_term(&grep_pattern(rest, RG_VALUE_SHORT)?),
        "find" => glob_term(&find_glob(rest)?),
        _ => None,
    }
}

/// The name a shell search command looks for (grep, rg, git grep, find -name, in a pipeline too); None when it is no search or its
/// pattern is shorter than 3 characters or a pure regex.
pub fn search_term(command: &str) -> Option<String> {
    segments(command).iter().find_map(|seg| term_of(seg))
}

use crate::adapters::{AgentAdapter, CanonicalEvent};
use crate::events::hub_get;
use crate::events::session_start::NO_SESSION;
use crate::frame::{frame_block, FrameLine};
use crate::journal::{load_journal, update_journal};
use crate::repo::{cached_context, real_path, root_of_dir};
use crate::session_log::SourceLabel;
use serde_json::Value;
use std::path::Path;

/// The hub gets this long; later, the agent's search goes on without a hint.
pub const HINT_BUDGET_MS: u64 = 150;
/// The whole block, frame included.
pub const HINT_BYTES: usize = 1024;

/// After an agent's own search (shell grep/rg/find, or the Grep and Glob tools), index lines for the searched name: callers, callees and
/// flows. The one hook path with a network call, held to 150 ms; no cached repo, no journal, a name already hinted in the session, no
/// match or a slow hub give None. Never touches the agent's command.
pub fn on_search(a: &AgentAdapter, input: &Value) -> Option<String> {
    if !a.tool_context() {
        return None; // nowhere to put the lines: no call
    }
    let term = a.search(input)?;
    let cwd = a.cwd(input);
    if cwd.is_empty() {
        return None;
    }
    let root = root_of_dir(&real_path(Path::new(&cwd)))?;
    let ctx = cached_context(&root)?; // the cache file alone: no git, no hub call to find the repo
    let session_id = Some(a.session_id(input))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| NO_SESSION.to_string());
    let key = format!("search:{}", term.to_lowercase());
    let journal = load_journal(&ctx, &session_id)?;
    if journal.injected.contains(&key) {
        return None;
    }
    let found = hub_get(
        "/api/hint",
        &[
            ("kind", "name"),
            ("project", &ctx.cfg.project),
            ("repo", &ctx.cfg.repo),
            ("q", &term),
        ],
        HINT_BUDGET_MS,
    )?;
    let name = found
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("undefined");
    let mut lines = vec![FrameLine::new(
        SourceLabel::Tool,
        format!("Chỉ mục cho \"{name}\":"),
    )];
    for (title, field) in [
        ("được gọi bởi", "callers"),
        ("gọi tới", "callees"),
        ("luồng", "flows"),
    ] {
        let list: Vec<&str> = found
            .get(field)
            .and_then(Value::as_array)
            .map(|l| l.iter().filter_map(Value::as_str).take(5).collect())
            .unwrap_or_default();
        if found
            .get(field)
            .and_then(Value::as_array)
            .is_some_and(|l| !l.is_empty())
        {
            lines.push(FrameLine::new(
                SourceLabel::Tool,
                format!("{title}: {}", list.join("; ")),
            ));
        }
    }
    if lines.len() == 1 {
        return None;
    }
    update_journal(&ctx, &session_id, |j| {
        if !j.injected.contains(&key) {
            j.injected.push(key.clone());
        }
    });
    Some(a.context(
        CanonicalEvent::Tool,
        &frame_block("search", &lines, HINT_BYTES),
        Some(input),
    ))
}
