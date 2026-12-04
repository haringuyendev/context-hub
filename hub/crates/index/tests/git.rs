//! Port of tests/engine-git.test.ts
mod common;

use common::{commit_all, copy_dir, fixtures, git, init_repo};
use ctxhub_core::config::{load_repo_config, CtxhubConfig};
use ctxhub_index::git::{changed_files_since, git_info};
use std::path::Path;

fn cfg() -> CtxhubConfig {
    load_repo_config(&fixtures().join("mini-his")).unwrap()
}

fn init(branch: &str, copy_fixture: bool) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    if copy_fixture {
        copy_dir(&fixtures().join("mini-his"), dir.path());
    }
    init_repo(dir.path(), branch);
    dir
}

fn commit(dir: &Path, file: &str, message: &str) -> String {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    std::fs::write(
        dir.join(file),
        format!("{message}\n{}\n", N.fetch_add(1, Ordering::Relaxed)),
    )
    .unwrap();
    commit_all(dir, message);
    git(dir, &["rev-parse", "HEAD"])
}

#[test]
fn three_commits_on_a_feature_branch_with_no_default_branch() {
    let dir = init("fix/PROJ-2498-x", true);
    let first = commit(dir.path(), "a.txt", "feat(M02F00720): a");
    commit(dir.path(), "b.txt", "fix(PROJ-2498): b");
    commit(dir.path(), "c.txt", "chore: c");
    let info = git_info(dir.path(), &cfg()).unwrap();
    assert_eq!(info.branch, "fix/PROJ-2498-x");
    assert_eq!(info.ancestors.len(), 2);
    assert!(info.ancestors.contains(&first));
    assert_eq!(info.commit, git(dir.path(), &["rev-parse", "HEAD"]));
    assert_eq!(
        info.commits
            .iter()
            .map(|c| c.message.as_str())
            .collect::<Vec<_>>(),
        vec!["chore: c", "fix(PROJ-2498): b", "feat(M02F00720): a"]
    );
    assert_eq!(info.commits[1].jira, vec!["PROJ-2498"]);
    // commit features come from the features of the files a commit changed, set when the index is assembled
    assert!(info.commits[2].features.is_empty());
    assert!(info.commits[2].jira.is_empty());
    // fallback: branch tokens only reach HEAD
    assert_eq!(info.commits[0].jira, vec!["PROJ-2498"]);
    assert_eq!(info.commits[0].author, "Tester");
    let date = &info.commits[0].date;
    let shape =
        regex::Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:Z|[+-]\d{2}:\d{2})$").unwrap();
    assert!(shape.is_match(date), "{date}");
    assert_eq!(info.commits[0].files, vec!["c.txt"]);
    assert_eq!(
        changed_files_since(dir.path(), &first).unwrap(),
        vec!["b.txt", "c.txt"]
    );
}

#[test]
fn branch_tokens_reach_only_commits_unique_to_the_branch_when_main_exists() {
    let dir = init("main", true);
    commit(dir.path(), "a.txt", "chore: a");
    git(dir.path(), &["checkout", "-q", "-b", "fix/PROJ-2498-x"]);
    commit(dir.path(), "b.txt", "feat(M02F00720): b");
    commit(dir.path(), "c.txt", "chore: c");
    let commits = git_info(dir.path(), &cfg()).unwrap().commits;
    assert_eq!(commits[0].jira, vec!["PROJ-2498"]);
    assert_eq!(commits[1].jira, vec!["PROJ-2498"]);
    assert!(commits[1].features.is_empty());
    assert!(commits[2].jira.is_empty());
}

#[test]
fn single_commit_no_ancestors_no_remote_uses_directory_name_pipe_in_subject() {
    let dir = init("main", false);
    commit(dir.path(), "a.txt", "fix: a | b");
    let info = git_info(dir.path(), &cfg()).unwrap();
    assert!(info.ancestors.is_empty());
    assert_eq!(info.repo, dir.path().file_name().unwrap().to_string_lossy());
    assert_eq!(info.commits[0].message, "fix: a | b");
}

#[test]
fn repo_name_from_remote_url_ssh_and_https() {
    let dir = init("main", false);
    commit(dir.path(), "a.txt", "chore: a");
    git(
        dir.path(),
        &[
            "remote",
            "add",
            "origin",
            "git@gitlab.com:dhs-backend/his-server.git",
        ],
    );
    assert_eq!(git_info(dir.path(), &cfg()).unwrap().repo, "his-server");
    git(
        dir.path(),
        &[
            "remote",
            "set-url",
            "origin",
            "https://gitlab.com/a/b/his-server.git",
        ],
    );
    assert_eq!(git_info(dir.path(), &cfg()).unwrap().repo, "his-server");
}

#[test]
fn detached_head_reports_branch_head() {
    let dir = init("main", false);
    let h = commit(dir.path(), "a.txt", "chore: a");
    git(dir.path(), &["checkout", "-q", "--detach", &h]);
    assert_eq!(git_info(dir.path(), &cfg()).unwrap().branch, "HEAD");
}

#[test]
fn merge_commit_has_no_files_and_does_not_break_parsing() {
    let dir = init("main", false);
    commit(dir.path(), "a.txt", "chore: a");
    git(dir.path(), &["checkout", "-q", "-b", "side"]);
    commit(dir.path(), "b.txt", "chore: b");
    git(dir.path(), &["checkout", "-q", "main"]);
    commit(dir.path(), "c.txt", "chore: c");
    git(
        dir.path(),
        &["merge", "-q", "--no-ff", "-m", "Merge side", "side"],
    );
    let commits = git_info(dir.path(), &cfg()).unwrap().commits;
    assert_eq!(commits[0].message, "Merge side");
    assert!(commits[0].files.is_empty());
    assert_eq!(commits.len(), 4);
}

#[test]
fn git_failure_throws_with_stderr() {
    let dir = tempfile::tempdir().unwrap();
    let err = git_info(dir.path(), &cfg())
        .unwrap_err()
        .to_string()
        .to_lowercase();
    assert!(err.contains("not a git repository"), "{err}");
}
