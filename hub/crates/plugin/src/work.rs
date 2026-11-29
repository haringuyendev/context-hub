//! What a session changed in a repo (plugin/core/work.ts): the files it edited, the files that became dirty, its own commits, and the
//! references a note carries.
use crate::journal::{dirty_files, Journal};
use crate::repo::{git, relative, resolve, RepoContext};
use crate::types::NoteRefs;
use fancy_regex::Regex;
use std::collections::HashSet;
use std::path::Path;
use std::sync::LazyLock;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionWork {
    pub files: Vec<String>,
    pub commits: Vec<String>,
    pub dirty: bool,
}

static TICKET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?<![A-Za-z0-9])[A-Z][A-Z0-9]+-[0-9]+(?![0-9])").unwrap());
const COMMIT_MARK: &str = "\u{1}";

fn unique(xs: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    xs.into_iter().filter(|x| seen.insert(x.clone())).collect()
}

/// Repo-relative form of `path`, or None when it lies outside the repo or inside the plugin's own workdir.
fn repo_relative(ctx: &RepoContext, path: &str) -> Option<String> {
    let rel = relative(&ctx.root, &resolve(&ctx.root, Path::new(path)));
    if rel.is_empty() || rel.starts_with("..") || Path::new(&rel).is_absolute() {
        return None;
    }
    let work = relative(&ctx.root, &ctx.workdir);
    if !work.is_empty()
        && !work.starts_with("..")
        && (rel == work || rel.starts_with(&format!("{work}/")))
    {
        return None;
    }
    Some(rel)
}

/// Commits in `start_head..HEAD` made by this user (committer email) and authored since the session began, newest first, with their
/// files. Merges are a pull's, not work; the author date survives a rebase, so a replayed older commit stays out.
fn own_commits(ctx: &RepoContext, j: &Journal) -> (Vec<String>, Vec<String>) {
    let none = (vec![], vec![]);
    let Some(email) = git(&ctx.root, &["config", "user.email"]).filter(|e| !e.is_empty()) else {
        return none;
    };
    // quotePath off: a non-ASCII path comes back as itself, not as a C-quoted string
    let range = format!("{}..HEAD", j.start_head);
    let format = format!("--format={COMMIT_MARK}%H\t%ce\t%aI");
    let Some(log) = git(
        &ctx.root,
        &[
            "-c",
            "core.quotePath=false",
            "log",
            "--no-merges",
            &range,
            "--name-only",
            &format,
        ],
    )
    .filter(|l| !l.is_empty()) else {
        return none;
    };
    let started = chrono::DateTime::parse_from_rfc3339(&j.started_at)
        .map(|t| t.timestamp())
        .ok();
    let since = started.map(|s| s * 1000); // commit dates have whole seconds
    let (mut hashes, mut files) = (vec![], vec![]);
    for block in log.split(COMMIT_MARK).skip(1) {
        let mut lines = block.split('\n');
        let head = lines.next().unwrap_or("");
        let mut fields = head.split('\t');
        let (hash, committer, date) = (
            fields.next().unwrap_or(""),
            fields.next().unwrap_or(""),
            fields.next().unwrap_or(""),
        );
        let authored = chrono::DateTime::parse_from_rfc3339(date)
            .map(|t| t.timestamp_millis())
            .ok();
        if committer != email || !matches!((authored, since), (Some(a), Some(s)) if a >= s) {
            continue;
        }
        hashes.push(hash.to_string());
        files.extend(lines.filter(|l| !l.is_empty()).map(String::from));
    }
    (hashes, files)
}

/// What this session changed: files it edited through tools, files that became dirty since it began, and its own commits.
pub fn session_work(ctx: &RepoContext, j: &Journal) -> SessionWork {
    if !ctx.git {
        // a folder: only what the tools edited, and no git to ask
        return SessionWork {
            files: unique(j.edited.iter().filter_map(|p| repo_relative(ctx, p))),
            commits: vec![],
            dirty: false,
        };
    }
    let before: HashSet<&String> = j.start_dirty.iter().collect();
    let now_dirty: Vec<String> = dirty_files(&ctx.root)
        .into_iter()
        .filter(|p| !before.contains(p))
        .collect();
    let (hashes, commit_files) = own_commits(ctx, j);
    let files = unique(
        j.edited
            .iter()
            .cloned()
            .chain(now_dirty.iter().cloned())
            .chain(commit_files)
            .filter_map(|p| repo_relative(ctx, &p)),
    );
    let dirty_now: HashSet<&String> = now_dirty.iter().collect();
    let dirty = files.iter().any(|f| dirty_now.contains(f));
    SessionWork {
        files,
        commits: hashes,
        dirty,
    }
}

/// `work` without what the last note already covered: its files, and commits up to `noted_head` (commits are newest first).
pub fn unnoted(work: &SessionWork, j: &Journal) -> SessionWork {
    let noted: HashSet<&String> = j.noted_files.iter().collect();
    let files: Vec<String> = work
        .files
        .iter()
        .filter(|f| !noted.contains(f))
        .cloned()
        .collect();
    let at = j
        .noted_head
        .as_ref()
        .and_then(|h| work.commits.iter().position(|c| c == h));
    let commits = match at {
        Some(at) => work.commits[..at].to_vec(),
        None => work.commits.clone(),
    };
    let dirty = work.dirty && !files.is_empty();
    SessionWork {
        files,
        commits,
        dirty,
    }
}

/// References for a note: the files, plus feature codes and tickets found in branch name, commit messages and paths.
pub fn note_refs(ctx: &RepoContext, work: &SessionWork) -> NoteRefs {
    let messages = if work.commits.is_empty() {
        String::new()
    } else {
        let mut args: Vec<&str> = vec!["log", "--no-walk=unsorted", "--format=%B"];
        args.extend(work.commits.iter().map(String::as_str));
        git(&ctx.root, &args).unwrap_or_default()
    };
    let text = [ctx.branch.as_str(), &messages]
        .into_iter()
        .chain(work.files.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    let mut features = vec![];
    if !ctx.cfg.feature_regex.is_empty() {
        // a broken feature_regex only costs the feature codes
        if let Ok(re) = Regex::new(&ctx.cfg.feature_regex) {
            features = re
                .find_iter(&text)
                .filter_map(Result::ok)
                .map(|m| m.as_str().to_string())
                .collect();
        }
    }
    let tickets = TICKET
        .find_iter(&text)
        .filter_map(Result::ok)
        .map(|m| m.as_str().to_string());
    NoteRefs {
        files: work.files.clone(),
        symbols: vec![],
        features: unique(features),
        tickets: unique(tickets),
    }
}
