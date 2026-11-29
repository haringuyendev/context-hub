//! Hints at the point of action (src/hint.ts): the index lines for one symbol name, the decision or avoid line for a file, and the
//! fix commands earlier sessions used after an error. Pointers only, never code; a hint is read by every signed-in role, except the
//! ones that read the session log (dev and admin).
use crate::auth::User;
use crate::handoff::{error_line_of, is_check_command};
use crate::queries::common::{find_project, select_states};
use crate::queries::flows::has_graph;
use crate::sessions::can_read_sessions;
use anyhow::Result;
use regex::Regex;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::LazyLock;

/// Entries per list.
pub const HINT_LIST_MAX: usize = 5;
/// Longest name the hint looks up.
pub const HINT_NAME_MAX: usize = 200;
/// Longest line of the file hint, in bytes.
pub const FILE_LINE_BYTES: usize = 480;
/// Longest error line the hub reads.
pub const ERROR_LINE_MAX: usize = 500;
/// Fix commands offered after one failure.
pub const FIX_MAX: usize = 2;
const MIN_SESSIONS_FOR_CHECK: usize = 2;
const MAX_COMMAND_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NameHint {
    pub name: String,
    pub callers: Vec<String>,
    pub callees: Vec<String>,
    pub flows: Vec<String>,
}

pub struct NameQuery<'a> {
    pub project: &'a str,
    pub repo: &'a str,
    pub name: &'a str,
}

