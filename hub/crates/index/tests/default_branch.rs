//! rust-debt-cleanup Task 8: the default branch enroll gives the hub. The repo context-hub was enrolled as `main` while it uses `master`:
//! without origin/HEAD, enroll fell back to "main" whatever the repo had.
mod common;
use common::{commit_all, init_repo};
use ctxhub_index::setup::default_branch;
use std::path::Path;

fn git(dir: &Path, args: &[&str]) {
    let ok = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

fn repo(branch: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    init_repo(dir.path(), branch);
    std::fs::write(dir.path().join("a.txt"), "a\n").unwrap();
    commit_all(dir.path(), "first");
    dir
}

#[test]
fn without_origin_head_a_local_master_is_the_default_not_main() {
    let d = repo("master");
    assert_eq!(default_branch(d.path()), "master");
}

#[test]
fn without_origin_head_main_wins_over_master_and_over_the_branch_checked_out() {
    let d = repo("main");
    git(d.path(), &["branch", "master"]);
    git(d.path(), &["checkout", "-q", "-b", "feat/x"]);
    assert_eq!(default_branch(d.path()), "main");
}

#[test]
fn without_origin_head_or_main_or_master_the_branch_checked_out() {
    let d = repo("trunk");
    assert_eq!(default_branch(d.path()), "trunk");
}

#[test]
fn origin_head_decides_when_there_is_one() {
    let d = repo("master");
    git(d.path(), &["branch", "develop"]);
    git(
        d.path(),
        &["update-ref", "refs/remotes/origin/develop", "HEAD"],
    );
    git(
        d.path(),
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/develop",
        ],
    );
    assert_eq!(default_branch(d.path()), "develop");
}
