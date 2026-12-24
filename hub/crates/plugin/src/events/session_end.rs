//! The session end (plugin/core/events/session-end.ts): the notes of the session are submitted by a detached process.
use crate::adapters::AgentAdapter;
use crate::events::session_start::NO_SESSION;
use crate::events::spawn_detached;
use crate::events::stop::{
    clean_refs, collect_pending_note, mark_noted, note_base, submit_note, touched_repos,
};
use crate::journal::enrolled_journal;
use crate::repo::RepoContext;
use crate::work::{note_refs, session_work, unnoted};
use serde_json::Value;

/// The agent gives a session-end hook about a second, so the work runs in a detached process and the hook returns at once.
pub fn on_session_end(a: &AgentAdapter, input: &Value) -> Option<String> {
    let session_id = Some(a.session_id(input))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| NO_SESSION.to_string());
    let _ = spawn_detached(
        &[
            "hook",
            "--session-end-job",
            &a.cwd(input),
            &session_id,
            a.id,
        ],
        None,
    ); // no job is no reason to fail a hook
    None
}

/// The body of the detached process, for the session folder's repo and every repo the session touched (no cap: there is no hook budget
/// here), each on its own so one failing repo does not stop the others. agent: the adapter id the notes carry.
pub fn run_session_end_job(cwd: &str, session_id: &str, agent: Option<&str>) {
    let repos = touched_repos(cwd, session_id);
    std::thread::scope(|s| {
        for ctx in &repos {
            s.spawn(move || end_repo(ctx, session_id, agent));
        }
    });
}

/// Submit the repo's pending note file, then record what is still un-noted as an automatic note.
fn end_repo(ctx: &RepoContext, session_id: &str, agent: Option<&str>) {
    let Some(j) = enrolled_journal(ctx, session_id) else {
        return;
    };
    collect_pending_note(ctx, &j, true, agent);
    let Some(fresh) = enrolled_journal(ctx, session_id) else {
        return;
    };
    let work = unnoted(&session_work(ctx, &fresh), &fresh);
    if work.files.is_empty() && work.commits.is_empty() {
        return;
    }
    let refs = clean_refs(note_refs(ctx, &work));
    let mut note = note_base(ctx, &fresh, &work, refs, agent);
    note.auto = true;
    submit_note(ctx, &note);
    mark_noted(ctx, &fresh, &work);
}