/// Index lines for one symbol name in the latest submission of `q.repo`: who calls it, what it calls and the flows it sits on, each at most
/// 5 as `name (file:line)`. Null for an unknown project, repo or name, a submission without a graph, or a name with nothing around it.
/// Any signed-in user may ask, as for the other read routes.
pub fn hint_for_name(c: &Connection, _user: &User, q: &NameQuery) -> Result<Option<NameHint>> {
    if q.name.is_empty() || q.name.chars().count() > HINT_NAME_MAX {
        return Ok(None);
    }
    let Some(project) = find_project(c, q.project)? else {
        return Ok(None);
    };
    let Some(state) = select_states(c, &project, None)?
        .into_iter()
        .find(|s| s.repo == q.repo)
    else {
        return Ok(None);
    };
    if !has_graph(c, &state.rsk)? {
        return Ok(None);
    }
    let ids: Vec<i64> = {
        let mut st = c.prepare(
            "SELECT n.id FROM node n WHERE n.rsk = ?1 AND n.kind = 'symbol' AND substr(n.key, 1, 10) <> 'discovery:' AND n.name = ?2 COLLATE NOCASE LIMIT 50",
        )?;
        let rows = st.query_map(params![state.rsk, q.name], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    if ids.is_empty() {
        return Ok(None);
    }
    let ids = serde_json::to_string(&ids)?;
    let at = |file: Option<String>, line: Option<i64>| {
        format!(
            "{}:{}",
            file.unwrap_or_default(),
            line.map(|l| l.to_string()).unwrap_or_default()
        )
    };
    let neighbours = |from: &str, to: &str| -> Result<Vec<String>> {
        let mut st = c.prepare(&format!(
            "SELECT DISTINCT s.qualified, s.name, s.file, s.line FROM edge e JOIN node s ON s.id = e.{to}
             WHERE s.rsk = ?1 AND e.kind = 'calls' AND e.{from} IN (SELECT value FROM json_each(?2)) AND e.{to} NOT IN (SELECT value FROM json_each(?2))
             ORDER BY s.file, s.line LIMIT {HINT_LIST_MAX}"
        ))?;
        let rows = st.query_map(params![state.rsk, ids], |r| {
            let (qualified, name): (Option<String>, Option<String>) = (r.get(0)?, r.get(1)?);
            let label = qualified
                .filter(|q| !q.is_empty())
                .or(name)
                .unwrap_or_default();
            Ok(format!("{label} ({})", at(r.get(2)?, r.get(3)?)))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    };
    let callers = neighbours("dst", "src")?;
    let callees = neighbours("src", "dst")?;
    let flows: Vec<String> = {
        let mut st = c.prepare(&format!(
            "SELECT DISTINCT f.key, f.name, s.file, s.line FROM node f
               JOIN edge st ON st.src = f.id AND st.kind = 'step'
               LEFT JOIN node s ON s.rsk = f.rsk AND s.kind = 'symbol' AND s.key = json_extract(f.attrs, '$.entry')
             WHERE f.rsk = ?1 AND f.kind = 'flow' AND st.dst IN (SELECT value FROM json_each(?2)) ORDER BY f.key LIMIT {HINT_LIST_MAX}"
        ))?;
        let rows = st.query_map(params![state.rsk, ids], |r| {
            let (label, file, line): (Option<String>, Option<String>, Option<i64>) =
                (r.get(1)?, r.get(2)?, r.get(3)?);
            let label = label.unwrap_or_default();
            Ok(match file.filter(|f| !f.is_empty()) {
                Some(f) => format!("{label} ({})", at(Some(f), line)),
                None => label,
            })
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    if callers.is_empty() && callees.is_empty() && flows.is_empty() {
        return Ok(None);
    }
    Ok(Some(NameHint {
        name: q.name.to_string(),
        callers,
        callees,
        flows,
    }))
}

/// `s` cut to at most `max` bytes, with an ellipsis when it was cut.
fn cut_to(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut out = String::new();
    for ch in s.chars() {
        if out.len() + ch.len_utf8() > max.saturating_sub(3) {
            break;
        }
        out.push(ch);
    }
    out.push('…');
    out
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---- destructive commands: never offered ----

/// Words of a shell line split at `| && || ; ( ) newline` outside quotes; a quoted string is one word.
fn shell_segments(text: &str) -> Vec<Vec<String>> {
    fn end(out: &mut [Vec<String>], word: &mut String, has: &mut bool) {
        if *has {
            if let Some(last) = out.last_mut() {
                last.push(std::mem::take(word));
            }
        }
        word.clear();
        *has = false;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<Vec<String>> = vec![Vec::new()];
    let (mut word, mut has, mut quote) = (String::new(), false, None::<char>);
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
        } else if matches!(ch, '\n' | '|' | ';' | '&' | '(' | ')' | '`') {
            end(&mut out, &mut word, &mut has);
            if out.last().is_some_and(|l| !l.is_empty()) {
                out.push(Vec::new());
            }
        } else if ch.is_whitespace() {
            end(&mut out, &mut word, &mut has);
        } else {
            word.push(ch);
            has = true;
        }
        i += 1;
    }
    end(&mut out, &mut word, &mut has);
    out.into_iter().filter(|s| !s.is_empty()).collect()
}

const SQL_CLIENTS: [&str; 5] = ["sqlite3", "psql", "sqlcmd", "mysql", "mariadb"];
const WRAPPERS: [&str; 11] = [
    "powershell",
    "pwsh",
    "sudo",
    "env",
    "time",
    "nice",
    "nohup",
    "command",
    "exec",
    "xargs",
    "builtin",
];
const PROGRAM_RUNNERS: [&str; 9] = [
    "powershell",
    "pwsh",
    "sh",
    "bash",
    "zsh",
    "dash",
    "eval",
    "watch",
    "ssh",
];
const REMOTE_RUNNERS: [&str; 6] = ["docker", "podman", "kubectl", "oc", "ssh", "nsenter"];
/// Flags of `git` that take the next word as their value.
const GIT_VALUE_OPTS: [&str; 6] = [
    "-C",
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--exec-path",
];

static SQL_DESTRUCTIVE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?-u:\b)(?:drop\s+(?:table|database|schema)(?-u:\b)|truncate(?:\s+table)?\s+\S|delete\s+from(?-u:\b))").unwrap()
});

fn base(w: &str) -> &str {
    w.rsplit('/').next().unwrap_or(w)
}

fn has_short_flag(w: &str, letters: &str) -> bool {
    let Some(rest) = w.strip_prefix('-') else {
        return false;
    };
    !rest.is_empty()
        && rest.chars().all(|c| c.is_ascii_alphabetic())
        && rest.chars().any(|c| letters.contains(c))
}

/// Options of a wrapper that take the next word as their value (`sudo -u postgres psql`).
fn wrapper_value_opts(wrapper: &str) -> &'static [&'static str] {
    match wrapper {
        "sudo" => &["-u", "-g", "-h", "-p", "-C", "-D", "-R", "-T", "-U"],
        "env" => &["-u", "-C", "-S"],
        "nice" => &["-n"],
        "xargs" => &["-n", "-I", "-L", "-P", "-d", "-E", "-s", "-a"],
        _ => &[],
    }
}

fn is_assignment(w: &str) -> bool {
    static ASSIGN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*=").unwrap());
    ASSIGN.is_match(w)
}

/// Index of the command word of a segment: past env assignments, wrappers (sudo, env, time ...) and their options.
fn command_index(words: &[String]) -> usize {
    let mut i = 0;
    loop {
        while i < words.len() && is_assignment(&words[i]) {
            i += 1;
        }
        if i < words.len() && WRAPPERS.contains(&base(&words[i])) {
            let values = wrapper_value_opts(base(&words[i]));
            i += 1;
            while i < words.len() && words[i].starts_with('-') {
                i += if values.contains(&words[i].as_str()) {
                    2
                } else {
                    1
                };
            }
        } else {
            return i;
        }
    }
}

/// True when the segment runs a SQL client: as its command word, or behind docker/kubectl exec or ssh.
fn runs_sql_client(words: &[String]) -> bool {
    let i = command_index(words);
    let cmd = words
        .get(i)
        .map_or(String::new(), |w| base(w).to_lowercase());
    if SQL_CLIENTS.contains(&cmd.as_str()) {
        return true;
    }
    REMOTE_RUNNERS.contains(&cmd.as_str())
        && words.iter().skip(i + 1).any(|w| {
            SQL_CLIENTS.contains(
                &base(w.split_whitespace().next().unwrap_or(""))
                    .to_lowercase()
                    .as_str(),
            )
        })
}

fn destructive_segment(words: &[String]) -> bool {
    let i = command_index(words);
    let cmd = words
        .get(i)
        .map_or(String::new(), |w| base(w).to_lowercase());
    let rest: &[String] = words.get(i + 1..).unwrap_or(&[]);
    let has = |s: &str| rest.iter().any(|w| w == s);
    match cmd.as_str() {
        "rm" => {
            return rest
                .iter()
                .any(|w| w == "--recursive" || has_short_flag(w, "rR"))
        }
        "find" => {
            return rest.iter().enumerate().any(|(k, w)| {
                w == "-delete"
                    || ((w == "-exec" || w == "-execdir" || w == "-ok")
                        && matches!(
                            base(rest.get(k + 1).map_or("", String::as_str)),
                            "rm" | "rmdir" | "unlink" | "shred"
                        ))
            })
        }
        // as a command word only: `grep truncate` is a search
        "truncate" | "shred" => return true,
        "rmdir" | "rd" | "del" | "erase" => {
            return rest.iter().any(|w| w.eq_ignore_ascii_case("/s"))
        }
        "remove-item" | "ri" => {
            return rest.iter().any(|w| {
                let l = w.to_ascii_lowercase();
                l.len() >= 2 && l.starts_with("-r") && "-recurse".starts_with(l.as_str())
            })
        }
        "dotnet" => return has("ef") && has("database") && has("drop"),
        "git" => {}
        _ => return false,
    }
    let mut j = 0;
    while j < rest.len() && rest[j].starts_with('-') {
        j += if GIT_VALUE_OPTS.contains(&rest[j].as_str()) {
            2
        } else {
            1
        };
    }
    let sub = rest.get(j).map(String::as_str);
    let args: &[String] = rest.get(j + 1..).unwrap_or(&[]);
    match sub {
        Some("merge") | Some("restore") => true,
        Some("reset") => args.iter().any(|w| w == "--hard"),
        Some("push") => args.iter().any(|w| {
            w.starts_with("--force")
                || has_short_flag(w, "f")
                || w.starts_with('+')
                || (w.starts_with(':') && w.len() > 1)
                || w == "--mirror"
                || w == "--delete"
        }),
        Some("clean") => args
            .iter()
            .any(|w| w == "--force" || has_short_flag(w, "f")),
        Some("checkout") => {
            args.iter().any(|w| w == "." || w == "--force" || has_short_flag(w, "f"))
                // `-- <path>` throws away uncommitted changes
                || args.iter().position(|w| w == "--").is_some_and(|p| p + 1 < args.len())
        }
        Some("branch") => {
            args.iter().any(|w| has_short_flag(w, "D"))
                || (args
                    .iter()
                    .any(|w| w == "--delete" || has_short_flag(w, "d"))
                    && args
                        .iter()
                        .any(|w| w == "--force" || has_short_flag(w, "f")))
        }
        Some("stash") => args.first().is_some_and(|a| a == "drop" || a == "clear"),
        _ => false,
    }
}

/// True for a command (any line, any segment of its text) that merges, force-pushes, hard-resets or deletes recursively, in any flag
/// order and spelling (`--force-with-lease`, `-fu`, `rm -fr`, `rm -Rf`, `git -C x push -f`, behind `sudo` or `bash -c`).
pub fn is_destructive(text: &str) -> bool {
    if [
        "git merge",
        "git push --force",
        "git push -f",
        "git reset --hard",
        "rm -r",
    ]
    .iter()
    .any(|p| text.contains(p))
    {
        return true;
    }
    let segments = shell_segments(text);
    // SQL counts only when a SQL client runs it, not when the words sit in a grep pattern or a commit message
    if segments.iter().any(|s| runs_sql_client(s)) && SQL_DESTRUCTIVE.is_match(text) {
        return true;
    }
    // a script piped or redirected into a client (`cat x.sql | psql`, `mysql < x.sql`) cannot be read here: not offered
    let redirect = text
        .char_indices()
        .any(|(i, ch)| ch == '<' && !text[i + 1..].starts_with('('));
    if segments
        .iter()
        .enumerate()
        .any(|(k, seg)| runs_sql_client(seg) && (k > 0 || redirect))
    {
        return true;
    }
    for seg in &segments {
        if destructive_segment(seg) {
            return true;
        }
        // `bash -c "git push -f"`: the quoted program is a word of its own
        if PROGRAM_RUNNERS.contains(&base(seg.first().map_or("", String::as_str)))
            && seg
                .iter()
                .any(|w| w.chars().any(char::is_whitespace) && is_destructive(w))
        {
            return true;
        }
    }
    false
}

// ---- error signature ----

/// A quoted token this short, with no path separator and no digit, names the thing that failed (a module, a variable): it stays in the signature.
fn keep_quoted(inner: &str) -> String {
    if !inner.is_empty()
        && inner.chars().count() <= 40
        && !inner
            .chars()
            .any(|c| c == '\\' || c == '/' || c.is_ascii_digit())
    {
        format!(" {inner} ")
    } else {
        " ".to_string()
    }
}

/// An error line without what changes between runs: long or path-like quoted strings, paths, numbers, GUIDs and hex runs; a short quoted
/// name stays (lower case). One line, lower case, at most 120 characters. Empty for a generic line (`Build FAILED.`, an exit code, a stack
/// frame) and for a line with fewer than two meaningful words: those would match unrelated failures.
pub fn error_signature(line: &str) -> String {
    static QUOTED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#""([^"]*)"|'([^']*)'|`([^`]*)`"#).unwrap());
    static GUID: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)(?-u:\b)[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}(?-u:\b)",
        )
        .unwrap()
    });
    static PATH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\S*[\\/]\S*").unwrap());
    static FILE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?-u:\b)\S+\.(?:cs|ts|tsx|js|json|csproj|sln|md|yml|yaml|sql|dll|exe|lock)(?-u:\b)").unwrap()
    });
    static HEX0X: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)(?-u:\b)0x[0-9a-f]+(?-u:\b)").unwrap());
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9_]+").unwrap());
    static DIGITS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9]+").unwrap());
    static NON_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}]+").unwrap());
    if crate::handoff::is_generic_line(line) {
        return String::new();
    }
    let s = QUOTED.replace_all(line, |caps: &regex::Captures| {
        keep_quoted(
            caps.get(1)
                .or(caps.get(2))
                .or(caps.get(3))
                .map_or("", |m| m.as_str()),
        )
    });
    let s = GUID.replace_all(&s, " ");
    let s = PATH.replace_all(&s, " ");
    let s = FILE.replace_all(&s, " ");
    let s = HEX0X.replace_all(&s, " ");
    // a whole word of hex digits: six or more with a digit in it, or eight or more of a-f only
    let s = WORD.replace_all(&s, |caps: &regex::Captures| {
        let w = &caps[0];
        let hex = w.chars().all(|c| c.is_ascii_hexdigit());
        if hex
            && ((w.len() >= 6 && w.chars().any(|c| c.is_ascii_digit()))
                || (w.len() >= 8
                    && w.chars()
                        .all(|c| matches!(c.to_ascii_lowercase(), 'a'..='f'))))
        {
            " ".to_string()
        } else {
            w.to_string()
        }
    });
    let s = DIGITS.replace_all(&s, " ").to_lowercase();
    let sig = NON_WORD.replace_all(&s, " ").trim().to_string();
    if sig.split(' ').filter(|w| w.chars().count() >= 2).count() < 2 {
        return String::new();
    }
    sig.chars().take(120).collect::<String>().trim().to_string()
}

