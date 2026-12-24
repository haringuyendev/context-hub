//! The session start (plugin/core/events/session-start.ts): the state block of the repo, the handoff packet, and the background index job.
use crate::adapters::{AgentAdapter, CanonicalEvent};
use crate::config::read_config;
use crate::events::{hub_get, spawn_detached, stop::pending_note_file};
use crate::frame::{frame_items, own_label, FrameLine};
use crate::journal::{load_journal, outbox_flush, start_journal, update_journal};
use crate::local::start_unknown;
use crate::render::render_state;
use crate::repo::{cached_context, git, resolve_repo, RepoContext};
use crate::server::ensure_server;
use crate::session_index::{
    handoff_shown, mark_handoff_shown, mark_state_shown, next_compaction, session_roots, touch_repo,
};
use crate::session_log::{session_log_enabled, SourceLabel};
use crate::types::RepoStateView;
use ctxhub_core::config::{make_workdir, workdir_of};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

pub const NO_SESSION: &str = "no-session";
/// An index job running longer than this is taken for dead.
const JOB_MS: i64 = 5 * 60 * 1000;
/// A folder has no commit to compare, so its index is renewed by age.
const FOLDER_INDEX_MAX_AGE_MS: i64 = 24 * 60 * 60 * 1000;
/// The packet is rendered by the hub within this many bytes, and the state block shares 4,096 with it.
const PACKET_BYTES: usize = 2048;
/// What the server is asked to render: the frame, its labels and the title line take the rest of the 2,048.
const PACKET_ASK_BYTES: usize = 1536;

fn lock_file(workdir: &Path) -> PathBuf {
    workdir.join("indexing.json")
}

fn last_index_file(workdir: &Path) -> PathBuf {
    workdir.join("last-index.json")
}

fn read_json(file: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Starts the detached index job for ctx.head unless one for the same commit is already running.
fn ensure_index_job(ctx: &RepoContext) {
    if let Some(lock) = read_json(&lock_file(&ctx.workdir)) {
        if lock["head"].as_str() == Some(ctx.head.as_str())
            && lock["at"].as_i64().is_some_and(|at| now_ms() - at < JOB_MS)
        {
            return;
        }
    }
    // no index job is no reason to fail a hook
    let _ = (|| -> std::io::Result<()> {
        make_workdir(&ctx.workdir)?;
        std::fs::write(
            lock_file(&ctx.workdir),
            json!({"head": ctx.head, "at": now_ms()}).to_string(),
        )?;
        spawn_detached(
            &[
                "hook",
                "--index-job",
                &ctx.root.to_string_lossy(),
                &ctx.head,
            ],
            Some(&ctx.root),
        )
    })();
}

/// Runs a step of the index job and says whether it exited 0, within JOB_MS.
fn run_step(cli: &Path, cmd: &str, root: &Path, server_url: &str, log: &std::fs::File) -> bool {
    let (Ok(out), Ok(err)) = (log.try_clone(), log.try_clone()) else {
        return false;
    };
    let Ok(mut child) = Command::new(cli)
        .args(["index", cmd, "--repo"])
        .arg(root)
        .env("CTXHUB_URL", server_url)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .spawn()
    else {
        return false;
    };
    let end = Instant::now() + Duration::from_millis(JOB_MS as u64);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() >= end => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => return false,
        }
    }
}

/// The body of the detached process: index, submit, then say how it went in last-index.json.
pub fn run_index_job(root: &str, head: &str) {
    let root = PathBuf::from(root);
    let workdir = workdir_of(&root);
    let cfg = read_config();
    let mut ok = false;
    // a folder (no .git) has no git directory and no git process: its log sits in the workdir
    let git_dir = if root.join(".git").exists() {
        git(&root, &["rev-parse", "--absolute-git-dir"])
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
    } else {
        None
    };
    let log_dir = git_dir.unwrap_or_else(|| workdir.clone());
    if std::fs::create_dir_all(&log_dir).is_ok() {
        if let Ok(mut log) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_dir.join("ctxhub.log"))
        {
            let _ = writeln!(log, "\n[{}] index {head}", crate::journal::now_iso());
            match cfg.as_ref().filter(|c| !c.install_dir.is_empty()) {
                Some(cfg) => {
                    // launch: was <install_dir>/engine/cli.ts under bun; the binary in install_dir is the indexer too
                    let cli = Path::new(&cfg.install_dir).join("ctxhub");
                    ok = run_step(&cli, "run", &root, &cfg.server_url, &log)
                        && run_step(&cli, "submit", &root, &cfg.server_url, &log);
                }
                None => {
                    let _ = writeln!(log, "no install_dir in the plugin config");
                }
            }
        }
    }
    // nothing left to report to
    let _ = make_workdir(&workdir);
    let _ = std::fs::write(
        last_index_file(&workdir),
        json!({"commit": head, "ok": ok, "at": crate::journal::now_iso()}).to_string(),
    );
    let _ = std::fs::remove_file(lock_file(&workdir));
}

