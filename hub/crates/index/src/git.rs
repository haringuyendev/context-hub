//! Repository metadata from the `git` binary. Port of engine/git.ts.

use crate::features::extract_feature_codes;
use anyhow::{bail, Context, Result};
use ctxhub_core::config::CtxhubConfig;
use ctxhub_core::format::Commit;
use regex::Regex;
use std::collections::HashSet;
use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;

const RS: char = '\x1e';
const US: char = '\x1f';

static JIRA_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?-u:\b)[A-Z]{2,10}-[0-9]+(?-u:\b)").unwrap());

#[derive(Debug, Clone, PartialEq)]
pub struct GitInfo {
    pub repo: String,
    pub branch: String,
    pub commit: String,
    pub ancestors: Vec<String>,
    pub commits: Vec<Commit>,
}

fn run(root: &Path, args: &[&str]) -> Result<std::process::Output> {
    Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .with_context(|| format!("cannot run git {}", args.join(" ")))
}

/// Runs git in `root`; fails with its stderr on a non-zero exit.
pub fn git(root: &Path, args: &[&str]) -> Result<String> {
    let out = run(root, args)?;
    if !out.status.success() {
        bail!(
            "git {} failed ({}): {}",
            args.join(" "),
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Like `git`, but a non-zero exit is just `ok: false`.
pub fn git_lenient(root: &Path, args: &[&str]) -> (bool, String) {
    match run(root, args) {
        Ok(out) => (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        ),
        Err(_) => (false, String::new()),
    }
}

fn lines(s: &str) -> Vec<String> {
    s.split('\n')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect()
}

fn unique(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    items
        .into_iter()
        .filter(|i| seen.insert(i.clone()))
        .collect()
}

fn jira_keys(text: &str) -> Vec<String> {
    unique(JIRA_RE.find_iter(text).map(|m| m.as_str().to_string()))
}

pub fn repo_name(root: &Path) -> String {
    let url = git(root, &["config", "--get", "remote.origin.url"])
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    match url.split(['/', ':']).rfind(|s| !s.is_empty()) {
        None => std::path::absolute(root)
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default(),
        Some(last) => last.strip_suffix(".git").unwrap_or(last).to_string(),
    }
}

fn ref_exists(root: &Path, r: &str) -> bool {
    git(root, &["rev-parse", "--verify", "--quiet", r]).is_ok()
}

/// Hashes of commits unique to HEAD versus the default branch; just HEAD when that ref is missing.
fn branch_only_commits(root: &Path, default_branch: &str, head: &str) -> HashSet<String> {
    for r in [
        format!("refs/heads/{default_branch}"),
        format!("refs/remotes/origin/{default_branch}"),
    ] {
        if ref_exists(root, &r) {
            let range = format!("{r}..HEAD");
            return git(root, &["rev-list", &range])
                .map(|o| lines(&o).into_iter().collect())
                .unwrap_or_default();
        }
    }
    HashSet::from([head.to_string()])
}

fn parse_log(raw: &str) -> Vec<(String, String, String, String, Vec<String>)> {
    raw.split(RS)
        .filter(|r| !r.trim().is_empty())
        .map(|record| {
            let mut parts = record.strip_prefix('\n').unwrap_or(record).split(US);
            let mut next = || parts.next().unwrap_or("").to_string();
            let (hash, date, author, message, files) = (next(), next(), next(), next(), next());
            (hash, date, author, message, lines(&files))
        })
        .collect()
}

pub fn git_info(root: &Path, cfg: &CtxhubConfig) -> Result<GitInfo> {
    let repo = repo_name(root);
    let branch = git(root, &["rev-parse", "--abbrev-ref", "HEAD"])?
        .trim()
        .to_string();
    let commit = git(root, &["rev-parse", "HEAD"])?.trim().to_string();
    // a single-commit repo has no HEAD~1
    let ancestors = git(root, &["rev-list", "--max-count=50", "HEAD~1"])
        .map(|o| lines(&o))
        .unwrap_or_default();

    let format = format!("--format={RS}%H{US}%cI{US}%an{US}%s{US}");
    let raw = git(root, &["log", "-200", "--name-only", &format])?;
    let branch_text = if branch == "HEAD" {
        ""
    } else {
        branch.as_str()
    };
    let branch_features = extract_feature_codes(branch_text, cfg);
    let branch_jira = jira_keys(branch_text);
    let only = branch_only_commits(root, &cfg.default_branch, &commit);

    let commits = parse_log(&raw)
        .into_iter()
        .map(|(hash, date, author, message, files)| {
            let own = only.contains(&hash);
            let features = unique(
                extract_feature_codes(&message, cfg)
                    .into_iter()
                    .chain(if own { branch_features.clone() } else { vec![] }),
            );
            let jira = unique(jira_keys(&message).into_iter().chain(if own {
                branch_jira.clone()
            } else {
                vec![]
            }));
            Commit {
                hash,
                date,
                author,
                message,
                features,
                jira,
                files,
            }
        })
        .collect();
    Ok(GitInfo {
        repo,
        branch,
        commit,
        ancestors,
        commits,
    })
}

pub fn changed_files_since(root: &Path, from_commit: &str) -> Result<Vec<String>> {
    Ok(lines(&git(
        root,
        &["diff", "--name-only", from_commit, "HEAD"],
    )?))
}
