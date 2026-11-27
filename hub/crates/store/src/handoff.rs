//! Handoff packet (src/handoff.ts): a deterministic (no LLM) summary of the latest stored session of a repo and branch, so a new
//! session can pick up where the last one stopped. It reads only the stored records, whose text already went through the secret
//! masker when it was ingested, and it never adds text of its own that came from outside the table.
use crate::auth::User;
use crate::queries::common::find_project;
use crate::reply::MAX_REPLY_BYTES;
use crate::sessions::{can_read_sessions, purge_if_due};
use crate::Store;
use anyhow::Result;
use fancy_regex::Regex as Fancy;
use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::json;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Fresh {
    Same,
    Changed,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Check {
    pub command: String,
    pub ok: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LastCommand {
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_line: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TailRecord {
    pub label: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Handoff {
    pub session: String,
    pub agent: String,
    pub repo: String,
    pub branch: String,
    pub captured_head: String,
    pub fresh: Fresh,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_request: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_request: Option<String>,
    pub standing: Vec<String>,
    pub decisions: Vec<String>,
    pub checks: Vec<Check>,
    pub files: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_command: Option<LastCommand>,
    pub tail: Vec<TailRecord>,
    pub more: String,
}

pub const STALE_LINE: &str = "kiểm lại, đừng tin ngay";
const STANDING_WORDS: [&str; 7] = ["luôn", "không được", "đừng", "từ giờ", "always", "never", "don't"];
const DECISION_WORDS: [&str; 5] = ["quyết định", "chọn", "decided", "chose", "instead of"];
const CHECK_TOOLS: [&str; 5] = ["test", "tsc", "build", "lint", "eslint"];
const RUNNERS: [&str; 16] = ["bun", "bunx", "npx", "npm", "pnpm", "yarn", "run", "exec", "dotnet", "cargo", "go", "make", "mvn", "gradle", "sudo", "time"];
const MAX_FILES: usize = 5;
const MAX_TAIL: usize = 4;
const MAX_LIST: usize = 5;
/// A request, instruction, decision or command is shortened to this many characters in the packet; the tail stays verbatim.
const MAX_ITEM_CHARS: usize = 300;

/// True when the command runs a check tool (test, tsc, build, lint) as a command word, not as text in an argument or a quoted message.
pub fn is_check_command(command: &str) -> bool {
    static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""[^"]*"|'[^']*'"#).unwrap());
    static SEGMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&&|\|\||;|\|").unwrap());
    static ASSIGN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*=").unwrap());
    let bare = QUOTED.replace_all(command, " ");
    SEGMENT.split(&bare).any(|segment| {
        let words: Vec<&str> = segment.split_whitespace().filter(|w| !ASSIGN.is_match(w)).collect();
        let base = |w: &str| w.rsplit('/').next().unwrap_or("").to_string();
        let mut i = 0;
        while i + 1 < words.len() && RUNNERS.contains(&base(words[i]).as_str()) {
            i += 1;
        }
        words.get(i).is_some_and(|w| CHECK_TOOLS.contains(&base(w).as_str()))
    })
}

/// Newlines become spaces, so a request cannot put a line of its own into the packet.
fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip(s: &str) -> String {
    if s.chars().count() > MAX_ITEM_CHARS { format!("{}…", s.chars().take(MAX_ITEM_CHARS - 1).collect::<String>()) } else { s.to_string() }
}

fn sentences(s: &str) -> Vec<String> {
    static SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[.!?]+(?:\s+|$)|\n+").unwrap());
    SPLIT.split(s).map(str::trim).filter(|x| !x.is_empty()).map(str::to_string).collect()
}

fn word_regex(words: &[&str]) -> Fancy {
    let alts: Vec<String> = words.iter().map(|w| format!(r"(?<!\p{{L}}){}(?!\p{{L}})", w.replace(' ', r"\s+"))).collect();
    Fancy::new(&format!("(?i){}", alts.join("|"))).unwrap()
}

static STANDING_RE: LazyLock<Fancy> = LazyLock::new(|| word_regex(&STANDING_WORDS));
static DECISION_RE: LazyLock<Fancy> = LazyLock::new(|| word_regex(&DECISION_WORDS));

/// Whole-word match (a Unicode letter on either side breaks it); curly apostrophes read as straight ones.
fn has_any(s: &str, re: &Fancy) -> bool {
    match re.is_match(&s.replace(['\u{2018}', '\u{2019}'], "'")) {
        Ok(hit) => hit,
        Err(e) => {
            debug_assert!(false, "keyword pattern failed: {e}"); // the kind of error only, never the text
            false
        }
    }
}

fn is_decision(s: &str) -> bool {
    static THAY_VI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)dùng.+thay vì").unwrap());
    has_any(s, &DECISION_RE) || THAY_VI.is_match(s)
}

fn last_n<T: Clone>(xs: &[T], n: usize) -> Vec<T> {
    xs[xs.len().saturating_sub(n)..].to_vec()
}

fn uniq(xs: Vec<String>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for x in xs {
        if !seen.contains(&x) {
            seen.push(x);
        }
    }
    seen
}

/// The call that reads this session in full; the `hub` tool (mode `recall`) takes the hub's session id in `q`.
pub fn more_call(session_id: i64) -> String {
    format!("hub({})", json!({ "mode": "recall", "q": session_id.to_string() }))
}

// --- the rule that picks the error line of a failed command's output (src/error-line.ts, a copy of the plugin's) ---

/// The error line stored is cut here (bytes).
const ERROR_LINE_BYTES: usize = 300;

pub(crate) fn is_generic_line(line: &str) -> bool {
    static GENERIC: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        [
            r"(?i)^exit code:?\s*-?[0-9]+\.?$",
            r"(?i)^command (failed|exited|interrupted).*$",
            r"(?i)^(error|errors|failed|failure|aborted|fatal)[.:!]?$",
            r"(?i)^build (failed|succeeded)\.?$",
            r"(?i)^npm (err!|warn|notice)",
            r"^(at|in)\s+\S.*[(:]",
            r"^at\s+\S+$",
            r#"^\s*File ".*", line [0-9]+"#,
            r"(?i)^\s*[0-9]+ (error|warning)\(s\)\.?$",
            r"(?i)^([0-9]+ )?(error|warning)s?\.?$",
        ]
        .iter()
        .map(|p| Regex::new(p).unwrap())
        .collect()
    });
    let l = line.trim();
    l.is_empty() || GENERIC.iter().any(|re| re.is_match(l))
}

fn cut_bytes(s: &str, max: usize) -> String {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

/// The last line of a failed command's output that reads like an error, else the last line that is not generic; never a stack
/// frame; None when nothing specific is left.
pub(crate) fn error_line_of(output: &str) -> Option<String> {
    static ERRORISH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)error|lỗi|fail|exception|fatal|cannot|not found|denied|refused").unwrap());
    let lines: Vec<&str> = output.split('\n').map(|l| l.trim_end_matches('\r').trim()).filter(|l| !is_generic_line(l)).collect();
    let line = lines.iter().rev().find(|l| ERRORISH.is_match(l)).or(lines.last())?;
    Some(cut_bytes(line, ERROR_LINE_BYTES))
}

struct Row {
    kind: String,
    label: String,
    text: Option<String>,
    file: Option<String>,
    exit_code: Option<i64>,
}

impl Row {
    fn text(&self) -> Option<&str> {
        self.text.as_deref().filter(|t| !t.is_empty())
    }
}

/// The packet for one stored session; None when there is none. `current_head` is the head the new session sees now.
pub fn build_handoff(c: &Connection, session_id: i64, current_head: Option<&str>) -> Result<Option<Handoff>> {
    let s: Option<(i64, String, String, String, String)> = c
        .query_row("SELECT id, agent, repo, branch, head FROM session WHERE id = ?1", [session_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .optional()?;
    let Some((id, agent, repo, branch, head)) = s else { return Ok(None) };
    // stored order (the row id), not seq: a journal that restarted under a new epoch keeps its place in time
    let mut q = c.prepare("SELECT kind, label, text, file, exit_code FROM session_record WHERE session_id = ?1 ORDER BY id")?;
    let rows: Vec<Row> = q
        .query_map([session_id], |r| Ok(Row { kind: r.get(0)?, label: r.get(1)?, text: r.get(2)?, file: r.get(3)?, exit_code: r.get(4)? }))?
        .collect::<rusqlite::Result<_>>()?;

    let users: Vec<&Row> = rows.iter().filter(|r| r.kind == "user" && r.text().is_some()).collect();
    let conclusions: Vec<&Row> = rows.iter().filter(|r| r.kind == "conclusion" && r.text().is_some()).collect();
    let commands: Vec<&Row> = rows.iter().filter(|r| r.kind == "command" && r.text().is_some()).collect();

    let standing = uniq(users.iter().flat_map(|r| sentences(r.text().unwrap())).filter(|x| has_any(x, &STANDING_RE)).map(|x| clip(&x)).collect());
    let decisions = uniq(conclusions.iter().flat_map(|r| sentences(r.text().unwrap())).filter(|x| is_decision(x)).map(|x| clip(&x)).collect());

    let mut by_command: Vec<(String, bool)> = Vec::new();
    for r in &commands {
        let command = clip(r.text().unwrap().split('\n').next().unwrap_or("").trim());
        let Some(code) = r.exit_code else { continue }; // no exit code: unknown, not a result
        if !is_check_command(&command) {
            continue;
        }
        by_command.retain(|(k, _)| *k != command); // the latest run decides, and keeps its place among the latest
        by_command.push((command, code == 0));
    }
    let checks = last_n(&by_command, MAX_LIST).into_iter().map(|(command, ok)| Check { command, ok }).collect();

    let mut files: Vec<String> = Vec::new();
    for r in rows.iter().rev() {
        if let (true, Some(f)) = (r.kind == "edit", r.file.as_deref().filter(|f| !f.is_empty())) {
            if !files.iter().any(|x| x == f) && files.len() < MAX_FILES {
                files.push(f.to_string());
            }
        }
    }

    let spoken: Vec<&Row> = rows.iter().filter(|r| (r.kind == "user" || r.kind == "conclusion") && r.text().is_some()).collect();
    let mut handoff = Handoff {
        session: id.to_string(),
        agent,
        repo,
        branch,
        fresh: match current_head {
            Some(h) if !h.is_empty() && !head.is_empty() => if h == head { Fresh::Same } else { Fresh::Changed },
            _ => Fresh::Unknown,
        },
        captured_head: head,
        first_request: None,
        last_request: None,
        standing: last_n(&standing, MAX_LIST),
        decisions: last_n(&decisions, MAX_LIST),
        checks,
        files,
        last_command: None,
        tail: last_n(&spoken, MAX_TAIL).iter().map(|r| TailRecord { label: r.label.clone(), text: r.text().unwrap().to_string() }).collect(),
        more: more_call(id),
    };
    if let (Some(first), Some(last)) = (users.first(), users.last()) {
        handoff.first_request = Some(clip(&one_line(first.text().unwrap())));
        handoff.last_request = Some(clip(&one_line(last.text().unwrap())));
    }
    if let Some(last) = commands.last() {
        let text = last.text().unwrap();
        let mut parts = text.split('\n');
        let first = parts.next().unwrap_or("");
        let rest: Vec<&str> = parts.collect();
        let mut out = LastCommand { command: clip(first.trim()), exit_code: last.exit_code, error_line: None };
        if last.exit_code.is_some_and(|c| c != 0) {
            // only text the record carries; a record that is just the command has no error line
            if let Some(err) = error_line_of(&rest.join("\n")) {
                out.error_line = Some(clip(&err));
            }
        }
        handoff.last_command = Some(out);
    }
    Ok(Some(handoff))
}

/// Who asks for the latest session of a repo and branch, and which running session to leave out.
#[derive(Debug, Clone, Default)]
pub struct LatestQuery<'a> {
    pub project: &'a str,
    pub repo: &'a str,
    pub branch: &'a str,
    pub head: Option<&'a str>,
    pub exclude_agent_session: Option<&'a str>,
    pub exclude_agent: Option<&'a str>,
}

/// The latest session of a repo and branch other than the running one; None for a role that may not read sessions.
pub fn latest_handoff(store: &Store, user: &User, q: &LatestQuery, now: i64) -> Result<Option<Handoff>> {
    if !can_read_sessions(user) {
        return Ok(None);
    }
    store.write(|c| {
        purge_if_due(c, &store.last_purge, now)?;
        let Some(project) = find_project(c, q.project)? else { return Ok(None) };
        // with the agent known, only that agent's session of that id is excluded: another agent may reuse the id
        let agent = q.exclude_agent.unwrap_or("");
        let id: Option<i64> = c
            .query_row(
                "SELECT id FROM session WHERE project_id = ?1 AND repo = ?2 AND branch = ?3
                   AND NOT (agent_session = ?4 AND (?5 = '' OR agent = ?5))
                 ORDER BY last_at DESC, id DESC LIMIT 1",
                params![project.id, q.repo, q.branch, q.exclude_agent_session.unwrap_or("\u{0}"), agent],
                |r| r.get(0),
            )
            .optional()?;
        match id {
            Some(id) => build_handoff(c, id, q.head),
            None => Ok(None),
        }
    })
}

/// Who asks for the packet of the session itself.
#[derive(Debug, Clone, Default)]
pub struct OwnQuery<'a> {
    pub project: &'a str,
    pub repo: &'a str,
    pub branch: &'a str,
    pub head: Option<&'a str>,
    pub agent_session: &'a str,
    pub agent: Option<&'a str>,
}

/// The packet of the session itself (after a context compaction); None when it has no stored session or the role may not read sessions.
pub fn own_handoff(store: &Store, user: &User, q: &OwnQuery, now: i64) -> Result<Option<Handoff>> {
    if !can_read_sessions(user) {
        return Ok(None);
    }
    store.write(|c| {
        purge_if_due(c, &store.last_purge, now)?;
        let Some(project) = find_project(c, q.project)? else { return Ok(None) };
        let agent = q.agent.unwrap_or("");
        let id: Option<i64> = c
            .query_row(
                "SELECT id FROM session WHERE project_id = ?1 AND repo = ?2 AND agent_session = ?3 AND (?4 = '' OR agent = ?4)
                 ORDER BY last_at DESC, id DESC LIMIT 1",
                params![project.id, q.repo, q.agent_session, agent],
                |r| r.get(0),
            )
            .optional()?;
        match id {
            Some(id) => build_handoff(c, id, q.head),
            None => Ok(None),
        }
    })
}

fn label_prefix(label: &str) -> &'static str {
    match label {
        "human" => "[người]",
        "agent" => "[agent]",
        "tool" => "[tool]",
        _ => "[ghi chú repo]",
    }
}

