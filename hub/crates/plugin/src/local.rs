//! Sessions in a folder the hub does not know: their journal is kept on this machine only, so hub_resume works in any folder. Nothing here
//! asks the hub, and nothing journaled here is queued for it (`RepoContext::is_local`). The folder a session started in gets a
//! `project.json` marker in its workdir; every later lookup needs that marker, so no other folder is ever written for. Off with
//! CTXHUB_SESSION_LOG=0, and with CTXHUB_WORKDIR, where all folders share one directory and a marker would name none of them.
use crate::journal::{journal_exists, start_journal};
use crate::repo::{cached_context, real_path, resolve, root_of_dir, write_atomic, RepoContext};
use crate::session_log::session_log_enabled;
use crate::types::RepoConfig;
use ctxhub_core::config::{make_workdir, project_dir_of, workdir_of, workdir_overridden};
use serde_json::json;
use std::path::{Path, PathBuf};

const MARKER: &str = "project.json";

fn enabled() -> bool {
    session_log_enabled() && !workdir_overridden()
}

fn real_dir(dir: &Path) -> PathBuf {
    real_path(&resolve(&std::env::current_dir().unwrap_or_default(), dir))
}

/// `git` is false even in a git repo: no hook runs git for a folder the hub does not know.
fn context(root: PathBuf) -> RepoContext {
    RepoContext {
        workdir: project_dir_of(&root),
        root,
        git: false,
        branch: String::new(),
        head: String::new(),
        cfg: RepoConfig::default(),
    }
}

/// The marked folders at or above `dir`, nearest first. One the hub turned out to know has an enrolment cache by now and is local no more.
fn marked(dir: &Path) -> impl Iterator<Item = RepoContext> {
    let start = real_dir(dir);
    let all: Vec<PathBuf> = if enabled() {
        start.ancestors().map(Path::to_path_buf).collect()
    } else {
        vec![]
    };
    all.into_iter()
        .map(context)
        .filter(|c| c.workdir.join(MARKER).is_file() && !c.workdir.join("repo.json").exists())
}

/// The folder of this session at or above `dir`: the nearest marked one that holds its journal.
pub fn local_session(dir: &Path, session_id: &str) -> Option<RepoContext> {
    marked(dir).find(|c| journal_exists(c, session_id))
}

/// As `local_session`, starting the journal when the session has none yet: in the git repo that holds `dir`, else in `dir` itself.
pub fn start_local(dir: &Path, session_id: &str) -> Option<RepoContext> {
    if !enabled() || dir.as_os_str().is_empty() {
        return None;
    }
    if let Some(found) = local_session(dir, session_id) {
        start_journal(&found, session_id); // marks one that was begun while the repo was enrolled
        return Some(found);
    }
    let real = real_dir(dir);
    if !real.is_dir() {
        return None;
    }
    let mut ctx = context(root_of_dir(&real).unwrap_or(real));
    ctx.workdir = workdir_of(&ctx.root); // takes over the `.ctxhub/` of an earlier version
    make_workdir(&ctx.workdir).ok()?;
    let marker = ctx.workdir.join(MARKER);
    if !marker.is_file() {
        write_atomic(&marker, &json!({ "path": ctx.root }).to_string()).ok()?;
    }
    start_journal(&ctx, session_id);
    Some(ctx)
}

/// `start_local` before the hub is asked, for a folder no file here says anything about: the answer may come after the hook's budget, and
/// the journal must not wait for it. Should the hub know the repo after all, the journal is already in its workdir (`start_journal`).
pub fn start_unknown(dir: &Path, session_id: &str) -> Option<RepoContext> {
    let known = root_of_dir(&real_dir(dir))
        .is_some_and(|root| root.join("ctxhub.json").exists() || cached_context(&root).is_some());
    if known {
        return None;
    }
    start_local(dir, session_id)
}

/// Where the session's records go for a command run in `dir`: the enrolled repo from its cache, else the session's own local folder.
/// No process, no hub call.
pub fn session_context(dir: &Path, session_id: &str) -> Option<RepoContext> {
    root_of_dir(&real_dir(dir))
        .and_then(|root| cached_context(&root))
        .or_else(|| local_session(dir, session_id))
}

/// The folder whose journals hub_resume reads for `dir`: the enrolled repo, else the nearest folder a session was started in.
pub fn resume_context(dir: &Path) -> Option<RepoContext> {
    root_of_dir(&real_dir(dir))
        .and_then(|root| cached_context(&root))
        .or_else(|| marked(dir).next())
}