// ---- file line ----

struct KnowledgeRow {
    title: String,
    body: String,
    status: String,
    value: String,
}

fn first_line(body: &str) -> String {
    body.split('\n')
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .to_string()
}

/// The most specific active decision or rejected item that names the file or a folder above it: the file itself before a folder (the
/// nearest first), a rejected item before a decision, newest first.
fn knowledge_line(
    c: &Connection,
    project_id: i64,
    repo: &str,
    path: &str,
) -> Result<Option<String>> {
    let mut st = c.prepare(
        "SELECT k.title, k.body, k.kind, k.status, nr.value FROM knowledge k
           JOIN submissions s ON s.id = k.submission_id
           JOIN note_refs nr ON nr.submission_id = k.submission_id AND nr.kind = 'file' AND nr.repo IN (?2, '')
         WHERE k.project_id = ?1 AND k.repo IN (?2, '')
           AND ((k.status = 'active' AND k.kind = 'decision') OR k.status = 'rejected')
           AND k.version = (SELECT max(m.version) FROM knowledge m WHERE m.project_id = k.project_id AND m.repo = k.repo AND m.key = k.key)
         ORDER BY s.created_at DESC, s.id DESC",
    )?;
    let rows = st.query_map(params![project_id, repo], |r| {
        Ok(KnowledgeRow {
            title: r.get(0)?,
            body: r.get(1)?,
            status: r.get(3)?,
            value: r.get(4)?,
        })
    })?;
    let mut best: Option<(i64, KnowledgeRow)> = None;
    for row in rows {
        let row = row?;
        let reference = row.value.trim_end_matches('/').to_string();
        if reference.is_empty() {
            continue;
        }
        let exact = reference == path;
        if !exact && !path.starts_with(&format!("{reference}/")) {
            continue;
        }
        // lower wins; rows are newest first, so a tie keeps the newest
        let rank = (if exact {
            0
        } else {
            10 + (1000 - reference.chars().count() as i64)
        }) + i64::from(row.status != "rejected");
        if best.as_ref().is_none_or(|b| rank < b.0) {
            best = Some((rank, row));
        }
    }
    let Some((_, row)) = best else {
        return Ok(None);
    };
    let first = one_line(&first_line(&row.body));
    let title = one_line(&row.title);
    let dash = if !first.is_empty() && first != title {
        format!(" — {first}")
    } else {
        String::new()
    };
    let text = format!(
        "{}: {title}{dash}",
        if row.status == "rejected" {
            "tránh"
        } else {
            "quyết định"
        }
    );
    Ok(Some(cut_to(&text, FILE_LINE_BYTES)))
}