/// The packet as text, at most `max_bytes` (4,096 by default). Each line or tail record is whole or absent; the last line is always
/// `more`. Structure comes first, then the tail fills what is left, newest first.
pub fn render_handoff(h: &Handoff, max_bytes: usize) -> String {
    let mut head: Vec<String> = Vec::new();
    if h.fresh == Fresh::Changed {
        head.push(STALE_LINE.to_string());
    }
    let mut units: Vec<String> = vec![format!("Phiên {} #{} · {}@{} · head {}", h.agent, h.session, h.repo, h.branch, if h.captured_head.is_empty() { "?" } else { &h.captured_head })];
    if let Some(r) = &h.first_request {
        units.push(format!("Yêu cầu đầu: {r}"));
    }
    if let Some(r) = &h.last_request {
        units.push(format!("Yêu cầu gần nhất: {r}"));
    }
    units.extend(h.standing.iter().map(|s| format!("Chỉ dẫn lâu dài: {s}")));
    units.extend(h.decisions.iter().map(|d| format!("Quyết định: {d}")));
    units.extend(h.checks.iter().map(|c| format!("Lệnh kiểm [{}]: {}", if c.ok { "đạt" } else { "không đạt" }, c.command)));
    if !h.files.is_empty() {
        units.push(format!("File đang làm: {}", h.files.join(", ")));
    }
    if let Some(l) = &h.last_command {
        let code = l.exit_code.map_or("chưa rõ mã thoát".to_string(), |c| format!("mã thoát {c}"));
        units.push(format!("Lệnh cuối: {} ({code})", l.command));
        if let Some(e) = &l.error_line {
            units.push(format!("Dòng lỗi: {e}"));
        }
    }

    let mut used = h.more.len() + head.iter().map(|l| l.len() + 1).sum::<usize>();
    let mut kept: Vec<String> = Vec::new();
    for u in units {
        if used + u.len() + 1 > max_bytes {
            continue;
        }
        used += u.len() + 1;
        kept.push(u);
    }
    let mut tail: Vec<String> = Vec::new();
    if !h.tail.is_empty() {
        let title = "Lời cuối:";
        let mut room = max_bytes as i64 - used as i64 - title.len() as i64 - 1;
        for t in h.tail.iter().rev() {
            // only the first line of a record carries the label we wrote; a later line that starts with `[` is made a different
            // character, so it cannot pass for a labelled record
            let mut lines = t.text.split('\n');
            let first = lines.next().unwrap_or("");
            let mut out = vec![format!("{} {first}", label_prefix(&t.label))];
            out.extend(lines.map(|l| if let Some(rest) = l.strip_prefix('[') { format!("［{rest}") } else { l.to_string() }));
            let line = out.join("\n");
            let cost = line.len() as i64 + 1;
            if cost > room {
                break; // an older record never jumps over a newer one that did not fit
            }
            tail.insert(0, line);
            room -= cost;
        }
        if !tail.is_empty() {
            tail.insert(0, title.to_string());
        }
    }
    head.into_iter().chain(kept).chain(tail).chain([h.more.clone()]).collect::<Vec<_>>().join("\n")
}

/// `render_handoff` at the reply cap.
pub fn render_handoff_default(h: &Handoff) -> String {
    render_handoff(h, MAX_REPLY_BYTES)
}
