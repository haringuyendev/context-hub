//! Shared by the graph tests: parse sources the way the indexer will and read the fixture repos.
#![allow(dead_code)]

use ctxhub_index::csharp::parse_csharp;
use ctxhub_index::resolve::ParsedFiles;
use ctxhub_index::typescript::parse_ts;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures")
}

fn list_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            list_files(root, &path, out);
        } else {
            out.push(
                path.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
}

/// Every file of a fixture repo as (path, text), sorted by path.
pub fn files_of(root: &Path) -> Vec<(String, String)> {
    let mut names = Vec::new();
    list_files(root, root, &mut names);
    names.sort();
    names
        .into_iter()
        .map(|f| {
            (
                String::from_utf8_lossy(&std::fs::read(root.join(&f)).unwrap()).into_owned(),
                f,
            )
        })
        .map(|(t, f)| (f, t))
        .collect()
}

/// A fixture repo without its `docs/` folder.
pub fn fixture(root: &Path) -> Vec<(String, String)> {
    files_of(root)
        .into_iter()
        .filter(|(f, _)| !f.starts_with("docs/"))
        .collect()
}

/// Parse every .cs/.ts/.tsx source and keep all the texts.
pub fn context_of<A: AsRef<str>, B: AsRef<str>>(sources: &[(A, B)]) -> ParsedFiles {
    let mut files = ParsedFiles::default();
    for (path, text) in sources {
        let (path, text) = (path.as_ref(), text.as_ref());
        if path.ends_with(".cs") {
            files.cs.push(parse_csharp(path, text));
        } else if path.ends_with(".ts") || path.ends_with(".tsx") {
            files.ts.push(parse_ts(path, text));
        }
        files.sources.insert(path.to_string(), text.to_string());
    }
    files
}

/// Runs git in `dir`; panics with its stderr on failure. Returns trimmed stdout.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Recursive copy that leaves out any local `.ctxhub` engine state.
pub fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() == ".ctxhub" {
            continue;
        }
        let to = dst.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), &to).unwrap();
        }
    }
}

pub fn init_repo(dir: &Path, branch: &str) {
    git(dir, &["init", "-q", "-b", branch]);
    git(dir, &["config", "user.name", "Tester"]);
    git(dir, &["config", "user.email", "t@example.com"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
}

pub fn commit_all(dir: &Path, message: &str) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// A fixture copied into a fresh git repo with one commit.
pub fn fixture_repo(name: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&fixtures().join(name), dir.path());
    init_repo(dir.path(), "main");
    commit_all(dir.path(), "chore: import");
    dir
}

/// The TS tests reset `CTXHUB_WORKDIR` before each case; no test here sets it, so unsetting pins the default (`<repo>/.ctxhub`).
pub fn clear_workdir() {
    std::env::remove_var("CTXHUB_WORKDIR");
}
