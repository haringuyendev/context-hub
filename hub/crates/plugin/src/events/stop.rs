//! The Stop hook (plugin/core/events/stop.ts and plugin/hooks/stop.ts): when the repo has commits newer than the last session note, block the
//! stop once and ask the agent to write a note for BAs (templates/summary.md) and submit it with hub_submit; <workdir>/last-note holds the
//! commit of the last note, and the first run only records HEAD. For every repo the session touched (at most five per stop) it also submits
//! the pending work note and, at most every 30 minutes per repo, asks for a new one; all asks go into one block. With stop_hook_active (or
//! what the adapter's stop_continued says) it only submits the pending notes. Silent (exit 0, no output) outside a git repo, without
//! ctxhub.json, and on any error.
use crate::adapters::{adapter, AgentAdapter};
use crate::events::record::record_signals;
use crate::events::session_start::NO_SESSION;
use crate::hook::HookOutput;
use crate::journal::{
    enrolled_journal, load_journal, outbox_add, outbox_flush, safe_session_id, update_journal,
    Journal,
};
use crate::repo::{folder_root, git, real_path, resolve, resolve_repo, RepoContext};
use crate::session_index::session_roots;
use crate::session_log::set_agent;
use crate::types::{NoteRefs, NoteSections, RepoConfig, WorkNoteInput};
use crate::work::{note_refs, session_work, unnoted, SessionWork};
use ctxhub_core::config::{make_workdir, workdir_of};
use ctxhub_core::secrets::{redact_lines, scan_secrets};
use regex::Regex;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

pub const NOTE_INTERVAL_MS: i64 = 30 * 60 * 1000;
/// Same titles as the server's notes (ctxhub_store::notes); tests/stop.rs fails when they drift.
pub const SECTION_TITLES: [(&str, &str); 6] = [
    ("doing", "Đang làm dở"),
    ("done", "Đã xong"),
    ("decisions", "Quyết định và lý do"),
    ("abandoned", "Đã thử rồi bỏ"),
    ("pointers", "Chỗ cần biết"),
    ("next", "Bước tiếp theo"),
];
/// The six sections together, in characters (code points); the server rejects more.
const MAX_PROSE_CHARS: usize = 2000;
/// How many repos one ask names: each costs git processes, and the stop has 2 seconds in all (R17, R27).
pub const MAX_REPOS_PER_STOP: usize = 5;
/// Whole-run budget: the hub is down or slow, the hook still ends before the 2 seconds R17 allows.
const BUDGET: Duration = Duration::from_millis(1700);
const NOTE_RULE: &str = "Chỉ dựa trên việc đã làm; không trích nguyên văn hội thoại; không chép token, mật khẩu, chuỗi kết nối hay dữ liệu bệnh nhân.";
const BA_NOTE_RULE: &str = "Chỉ dựa trên commit/diff và việc đã làm; không trích nguyên văn hội thoại; không chép token, mật khẩu hay dữ liệu bệnh nhân.";
const KNOWLEDGE_ASK: &str = "3. Quyết định hoặc quy ước dùng lâu dài thì ghi thêm thành mục tri thức bằng tool MCP hub_submit (kind \"knowledge\", xem skill remember), không chỉ ghi vào file ghi chú.";

/// The template `name`: see `crate::templates` for the lookup order.
fn template(name: &str) -> PathBuf {
    crate::templates::template_path(name)
}

pub fn pending_note_file(ctx: &RepoContext, session_id: &str) -> PathBuf {
    ctx.workdir
        .join("notes")
        .join(format!("{}.md", safe_session_id(session_id)))
}

fn sections_to_array(s: &NoteSections) -> [String; 6] {
    [
        s.doing.clone(),
        s.done.clone(),
        s.decisions.clone(),
        s.abandoned.clone(),
        s.pointers.clone(),
        s.next.clone(),
    ]
}

fn sections_from_array(a: [String; 6]) -> NoteSections {
    let [doing, done, decisions, abandoned, pointers, next] = a;
    NoteSections {
        doing,
        done,
        decisions,
        abandoned,
        pointers,
        next,
    }
}

