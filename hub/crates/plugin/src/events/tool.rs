//! The tool event (plugin/core/events/tool.ts): edits are journaled in the repo that holds the file, the first touch of a file shows what
//! the hub knows about it, and the first touch of another repo shows that repo's state block.
use crate::adapters::{AgentAdapter, CanonicalEvent, ToolTouch, TouchKind};
use crate::events::failure::{failed_error, on_failure};
use crate::events::hub_get;
use crate::events::search::on_search;
use crate::events::session_start::{repo_state_block, NO_SESSION};
use crate::journal::{load_journal, start_journal, update_journal, Journal};
use crate::local::local_session;
use crate::render::render_file_hint;
use crate::repo::{
    cached_context, real_path, relative, repo_root_of, resolve, resolve_repo_answer, root_of_dir,
    RepoContext,
};
use crate::session_index::{
    claim_state_attempt, mark_state_shown, mark_unknown, recently_unknown, touch_repo,
};
use crate::session_log::{stage_records, to_record, RawRecord, RecordKind};
use crate::types::FileView;
use ctxhub_core::config::state_home;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Above this, a tool event that touched several paths fetches no context for its remaining paths.
const MORE_PATHS_CONTEXT_BYTES: usize = 2048;
/// The one decision or check-command line asks no more than this; the file view keeps its own timeout.
const ACTION_LINE_BUDGET_MS: u64 = 150;

/// path relative to base with / separators; None when it is base itself or lies outside it.
fn inside(base: &Path, path: &Path) -> Option<String> {
    let rel = relative(base, path);
    if rel.is_empty() || rel == ".." || rel.starts_with("../") || Path::new(&rel).is_absolute() {
        return None;
    }
    Some(rel)
}

struct Recorded {
    ctx: RepoContext,
    root: PathBuf,
    rel: String,
    journal: Journal,
}

/// Records edits in the journal of the repo that holds the file (not of the session folder) and, the first time a file is touched in the
/// session, shows what the hub knows about it. The first touch of a repo other than the session folder's also shows that repo's state
/// block, as a session start there would.
pub fn on_tool(a: &AgentAdapter, input: &Value) -> Option<String> {
    let touches = a.tools(input);
    if touches.is_empty() {
        if let Some(error) = failed_error(a, input) {
            return on_failure(a, input, &error); // a command that failed with a specific error: fixes earlier sessions found (the event's one hub call)
        }
        return if a.search(input).is_some() {
            on_search(a, input)
        } else {
            None
        }; // the agent's own search: index lines for the name
    }
    let cwd = a.cwd(input);
    let session_id = Some(a.session_id(input))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| NO_SESSION.to_string());
    let now = chrono::Utc::now();
    let mut answers: HashMap<PathBuf, Option<RepoContext>> = HashMap::new(); // one hub question per repo per event
                                                                             // first every path is journaled, then the hub is asked for context: a slow hint never costs a later file's edit
    let recorded: Vec<Recorded> = touches
        .iter()
        .filter_map(|t| {
            let found = record(t, &cwd, &session_id, now, &mut answers);
            if found.is_none() {
                record_local(t, &cwd, &session_id);
            }
            found
        })
        .collect();
    if !a.tool_context() {
        return None; // no way to hand context to the model from here: the edit and the touch are all this event does
    }
    let mut parts: Vec<String> = vec![];
    for (i, r) in recorded.iter().enumerate() {
        // later paths of one event add context only while it stays short; what is skipped is not marked, it comes next time
        if i > 0 && parts.join("\n\n").len() >= MORE_PATHS_CONTEXT_BYTES {
            break;
        }
        // the session folder's own repo had its block at session start; another repo's comes until one fetch succeeds
        let due = root_of_dir(Path::new(&cwd)).as_deref() != Some(r.root.as_path())
            && claim_state_attempt(&session_id, &r.ctx.root.to_string_lossy(), now);
        let state = if due {
            first_touch_state(&r.ctx, &session_id)
        } else {
            None
        };
        let hint = if r.journal.file_hinted.contains(&r.rel) {
            None
        } else {
            file_hint(&r.ctx, &session_id, &r.rel)
        };
        parts.extend(state);
        parts.extend(hint);
    }
    (!parts.is_empty()).then(|| a.context(CanonicalEvent::Tool, &parts.join("\n\n"), Some(input)))
}