fn parse_ms(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s)
        .map(|t| t.timestamp_millis())
        .ok()
        .or_else(|| {
            chrono::NaiveDateTime::parse_from_str(&s.replace('T', " "), "%Y-%m-%d %H:%M:%S%.f")
                .ok()
                .map(|t| t.and_utc().timestamp_millis())
        })
}

/// The index lines of the state block, and the job started when the hub holds an older commit than this checkout.
fn index_notice(ctx: &RepoContext, state: &RepoStateView) -> Option<String> {
    let last = read_json(&last_index_file(&ctx.workdir));
    let last_failed = last.as_ref().is_some_and(|l| l["ok"] == json!(false));
    if !ctx.git {
        // no commit to compare: index again when there is no index or the last one is a day old
        let at = state.index.as_ref().and_then(|i| parse_ms(&i.submitted_at));
        if at.is_some_and(|at| now_ms() - at < FOLDER_INDEX_MAX_AGE_MS) {
            return None;
        }
        ensure_index_job(ctx);
        let mut lines = vec!["index: đang cập nhật index của thư mục".to_string()];
        if last_failed {
            lines.push(format!(
                "index: cập nhật lần gần nhất thất bại (xem {})",
                ctx.workdir.join("ctxhub.log").display()
            ));
        }
        return Some(lines.join("\n"));
    }
    if ctx.head.is_empty() || state.index.as_ref().is_some_and(|i| i.commit == ctx.head) {
        return None;
    }
    ensure_index_job(ctx);
    let mut lines = vec![format!(
        "index: đang cập nhật index cho commit {}",
        ctx.head.chars().take(8).collect::<String>()
    )];
    if last_failed {
        let commit = last
            .as_ref()
            .and_then(|l| l["commit"].as_str())
            .unwrap_or("");
        lines.push(format!(
            "index: cập nhật lần gần nhất thất bại (commit {}, xem ctxhub.log trong thư mục git)",
            commit.chars().take(8).collect::<String>()
        ));
    }
    Some(lines.join("\n"))
}

/// Where a line of the hub's handoff packet came from: what the person asked or ruled, what the agent decided, or what a tool ran.
fn handoff_label(line: &str) -> SourceLabel {
    static HUMAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(Yêu cầu|Chỉ dẫn)").unwrap());
    static AGENT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(Quyết định|File đang làm|Lời cuối)").unwrap());
    if HUMAN.is_match(line) {
        SourceLabel::Human
    } else if AGENT.is_match(line) {
        SourceLabel::Agent
    } else {
        SourceLabel::Tool
    }
}

/// The packet as framed lines. The server labels only the records of its tail (after "Lời cuối:"), so only there is a leading label kept
/// (as the line's label, not as text); every other line is labelled by what it starts with.
pub fn handoff_lines(title: &str, packet: &str) -> Vec<FrameLine> {
    let mut in_tail = false;
    let mut tail_label = SourceLabel::Tool; // the label of the tail record a continuation line belongs to
    let body = packet
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l));
    std::iter::once(title)
        .chain(body)
        .enumerate()
        .map(|(i, text)| {
            if i > 0 && !in_tail && text == "Lời cuối:" {
                in_tail = true;
                return FrameLine::new(SourceLabel::Tool, text);
            }
            if !in_tail {
                return FrameLine::new(handoff_label(text), text);
            }
            match own_label(text) {
                Some(own) => {
                    tail_label = own.label;
                    own
                }
                None => FrameLine::new(tail_label, text),
            }
        })
        .collect()
}

/// After a compaction the session no longer holds what the hub showed earlier: forget the items and file hints, in this repo and every
/// repo the session touched.
fn reset_shown(ctx: &RepoContext, session_id: &str) {
    let mut all: HashMap<PathBuf, RepoContext> = HashMap::from([(ctx.root.clone(), ctx.clone())]);
    for (root, _) in session_roots(session_id) {
        if let Some(c) = cached_context(Path::new(&root)) {
            all.entry(c.root.clone()).or_insert(c);
        }
    }
    for c in all.values() {
        if load_journal(c, session_id).is_none() {
            continue;
        }
        update_journal(c, session_id, |j| {
            j.injected.clear();
            j.file_hinted.clear();
        });
    }
}