/// Sections found by title anywhere in raw (order and missing titles do not matter, a repeated title replaces); None when all are empty.
fn read_sections(raw: &str) -> Option<NoteSections> {
    static COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<!--.*?-->").unwrap());
    static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^##\s+(.+?)\s*$").unwrap());
    let mut lines: [Vec<&str>; 6] = Default::default();
    let mut current: Option<usize> = None;
    let cleaned = COMMENT.replace_all(raw, "");
    for line in cleaned
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
    {
        let key = HEADING
            .captures(line)
            .and_then(|c| SECTION_TITLES.iter().position(|(_, t)| *t == &c[1]));
        match (key, current) {
            (Some(k), _) => {
                current = Some(k);
                lines[k].clear();
            }
            (None, Some(c)) => lines[c].push(line),
            _ => {}
        }
    }
    let sections: [String; 6] = std::array::from_fn(|i| lines[i].join("\n").trim().to_string());
    sections
        .iter()
        .any(|s| !s.is_empty())
        .then(|| sections_from_array(sections))
}

/// Whole sections up to the limit; the first one that does not fit and everything after it are left empty. A first section alone over the
/// limit is cut.
fn fit_to_limit(sections: &NoteSections) -> NoteSections {
    let mut out: [String; 6] = Default::default();
    let mut total = 0;
    for (i, s) in sections_to_array(sections).into_iter().enumerate() {
        let n = s.chars().count();
        if total + n > MAX_PROSE_CHARS {
            if total == 0 {
                out[i] = s.chars().take(MAX_PROSE_CHARS).collect();
            }
            break;
        }
        out[i] = s;
        total += n;
    }
    sections_from_array(out)
}

/// Queues note in the outbox first (so a hook killed mid-request loses nothing), then sends what is queued.
pub fn submit_note(ctx: &RepoContext, note: &WorkNoteInput) {
    outbox_add(ctx, note);
    outbox_flush(ctx);
}

/// The fields every note of this session shares; agent is the id of the adapter in use.
pub fn note_base(
    ctx: &RepoContext,
    j: &Journal,
    work: &SessionWork,
    refs: NoteRefs,
    agent: Option<&str>,
) -> WorkNoteInput {
    WorkNoteInput {
        project: ctx.cfg.project.clone(),
        repo: ctx.cfg.repo.clone(),
        branch: ctx.branch.clone(),
        commit: ctx.head.clone(),
        session_id: j.session_id.clone(),
        dirty: work.dirty,
        refs,
        agent: agent.map(String::from),
        ..Default::default()
    }
}

/// Refs without values that look like secrets (the server drops them too).
pub fn clean_refs(refs: NoteRefs) -> NoteRefs {
    let ok = |v: &String| scan_secrets(v).is_empty();
    NoteRefs {
        files: refs.files.into_iter().filter(ok).collect(),
        symbols: refs.symbols.into_iter().filter(ok).collect(),
        features: refs.features.into_iter().filter(ok).collect(),
        tickets: refs.tickets.into_iter().filter(ok).collect(),
    }
}

/// Marks work as covered by a note: its files, and the newest commit.
pub fn mark_noted(ctx: &RepoContext, j: &Journal, work: &SessionWork) {
    update_journal(ctx, &j.session_id, |cur| {
        for f in &work.files {
            if !cur.noted_files.contains(f) {
                cur.noted_files.push(f.clone());
            }
        }
        if let Some(c) = work.commits.first() {
            cur.noted_head = Some(c.clone());
        }
    });
}

/// Submits the note file the agent wrote for this session: its sections plus the mechanical references, secrets masked, cut to the limit.
/// True when a note was queued or sent.
pub fn collect_pending_note(
    ctx: &RepoContext,
    j: &Journal,
    flush: bool,
    agent: Option<&str>,
) -> bool {
    let file = pending_note_file(ctx, &j.session_id);
    let Ok(raw) = std::fs::read_to_string(&file) else {
        return false;
    };
    let Some(sections) = read_sections(&raw) else {
        let _ = std::fs::remove_file(&file);
        return false;
    };
    let work = session_work(ctx, j);
    let refs = note_refs(ctx, &work);
    let masked = sections_from_array(
        sections_to_array(&sections)
            .map(|s| redact_lines(&s, |rule| format!("[ctxhub: redacted {rule}]")).text),
    );
    let mut note = note_base(ctx, j, &work, clean_refs(refs), agent);
    note.sections = Some(fit_to_limit(&masked));
    outbox_add(ctx, &note);
    let _ = std::fs::remove_file(&file);
    mark_noted(ctx, j, &work);
    if flush {
        outbox_flush(ctx);
    }
    true
}