/// Journals one touched path in the repo that holds it; None when no enrolled repo holds it.
fn record(
    touched: &ToolTouch,
    cwd: &str,
    session_id: &str,
    now: chrono::DateTime<chrono::Utc>,
    answers: &mut HashMap<PathBuf, Option<RepoContext>>,
) -> Option<Recorded> {
    let real = real_path(&resolve(Path::new(cwd), Path::new(&touched.path)));
    let root = repo_root_of(&real)?;
    let root_text = root.to_string_lossy().into_owned();
    if recently_unknown(session_id, &root_text, now) {
        return None; // no git and no hub call for a repo the hub just said it does not know
    }
    if !answers.contains_key(&root) {
        let (ctx, unknown) = resolve_repo_answer(&root);
        if ctx.is_none() && unknown {
            mark_unknown(session_id, &root_text, now); // a hub that did not answer silences nothing
        }
        answers.insert(root.clone(), ctx);
    }
    let ctx = answers.get(&root)?.clone()?;
    let rel = inside(&ctx.root, &real)?;
    if inside(&real_path(&ctx.workdir), &real).is_some() || rel.starts_with(".ctxhub/") {
        return None; // the plugin's own files, there or where earlier versions kept them
    }
    touch_repo(session_id, &ctx.root.to_string_lossy(), now);
    if load_journal(&ctx, session_id).is_none() {
        start_journal(&ctx, session_id);
    }
    // before any hub call: an edit counts even when the hub is down
    let journal = journal_touch(&ctx, session_id, touched, &rel)?;
    Some(Recorded {
        ctx,
        root,
        rel,
        journal,
    })
}

fn journal_touch(
    ctx: &RepoContext,
    session_id: &str,
    touched: &ToolTouch,
    rel: &str,
) -> Option<Journal> {
    update_journal(ctx, session_id, |j| {
        if touched.kind != TouchKind::Edit {
            return;
        }
        if !j.edited.iter().any(|f| f == rel) {
            j.edited.push(rel.to_string());
        }
        let rec = to_record(
            RecordKind::Edit,
            RawRecord {
                file: Some(rel.to_string()),
                line: touched.line,
                end_line: touched.end_line,
                ..Default::default()
            },
        );
        if let Some(rec) = rec {
            stage_records(j, vec![rec]); // the file and line range only, never what changed
        }
    })
}

/// An edit no enrolled repo holds goes to the journal of the session's own local folder, when that folder holds the file.
fn record_local(touched: &ToolTouch, cwd: &str, session_id: &str) {
    if touched.kind != TouchKind::Edit {
        return;
    }
    let cwd = Path::new(cwd);
    let real = real_path(&resolve(cwd, Path::new(&touched.path)));
    if repo_root_of(&real).is_some_and(|root| cached_context(&root).is_some()) {
        return; // an enrolled repo's file that its own journal refused
    }
    if inside(&real_path(&state_home()), &real).is_some() {
        return; // the plugin's own files, when the session runs in the home folder
    }
    if let Some(ctx) = local_session(cwd, session_id) {
        if let Some(rel) = inside(&ctx.root, &real) {
            journal_touch(&ctx, session_id, touched, &rel);
        }
    }
}

/// The state block of a repo the session reaches for the first time from another folder.
fn first_touch_state(ctx: &RepoContext, session_id: &str) -> Option<String> {
    let block = repo_state_block(ctx, session_id, None)?;
    mark_state_shown(session_id, &ctx.root.to_string_lossy());
    Some(block)
}

fn file_hint(ctx: &RepoContext, session_id: &str, rel: &str) -> Option<String> {
    let query = [
        ("project", ctx.cfg.project.as_str()),
        ("repo", ctx.cfg.repo.as_str()),
        ("path", rel),
    ];
    let hint_query = [("kind", "file"), query[0], query[1], query[2]];
    // the line is asked beside the file view, not after it: a hub that answers the view in time answers the line in time
    let (file, action) = std::thread::scope(|s| {
        let action = s.spawn(|| hub_get("/api/hint", &hint_query, ACTION_LINE_BUDGET_MS));
        let file = hub_get("/api/file", &query, 2000)
            .and_then(|v| serde_json::from_value::<FileView>(v).ok());
        (file, action.join().ok().flatten())
    });
    let key = format!("action:file:{rel}");
    let mut line = action
        .as_ref()
        .and_then(|a| a.get("line"))
        .and_then(Value::as_str)
        .filter(|l| !l.is_empty())
        .map(String::from);
    if line.is_some() && load_journal(ctx, session_id).is_some_and(|j| j.injected.contains(&key)) {
        line = None; // once per session
    }
    if let (Some(l), Some(f)) = (&line, &file) {
        if f.knowledge
            .iter()
            .flatten()
            .any(|k| l.contains(&k.line.title))
        {
            line = None; // the file view already says it
        }
    }
    // the hint is for work notes and knowledge items; commits only fill the room they leave
    let has_view = file.as_ref().is_some_and(|f| {
        !f.notes.is_empty() || f.knowledge.as_ref().is_some_and(|k| !k.is_empty())
    });
    if !has_view && line.is_none() {
        return None;
    }
    update_journal(ctx, session_id, |j| {
        if !j.file_hinted.iter().any(|f| f == rel) {
            j.file_hinted.push(rel.to_string());
        }
        if line.is_some() && !j.injected.contains(&key) {
            j.injected.push(key.clone());
        }
    });
    let view = match file {
        Some(f) if has_view => f,
        other => FileView {
            path: rel.to_string(),
            notes: vec![],
            knowledge: None,
            commits: vec![],
            features: other.map(|f| f.features).unwrap_or_default(),
            symbols: vec![],
        },
    };
    Some(render_file_hint(ctx, &view, line.as_deref()))
}