struct SessionCmd {
    id: i64,
    kind: String,
    text: Option<String>,
    file: Option<String>,
    exit_code: Option<i64>,
}

fn session_rows(c: &Connection, id: i64) -> Result<Vec<SessionCmd>> {
    let mut st = c.prepare("SELECT id, kind, text, file, exit_code FROM session_record WHERE session_id = ?1 ORDER BY id")?;
    let rows = st.query_map([id], |r| {
        Ok(SessionCmd {
            id: r.get(0)?,
            kind: r.get(1)?,
            text: r.get(2)?,
            file: r.get(3)?,
            exit_code: r.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// command -> (sessions that ran it, id of its last record)
type Tally = HashMap<String, (usize, i64)>;

fn top_of(tally: &Tally) -> Vec<(&String, &(usize, i64))> {
    let mut v: Vec<_> = tally.iter().collect();
    v.sort_by(|a, b| {
        b.1 .0
            .cmp(&a.1 .0)
            .then(b.1 .1.cmp(&a.1 .1))
            .then(a.0.cmp(b.0))
    });
    v
}

/// The check command (test, tsc, build, lint) that passed after the file's edit in the most of the earlier sessions that edited it (at least two).
fn check_line(c: &Connection, project_id: i64, repo: &str, path: &str) -> Result<Option<String>> {
    let sessions: Vec<i64> = {
        let mut st = c.prepare(
            "SELECT s.id FROM session s WHERE s.project_id = ?1 AND s.repo = ?2
               AND EXISTS (SELECT 1 FROM session_record r WHERE r.session_id = s.id AND r.kind = 'edit' AND r.file = ?3)",
        )?;
        let rows = st.query_map(params![project_id, repo, path], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    if sessions.len() < MIN_SESSIONS_FOR_CHECK {
        return Ok(None);
    }
    let mut tally = Tally::new();
    for id in sessions {
        let rows = session_rows(c, id)?;
        let Some(first_edit) = rows
            .iter()
            .find(|r| r.kind == "edit" && r.file.as_deref() == Some(path))
        else {
            continue;
        };
        let mut seen: Vec<String> = Vec::new();
        for r in &rows {
            if r.id <= first_edit.id || r.kind != "command" || r.exit_code != Some(0) {
                continue;
            }
            let Some(text) = r.text.as_deref().filter(|t| !t.is_empty()) else {
                continue;
            };
            let command = one_line(text.split('\n').next().unwrap_or(""));
            if command.is_empty()
                || command.chars().count() > MAX_COMMAND_CHARS
                || !is_check_command(&command)
                || is_destructive(text)
                || seen.contains(&command)
            {
                continue;
            }
            seen.push(command.clone());
            let t = tally.entry(command).or_insert((0, 0));
            t.0 += 1;
            t.1 = t.1.max(r.id);
        }
    }
    Ok(top_of(&tally).first().map(|(cmd, _)| {
        cut_to(
            &format!("lệnh kiểm đã đạt ở các phiên trước khi sửa file này: {cmd}"),
            FILE_LINE_BYTES,
        )
    }))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FileHint {
    pub line: String,
}

pub struct FileQuery<'a> {
    pub project: &'a str,
    pub repo: &'a str,
    pub file: &'a str,
}

/// One line (at most 480 bytes) for the first touch of a file: an active decision or a rejected item ("tránh: ...") that names the file
/// or a folder above it, else (dev and admin only, since it reads the session log) the check command that passed after the file's edit
/// in at least two earlier sessions. None when there is nothing specific.
pub fn hint_for_file(c: &Connection, user: &User, q: &FileQuery) -> Result<Option<FileHint>> {
    let path = q.file.strip_prefix("./").unwrap_or(q.file);
    if path.is_empty() || path.chars().count() > 500 {
        return Ok(None);
    }
    let Some(project) = find_project(c, q.project)? else {
        return Ok(None);
    };
    let line = match knowledge_line(c, project.id, q.repo, path)? {
        Some(l) => Some(l),
        None if can_read_sessions(user) => check_line(c, project.id, q.repo, path)?,
        None => None,
    };
    Ok(line.map(|line| FileHint { line }))
}

// ---- error line ----

/// Package-manager subcommands that restore, build, check or run the project.
const PM_SAFE: [&str; 11] = [
    "install",
    "i",
    "add",
    "ci",
    "test",
    "build",
    "lint",
    "format",
    "fmt",
    "typecheck",
    "check",
];
/// The scripts `<pm> run <script>` may name as a fix: builds, tests and checks only (an arbitrary script may deploy or drop data).
const RUN_SCRIPTS: [&str; 6] = ["build", "test", "lint", "typecheck", "check", "format"];
const PACKAGE_MANAGERS: [&str; 4] = ["bun", "npm", "pnpm", "yarn"];
const DIRECT_TOOLS: [&str; 7] = [
    "tsc", "eslint", "prettier", "jest", "vitest", "pytest", "biome",
];

fn run_script_ok(script: Option<&str>) -> bool {
    static SCOPED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(test|build|lint):[A-Za-z0-9_:.-]+$").unwrap());
    script.is_some_and(|s| RUN_SCRIPTS.contains(&s) || SCOPED.is_match(s))
}

/// Per-tool subcommands that restore, build, check or run; anything else (publish, remove, down...) is not offered.
fn tool_safe(tool: &str) -> Option<&'static [&'static str]> {
    Some(match tool {
        "dotnet" => &["restore", "build", "test", "format", "clean"],
        "cargo" => &["build", "test", "check", "run", "fmt", "clippy", "fetch"],
        "go" => &["build", "test", "vet", "run", "generate", "fmt"],
        "mvn" => &["test", "compile", "package", "verify", "install", "clean"],
        "gradle" => &["test", "build", "assemble", "check", "clean"],
        "make" => &[
            "build",
            "test",
            "check",
            "all",
            "lint",
            "setup",
            "bootstrap",
            "deps",
            "restore",
            "install",
            "fmt",
            "format",
        ],
        _ => return None,
    })
}

/// One shell segment that only restores, installs, builds, formats, checks, migrates up or runs tests or the app.
fn fix_segment(words: &[String]) -> bool {
    let Some(first) = words.first() else {
        return false;
    };
    let tool = base(first);
    let sub = words.get(1).map(String::as_str);
    let (third, fourth) = (
        words.get(2).map(String::as_str),
        words.get(3).map(String::as_str),
    );
    if PACKAGE_MANAGERS.contains(&tool) && sub == Some("run") {
        return run_script_ok(third);
    }
    if is_check_command(&words.join(" "))
        && tool != "sudo"
        && !(tool == "dotnet" && sub == Some("run"))
    {
        return true;
    }
    if DIRECT_TOOLS.contains(&tool) {
        return true;
    }
    if (tool == "bunx" || tool == "npx") && sub.is_some() {
        return DIRECT_TOOLS.contains(&base(sub.unwrap_or("")));
    }
    if PACKAGE_MANAGERS.contains(&tool) {
        return match sub {
            None => matches!(tool, "bun" | "yarn" | "npm"),
            Some(s) => PM_SAFE.contains(&s),
        };
    }
    if tool == "dotnet" && sub == Some("ef") {
        return third == Some("database") && fourth == Some("update");
    }
    if tool == "dotnet" && sub == Some("tool") {
        return third == Some("restore");
    }
    if tool == "go" && sub == Some("mod") {
        return third == Some("download") || third == Some("tidy");
    }
    if let Some(safe) = tool_safe(tool) {
        return match sub {
            None => tool == "make",
            Some(s) => safe.contains(&s),
        };
    }
    false
}

/// True when every part of the command is a restore, install, build, check, test or app run: the only commands offered as a fix.
pub fn is_fix_command(command: &str) -> bool {
    static HIDDEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\$\(|`|[<>]|\|\s*(?:\S*/)?(?:sh|bash|zsh|dash)(?-u:\b)").unwrap()
    });
    static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""[^"]*"|'[^']*'"#).unwrap());
    static SEGMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&&|\|\||;|\|").unwrap());
    // command substitution, redirects and piping into a shell can hide anything behind an allowed word
    if HIDDEN.is_match(command) {
        return false;
    }
    let bare = QUOTED.replace_all(command, " ");
    let segments: Vec<Vec<String>> = SEGMENT
        .split(&bare)
        .map(|seg| {
            seg.split_whitespace()
                .filter(|w| !is_assignment(w))
                .map(String::from)
                .collect()
        })
        .collect();
    !segments.is_empty() && segments.iter().all(|s| fix_segment(s))
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ErrorHint {
    pub lines: Vec<String>,
    pub signature: String,
}

pub struct ErrorQuery<'a> {
    pub project: &'a str,
    pub repo: &'a str,
    pub error_line: &'a str,
}

/// Fix commands of earlier sessions for an error line (dev and admin only): in a session whose command failed with the same signature,
/// the command that ran right after its last such failure and passed, so the error did not come back. At most two, the most common
/// first; never a destructive command. `signature` is the key the plugin shows each line once under.
pub fn hint_for_error(c: &Connection, user: &User, q: &ErrorQuery) -> Result<Option<ErrorHint>> {
    if !can_read_sessions(user) {
        return Ok(None);
    }
    let line = one_line(q.error_line);
    if line.is_empty() || line.chars().count() > ERROR_LINE_MAX {
        return Ok(None);
    }
    let sig = error_signature(&line);
    if sig.is_empty() {
        return Ok(None);
    }
    let Some(project) = find_project(c, q.project)? else {
        return Ok(None);
    };
    let failed: Vec<i64> = {
        let mut st = c.prepare(
            "SELECT DISTINCT r.session_id FROM session_record r JOIN session s ON s.id = r.session_id
             WHERE s.project_id = ?1 AND s.repo = ?2 AND r.kind = 'command' AND r.exit_code IS NOT NULL AND r.exit_code != 0 AND instr(r.text, char(10)) > 0
             ORDER BY r.session_id",
        )?;
        let rows = st.query_map(params![project.id, q.repo], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let fails_with = |r: &SessionCmd| {
        r.exit_code.is_some_and(|e| e != 0)
            && r.text.as_deref().is_some_and(|t| {
                error_signature(
                    &error_line_of(&t.split('\n').skip(1).collect::<Vec<_>>().join("\n"))
                        .unwrap_or_default(),
                ) == sig
            })
    };
    let mut tally = Tally::new();
    for session_id in failed {
        let commands: Vec<SessionCmd> = session_rows(c, session_id)?
            .into_iter()
            .filter(|r| r.kind == "command" && r.text.as_deref().is_some_and(|t| !t.is_empty()))
            .collect();
        let Some(at) = commands.iter().rposition(&fails_with) else {
            continue;
        };
        let Some(fix) = commands.get(at + 1).filter(|f| f.exit_code == Some(0)) else {
            continue;
        };
        let fix_text = fix.text.as_deref().unwrap_or("");
        let command = one_line(fix_text.split('\n').next().unwrap_or(""));
        let failed_command = one_line(
            commands[at]
                .text
                .as_deref()
                .unwrap_or("")
                .split('\n')
                .next()
                .unwrap_or(""),
        );
        if command.is_empty()
            || command.chars().count() > MAX_COMMAND_CHARS
            || command == failed_command
            || !is_fix_command(&command)
            || is_destructive(fix_text)
        {
            continue;
        }
        let t = tally.entry(command).or_insert((0, 0));
        t.0 += 1;
        t.1 = t.1.max(fix.id);
    }
    let lines: Vec<String> = top_of(&tally)
        .into_iter()
        .take(FIX_MAX)
        .map(|(c, _)| c.clone())
        .collect();
    Ok((!lines.is_empty()).then_some(ErrorHint {
        lines,
        signature: sig,
    }))
}