/// A repo whose un-noted work is due for a note: what the ask names.
#[derive(Debug, Clone)]
pub struct DueNote {
    pub ctx: RepoContext,
    pub session_id: String,
    pub files: usize,
    pub commits: usize,
}

fn parse_ms(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s)
        .map(|t| t.timestamp_millis())
        .ok()
}

/// Whether this repo has un-noted work and its last ask is 30 minutes or more ago. Writes nothing.
pub fn due_note(
    ctx: &RepoContext,
    j: &Journal,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<DueNote> {
    if j.last_note_at
        .as_deref()
        .and_then(parse_ms)
        .is_some_and(|last| now.timestamp_millis() - last < NOTE_INTERVAL_MS)
    {
        return None;
    }
    let work = unnoted(&session_work(ctx, j), j);
    if work.files.is_empty() && work.commits.is_empty() {
        return None;
    }
    Some(DueNote {
        ctx: ctx.clone(),
        session_id: j.session_id.clone(),
        files: work.files.len(),
        commits: work.commits.len(),
    })
}

/// One ask naming every due repo, each with its own note file; records the ask in each named repo's journal.
pub fn work_note_ask_for(due: &[DueNote], now: chrono::DateTime<chrono::Utc>) -> Option<String> {
    if due.is_empty() {
        return None;
    }
    for d in due {
        update_journal(&d.ctx, &d.session_id, |cur| {
            cur.last_note_at = Some(now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        });
    }
    let tpl = template("work-note.md").to_string_lossy().into_owned();
    let tail = [format!("   {NOTE_RULE}"), "2. Không cần gọi tool để nộp: file được nộp ở lần dừng lượt kế tiếp. Danh sách file đã sửa do hook tự ghi. Không ghi được file ở đường dẫn trên (nằm ngoài thư mục dự án) thì gọi tool MCP hub_note thay thế.".to_string(), KNOWLEDGE_ASK.to_string()];
    let path = |d: &DueNote| {
        pending_note_file(&d.ctx, &d.session_id)
            .to_string_lossy()
            .into_owned()
    };
    if let [d] = due {
        let mut lines = vec![
            format!("Phiên này có việc chưa ghi chú ({} file, {} commit). Trước khi dừng, hãy viết ghi chú làm việc cho phiên sau:", d.files, d.commits),
            format!("1. Tạo file {} theo mẫu {tpl}: đủ 6 mục, tổng tối đa 2.000 ký tự.", path(d)),
        ];
        lines.extend(tail);
        return Some(lines.join("\n"));
    }
    let mut lines = vec![format!("Phiên này có việc chưa ghi chú ở {} repo. Trước khi dừng, hãy viết ghi chú làm việc cho phiên sau, mỗi repo một file:", due.len())];
    lines.extend(due.iter().map(|d| {
        format!(
            "- {}/{}: {} file → {}",
            d.ctx.cfg.project,
            d.ctx.cfg.repo,
            d.files,
            path(d)
        )
    }));
    lines.push(format!(
        "1. Mỗi file theo mẫu {tpl}, chỉ ghi việc của repo đó: đủ 6 mục, tổng tối đa 2.000 ký tự."
    ));
    lines.extend(tail);
    Some(lines.join("\n"))
}

/// A root of this session, known without any process: where its journal and note file live, when it was last touched.
struct Touched {
    root: PathBuf,
    workdir: PathBuf,
    touched_at: String,
    resolved: Option<RepoContext>,
}

/// Only the workdir is needed to read a journal or find a note file; same rule as repo.rs.
fn light_context(t: &Touched) -> RepoContext {
    RepoContext {
        root: t.root.clone(),
        workdir: t.workdir.clone(),
        git: false,
        branch: String::new(),
        head: String::new(),
        cfg: RepoConfig::default(),
    }
}

/// The session folder's repo (already resolved, may be None) and every existing root in the session index, each once.
fn touched_roots(own: Option<&RepoContext>, session_id: &str) -> Vec<Touched> {
    let index: Vec<(PathBuf, String)> = session_roots(session_id)
        .into_iter()
        .map(|(r, at)| (real_path(Path::new(&r)), at))
        .collect();
    let mut out: Vec<Touched> = vec![];
    let mut seen: Vec<PathBuf> = vec![];
    let cwd = std::env::current_dir().unwrap_or_default();
    let mut add = |root: PathBuf, touched_at: String, resolved: Option<RepoContext>| {
        let workdir = resolve(
            &cwd,
            &resolved
                .as_ref()
                .map_or_else(|| workdir_of(&root), |c| c.workdir.clone()),
        );
        if seen.contains(&root) || seen.contains(&workdir) || !root.exists() {
            return; // a shared workdir is one journal
        }
        seen.push(root.clone());
        seen.push(workdir.clone());
        out.push(Touched {
            root,
            workdir,
            touched_at,
            resolved,
        });
    };
    if let Some(own) = own {
        let root = real_path(&own.root);
        let at = index
            .iter()
            .find(|(r, _)| *r == root)
            .map(|(_, at)| at.clone())
            .unwrap_or_default();
        add(root, at, Some(own.clone()));
    }
    for (r, at) in index {
        add(r, at, None);
    }
    out
}

fn context_of(t: &mut Touched) -> Option<RepoContext> {
    if t.resolved.is_none() {
        t.resolved = resolve_repo(&t.root);
    }
    t.resolved.clone()
}

/// Every repo of this session the hub knows (session folder's first), no cap: for the session-end job.
pub fn touched_repos(cwd: &str, session_id: &str) -> Vec<RepoContext> {
    let mut roots = touched_roots(resolve_repo(Path::new(cwd)).as_ref(), session_id);
    roots.iter_mut().filter_map(context_of).collect()
}

/// Edited files the journal has not seen in a note yet: a candidate for the ask, found without git.
fn has_unnoted_edits(j: &Journal) -> bool {
    j.edited.iter().any(|f| !j.noted_files.contains(f))
}

fn asked_at(j: &Journal) -> i64 {
    j.last_note_at
        .as_deref()
        .and_then(parse_ms)
        .unwrap_or(i64::MIN)
}

/// The repos whose pending note files were queued by a stop; sending them is left to `flush`.
pub struct StopWork {
    pub due: Vec<DueNote>,
    collected: Vec<RepoContext>,
}

impl StopWork {
    pub fn flush(&self) {
        std::thread::scope(|s| {
            for ctx in &self.collected {
                s.spawn(move || outbox_flush(ctx));
            }
        });
    }
}

/// What one stop does for every repo of the session:
/// - submits (queues) the pending note file of every touched repo, no cap; the network send is left to `flush`;
/// - unless active, finds the repos due for an ask, at most MAX_REPOS_PER_STOP: repos with un-noted edits (and the session folder's repo,
///   which may have only commits) whose last ask is 30 minutes or more ago, never asked first, then the longest ago, then the most recent
///   work. A session commit in another repo without an edit is left to the automatic note at session end.
pub fn stop_work(
    cwd: &str,
    session_id: &str,
    active: bool,
    now: chrono::DateTime<chrono::Utc>,
    agent: Option<&str>,
) -> StopWork {
    let own = resolve_repo(Path::new(cwd));
    let mut roots = touched_roots(own.as_ref(), session_id);
    let mut collected = vec![];
    for t in roots.iter_mut() {
        if !pending_note_file(&light_context(t), session_id).exists() {
            continue;
        }
        let Some(ctx) = context_of(t) else { continue };
        if let Some(j) = enrolled_journal(&ctx, session_id) {
            if collect_pending_note(&ctx, &j, false, agent) {
                collected.push(ctx);
            }
        }
    }
    if active {
        return StopWork {
            due: vec![],
            collected,
        };
    }
    let own_root = own.as_ref().map(|c| real_path(&c.root));
    let mut candidates: Vec<(usize, Journal)> = roots
        .iter()
        .enumerate()
        .filter_map(|(i, t)| load_journal(&light_context(t), session_id).map(|j| (i, j)))
        .filter(|(i, j)| Some(&roots[*i].root) == own_root.as_ref() || has_unnoted_edits(j))
        .filter(|(_, j)| now.timestamp_millis().saturating_sub(asked_at(j)) >= NOTE_INTERVAL_MS)
        .collect();
    candidates.sort_by(|(ai, a), (bi, b)| {
        asked_at(a)
            .cmp(&asked_at(b))
            .then_with(|| roots[*bi].touched_at.cmp(&roots[*ai].touched_at))
    });
    // batches of at most the room left, each repo of a batch on its own thread (the TS Promise.all), so a slow hub costs one wait
    let mut due: Vec<DueNote> = vec![];
    let mut next = 0;
    while next < candidates.len() && due.len() < MAX_REPOS_PER_STOP {
        let end = (next + MAX_REPOS_PER_STOP - due.len()).min(candidates.len());
        let batch: Vec<usize> = candidates[next..end].iter().map(|(i, _)| *i).collect();
        next = end;
        let contexts: Vec<RepoContext> = batch
            .iter()
            .filter_map(|i| context_of(&mut roots[*i]))
            .collect();
        let found: Vec<Option<DueNote>> = std::thread::scope(|s| {
            let handles: Vec<_> = contexts
                .iter()
                .map(|ctx| {
                    s.spawn(move || {
                        enrolled_journal(ctx, session_id).and_then(|j| due_note(ctx, &j, now))
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().ok().flatten())
                .collect()
        });
        due.extend(found.into_iter().flatten());
    }
    StopWork { due, collected }
}

// ---- the ask for a session note for BAs (plugin/hooks/stop.ts) ----

fn git_text(cwd: &Path, args: &[&str]) -> Option<String> {
    git(cwd, args).map(|s| s.trim().to_string())
}

fn shq(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Same rule as the engine: last segment of the origin URL, else ctxhub.json repo, else the folder name.
fn repo_name(root: &Path, cfg_repo: Option<&str>) -> String {
    let last = git_text(root, &["config", "--get", "remote.origin.url"]).and_then(|u| {
        u.split(['/', ':'])
            .rfind(|s| !s.is_empty())
            .map(String::from)
    });
    if let Some(last) = last {
        return last.strip_suffix(".git").unwrap_or(&last).to_string();
    }
    cfg_repo
        .filter(|r| !r.is_empty())
        .map(String::from)
        .unwrap_or_else(|| {
            root.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
}

/// The ask for a session-note for BAs when the repo has commits newer than the last one.
fn ba_note_reason(cwd: &str) -> Option<String> {
    static COMMIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-f]{40}$").unwrap());
    let cwd = Path::new(cwd);
    if folder_root(cwd).is_some() {
        return None; // a folder has no commits and no git to ask
    }
    let root =
        PathBuf::from(git_text(cwd, &["rev-parse", "--show-toplevel"]).filter(|r| !r.is_empty())?);
    let cfg: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("ctxhub.json")).ok()?).ok()?;
    let head = git_text(&root, &["rev-parse", "HEAD"]).filter(|h| !h.is_empty())?;
    let cwd_now = std::env::current_dir().unwrap_or_default();
    let workdir = resolve(&cwd_now, &workdir_of(&root));
    let last_note = workdir.join("last-note");
    let Ok(last) = std::fs::read_to_string(&last_note) else {
        make_workdir(&workdir).ok()?;
        std::fs::write(&last_note, format!("{head}\n")).ok()?;
        return None;
    };
    let last = last.trim().to_string();
    if last == head {
        return None;
    }
    // anything but a full hash counts as unknown: block once and let the agent overwrite it
    let newer = if COMMIT.is_match(&last) {
        git_text(&root, &["rev-list", &format!("{last}..HEAD")])
    } else {
        None
    };
    if newer.as_deref() == Some("") {
        return None; // HEAD is behind the last note: nothing new
    }
    let log_cmd = if newer.is_none() {
        "git log --oneline -20".to_string()
    } else {
        format!("git log --oneline {last}..HEAD")
    };
    let basename = root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let call = json!({
        "kind": "session-note",
        "project": cfg.get("project").and_then(Value::as_str).filter(|p| !p.is_empty()).map(String::from).unwrap_or(basename),
        "repo": repo_name(&root, cfg.get("repo").and_then(Value::as_str)),
        "branch": git_text(&root, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default(),
        "commit": head,
        "text": "<nội dung ghi chú>",
    });
    Some(
        [
            "Phiên này có commit mới chưa có ghi chú cuối phiên cho BA. Trước khi dừng, hãy:".to_string(),
            format!("1. Xem các commit mới ({log_cmd}) và viết ghi chú theo mẫu {}: đủ 6 mục, ngôn ngữ nghiệp vụ.", template("summary.md").display()),
            format!("   {BA_NOTE_RULE}"),
            format!("2. Gọi tool MCP hub_submit với: {call} (text là toàn bộ ghi chú)."),
            format!("3. Chỉ sau khi đã gọi hub_submit (kể cả khi lỗi), ghi last-note: echo {head} > {}", shq(&last_note.to_string_lossy())),
            "4. Nếu nộp thất bại, báo cho người dùng lý do thất bại.".to_string(),
        ]
        .join("\n"),
    )
}

/// The Stop hook for the agent (None: the Claude Code registration of hooks.json). One block for both asks; with stop_hook_active the hook
/// only queues the pending notes and lets the agent stop. The block goes to print before the queued notes are sent, so a slow hub never
/// costs the ask.
pub fn run_with(agent: Option<&str>, stdin: &str, print: &mut dyn FnMut(&str)) {
    let Some(a): Option<&AgentAdapter> = adapter(agent.unwrap_or("claude-code")) else {
        return;
    }; // an agent this plugin does not know: stay silent
    set_agent(a.id);
    let Ok(input) =
        serde_json::from_str::<Value>(if stdin.trim().is_empty() { "{}" } else { stdin })
    else {
        return;
    };
    let cwd = match input.get("cwd").and_then(Value::as_str) {
        Some(c) => c.to_string(),
        None => Some(a.cwd(&input))
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| {
                std::env::current_dir()
                    .map(|d| d.to_string_lossy().into_owned())
                    .unwrap_or_default()
            }),
    };
    let active = a
        .stop_continued(&input)
        .unwrap_or_else(|| input.get("stop_hook_active") == Some(&json!(true)));
    record_signals(a, &input, true); // the answer's last paragraph, before the ask below
    let session_id = Some(a.session_id(&input))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| NO_SESSION.to_string());
    let work = stop_work(&cwd, &session_id, active, chrono::Utc::now(), Some(a.id));
    if !active {
        let ba = ba_note_reason(&cwd);
        // no wait from here on: the repos named in the ask are marked only when the block is printed
        let reasons: Vec<String> = work_note_ask_for(&work.due, chrono::Utc::now())
            .into_iter()
            .chain(ba)
            .collect();
        if !reasons.is_empty() {
            print(&(a.block(&reasons.join("\n\n")) + "\n"));
        }
    }
    work.flush();
}

pub fn run_agent(agent: Option<&str>, stdin: &str) -> HookOutput {
    let mut stdout = String::new();
    run_with(agent, stdin, &mut |s| stdout.push_str(s));
    HookOutput { stdout, exit: 0 }
}

/// `stop` of the plugin spec: the Claude Code registration.
pub fn run(stdin: &str) -> HookOutput {
    run_agent(None, stdin)
}

/// `ctxhub stop [--agent <id>]`: reads the event on stdin; never fails and always exits 0. The run ends at the whole-run budget whatever is
/// still pending (what is not sent stays queued in the outbox).
pub fn cli(agent: Option<&str>) -> ExitCode {
    crate::hook::silence_panics();
    let started = Instant::now();
    std::thread::spawn(move || {
        std::thread::sleep(BUDGET.saturating_sub(started.elapsed()));
        std::process::exit(0);
    });
    let mut stdin = String::new();
    let _ = std::io::stdin().read_to_string(&mut stdin);
    crate::hook::guard(|| {
        run_with(agent, &stdin, &mut |s| {
            let mut out = std::io::stdout();
            let _ = out.write_all(s.as_bytes());
            let _ = out.flush();
        })
    });
    ExitCode::SUCCESS
}