pub fn on_session_start(a: &AgentAdapter, input: &Value) -> Option<String> {
    let cwd = a.cwd(input);
    let session_id = Some(a.session_id(input))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| NO_SESSION.to_string());
    start_unknown(Path::new(&cwd), &session_id);
    // a hub that is down answers nothing: start it (this binary's `serve`) before resolve_repo asks it which repo this is
    if let (Some(cfg), Ok(bin)) = (read_config(), std::env::current_exe()) {
        let _ = ensure_server(&cfg, &bin);
    }
    let ctx = resolve_repo(Path::new(&cwd))?;
    touch_repo(&session_id, &ctx.root.to_string_lossy(), chrono::Utc::now()); // a touch in the session folder's own repo never shows a block again
    start_journal(&ctx, &session_id);
    outbox_flush(&ctx);
    let compacted = a.compacted(input);
    // a compaction is its own event: it earns the session's own packet once; any other start earns the previous session's once
    if compacted {
        reset_shown(&ctx, &session_id); // the compaction dropped what was shown: it may be shown again
    }
    let kind = if compacted {
        format!("compact:{}", next_compaction(&session_id))
    } else {
        "previous".to_string()
    };
    let ask =
        (session_log_enabled() && session_id != NO_SESSION && !handoff_shown(&session_id, &kind))
            .then(|| HandoffAsk {
                kind,
                self_packet: compacted,
                agent: a.id.to_string(),
            });
    let block = repo_state_block(&ctx, &session_id, ask.as_ref())?;
    mark_state_shown(&session_id, &ctx.root.to_string_lossy());
    Some(a.context(CanonicalEvent::START, &block, None))
}

/// The packet a session start asks the hub for: self_packet is the session's own (after a compaction), else the latest other session's.
pub struct HandoffAsk {
    pub kind: String,
    pub self_packet: bool,
    pub agent: String,
}

fn fetch_packet(ctx: &RepoContext, session_id: &str, ask: &HandoffAsk) -> Option<String> {
    let max = PACKET_ASK_BYTES.to_string();
    let mut query = vec![
        ("project", ctx.cfg.project.as_str()),
        ("repo", ctx.cfg.repo.as_str()),
        ("branch", ctx.branch.as_str()),
        ("agent", ask.agent.as_str()),
        ("agent_session", session_id),
        ("max_bytes", max.as_str()),
    ];
    if !ctx.head.is_empty() {
        query.push(("head", ctx.head.as_str()));
    }
    if ask.self_packet {
        query.push(("self", "1"));
    }
    let found = hub_get("/api/handoff", &query, 2000)?;
    found
        .get("text")
        .and_then(Value::as_str)
        .filter(|t| !t.trim().is_empty())
        .map(String::from)
}

/// The state block a session start in this repo shows (with this session's note file line), starting the background index job when the
/// hub's index is behind. None when the hub does not answer. With handoff, the packet is asked in parallel with the state (no extra wait)
/// and follows the state, which gives up room for it; no packet is no error.
pub fn repo_state_block(
    ctx: &RepoContext,
    session_id: &str,
    handoff: Option<&HandoffAsk>,
) -> Option<String> {
    let (state, packet) = std::thread::scope(|s| {
        let packet = handoff.map(|ask| s.spawn(move || fetch_packet(ctx, session_id, ask)));
        let state = hub_get(
            "/api/state",
            &[
                ("project", &ctx.cfg.project),
                ("repo", &ctx.cfg.repo),
                ("branch", &ctx.branch),
            ],
            2000,
        );
        (state, packet.and_then(|p| p.join().ok()).flatten())
    });
    let state: RepoStateView = serde_json::from_value(state?).ok()?;
    let title = format!(
        "{}:",
        if handoff.is_some_and(|h| h.self_packet) {
            "Gói chuyển giao của chính phiên này (trước khi nén ngữ cảnh)"
        } else {
            "Gói chuyển giao của phiên trước"
        }
    );
    let section =
        packet.map(|p| frame_items("handoff", &handoff_lines(&title, &p), PACKET_BYTES, "", 1));
    let reserve = section.as_ref().map_or(0, |s| s.len() + 2);
    let note_file = pending_note_file(ctx, session_id)
        .to_string_lossy()
        .into_owned();
    let block = render_state(
        ctx,
        &state,
        index_notice(ctx, &state).as_deref(),
        Some(&note_file),
        reserve,
    );
    let Some(section) = section else {
        return Some(block);
    };
    if let Some(h) = handoff {
        mark_handoff_shown(session_id, &h.kind);
    }
    Some(format!("{block}\n\n{section}"))
}
