//! Port of tests/engine-folder.test.ts
mod hubtest;

use ctxhub_core::config::{default_exclude, Conventions};
use ctxhub_core::format::is_valid_index;
use ctxhub_index::folder::{list_folder_files, FOLDER_MAX_FILES};
use hubtest::{ctxhub, git, put, read_json, real, Hub, Tmp};
use serde_json::json;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn folder_exclude() -> Vec<String> {
    default_exclude(Conventions::Folder)
}

// listFolderFiles

#[test]
fn list_folder_files_skips_excluded_entries_nested_repos_and_stops_at_the_cap() {
    let root = Tmp::default().dir();
    for f in [
        "b.txt",
        "a.md",
        "sub dir/Tệp con.txt",
        ".env",
        "deep/.env.local",
        "node_modules/x/index.js",
        "keys/server.pem",
        ".ctxhub/repo.json",
        "nested/inner.txt",
        "wt/inner.txt",
        "keep/ok.txt",
    ] {
        put(&root, f, if f == "a.md" { "# a" } else { "x" });
    }
    std::fs::create_dir(root.join("nested").join(".git")).unwrap();
    std::fs::write(root.join("wt").join(".git"), "gitdir: /elsewhere").unwrap(); // a worktree has a .git file

    let files = list_folder_files(&root, &folder_exclude(), FOLDER_MAX_FILES);
    assert_eq!(
        files,
        vec!["a.md", "b.txt", "keep/ok.txt", "sub dir/Tệp con.txt"]
    );
    let mut sorted = files.clone();
    sorted.sort();
    assert_eq!(files, sorted);

    for i in 0..12 {
        put(&root, &format!("many/f{i:02}.txt"), "x");
    }
    assert_eq!(list_folder_files(&root, &folder_exclude(), 5).len(), 5);
    assert_eq!(list_folder_files(&root, &folder_exclude(), 100).len(), 16);
}

#[test]
fn symlinks_are_neither_listed_nor_followed_so_a_loop_ends() {
    let mut tmp = Tmp::default();
    let (root, outside) = (tmp.dir(), tmp.dir());
    put(&outside, "secret.txt", "x");
    put(&root, "real/a.txt", "x");
    std::os::unix::fs::symlink(&root, root.join("real").join("loop")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("link-out")).unwrap();
    std::os::unix::fs::symlink(outside.join("secret.txt"), root.join("link.txt")).unwrap();
    assert_eq!(
        list_folder_files(&root, &folder_exclude(), FOLDER_MAX_FILES),
        vec!["real/a.txt"]
    );
}

#[test]
fn an_unreadable_subfolder_is_skipped() {
    let root = Tmp::default().dir();
    put(&root, "ok.txt", "x");
    put(&root, "locked/hidden.txt", "x");
    let locked = root.join("locked");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let files = list_folder_files(&root, &folder_exclude(), FOLDER_MAX_FILES);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(files.contains(&"ok.txt".to_string()));
}

#[test]
fn the_folder_excludes_cover_the_generic_ones_and_the_workdir() {
    let folder = folder_exclude();
    for p in default_exclude(Conventions::Generic) {
        assert!(folder.contains(&p), "{p}");
    }
    assert!(folder.contains(&".ctxhub/**".to_string()));
}

// a folder index

#[test]
fn a_folder_index_has_files_and_markdown_docs_and_no_commits() {
    let mut tmp = Tmp::default();
    let root = tmp.dir();
    put(
        &root,
        "readme.md",
        "# Quy trình\n\nBước một.\npassword = hunter2hunter2\n",
    );
    put(&root, "src/a.txt", "x");
    put(&root, ".env", "TOKEN=abc");
    put(&root, "cert.pem", "-----BEGIN-----");
    put(
        &root,
        "ctxhub.json",
        &json!({ "conventions": "folder", "project": "medviet", "exclude": folder_exclude() })
            .to_string(),
    );

    // no git process may start: a fake git on PATH records every call
    let bin = tmp.dir();
    let calls = bin.join("calls.log");
    let fake = bin.join("git");
    std::fs::write(
        &fake,
        format!("#!/bin/sh\necho \"$@\" >> '{}'\nexit 1\n", calls.display()),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let r = ctxhub(
        &["index", "run", "--full", "--repo", &s(&root)],
        None,
        &[("PATH", &path)],
    );
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert!(!calls.exists());

    let mut gz = String::new();
    flate2::read::GzDecoder::new(
        std::fs::File::open(root.join(".ctxhub").join("index.json.gz")).unwrap(),
    )
    .read_to_string(&mut gz)
    .unwrap();
    let index: serde_json::Value = serde_json::from_str(&gz).unwrap();
    for (k, v) in [
        ("branch", json!("")),
        ("commit", json!("")),
        ("ancestors", json!([])),
        ("commits", json!([])),
    ] {
        assert_eq!(index[k], v, "{k}");
    }
    assert_eq!(
        index["files"],
        json!(["ctxhub.json", "readme.md", "src/a.txt"])
    );
    let docs = index["docs"].as_array().unwrap();
    assert!(!docs.is_empty());
    assert!(docs.iter().all(|d| d["loc"]["file"] == "readme.md"));
    assert!(!gz.contains("hunter2hunter2"));
    assert!(!gz.contains(&s(&root)));
}

// index validation for a folder

#[test]
fn an_empty_branch_and_commit_are_valid_only_together_and_with_no_commits() {
    let base = |branch: &str, commit: &str| json!({ "engine_version": "1.0.0", "repo": "r", "ancestors": [], "files": [], "branch": branch, "commit": commit });
    let with = |mut v: serde_json::Value, commits: serde_json::Value| {
        v["commits"] = commits;
        v
    };
    assert!(is_valid_index(&with(base("", ""), json!([]))));
    assert!(is_valid_index(&base("", "")));
    assert!(!is_valid_index(&base("main", "")));
    assert!(!is_valid_index(&base("", "abc123")));
    let commit = json!({ "hash": "a", "date": "d", "author": "x", "message": "m", "files": [], "features": [], "tickets": [], "loc": { "file": "git:a", "line": 1 } });
    assert!(!is_valid_index(&with(base("", ""), json!([commit]))));
    assert!(is_valid_index(&with(base("main", "abc123"), json!([]))));
    let mut no_repo = base("", "");
    no_repo["repo"] = json!("");
    assert!(!is_valid_index(&no_repo));
}

// ctxhub-index enroll of a folder

#[test]
fn enroll_registers_a_non_git_folder_with_the_folder_convention() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let root = tmp.dir().join("Thư mục tài liệu");
    put(&root, "a.md", "# a");
    let real = real(&root);
    let r = hub.enroll(&["--project", "medviet", "--repo", &format!("{}/", s(&root))]);
    assert_eq!(r.stderr, "");
    assert_eq!(r.code, 0);
    assert!(r.stdout.contains("folder"));
    let found = ctxhub_store::repos::find_repo_by_path(&hub.store, &s(&real))
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            found.project.as_str(),
            found.repo.as_str(),
            found.origin.as_str()
        ),
        ("medviet", "Thư mục tài liệu", "")
    );
    assert_eq!(found.local_path, Some(s(&real)));
    assert_eq!(found.conventions, Conventions::Folder);
    assert_eq!(found.exclude, folder_exclude());
    let cached = read_json(&root.join(".ctxhub").join("repo.json"));
    assert_eq!(
        (
            cached["repo"].as_str(),
            cached["local_path"].as_str(),
            cached["conventions"].as_str()
        ),
        (
            Some("Thư mục tài liệu"),
            Some(s(&real).as_str()),
            Some("folder")
        )
    );
    assert!(!root.join(".git").exists()); // no git repo was made or touched
    assert!(hub
        .enroll(&["--project", "medviet", "--repo", &s(&root)])
        .stdout
        .contains("cập nhật"));
    assert_eq!(
        hub.enroll(&[
            "--project",
            "medviet",
            "--repo",
            &s(&root),
            "--conventions",
            "generic"
        ])
        .code,
        1
    ); // a folder is always "folder"
}

#[test]
fn a_folder_inside_a_git_repo_is_refused_and_nothing_is_written() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let top = tmp.dir();
    git(&top, &["init", "-q", "-b", "main"]);
    put(&top, "sub/a.md", "# a");
    let r = hub.enroll(&["--project", "medviet", "--repo", &s(&top.join("sub"))]);
    assert_eq!(r.code, 1);
    assert!(r.stderr.contains("thư mục nằm trong repo git"));
    assert!(r.stderr.contains(&s(&real(&top))));
    assert_eq!(hub.repos().len(), 0);
    assert!(!top.join("sub").join(".ctxhub").exists());
    assert!(!top.join(".ctxhub").exists());
}

#[test]
fn a_path_to_a_missing_folder_is_an_error() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let r = hub.enroll(&[
        "--project",
        "medviet",
        "--repo",
        &s(&tmp.dir().join("nope")),
    ]);
    assert_eq!(r.code, 1);
    assert_eq!(hub.repos().len(), 0);
}

#[test]
fn all_does_not_enrol_a_folder_without_git() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let parent = tmp.dir();
    put(&parent, "plain/a.md", "x");
    let r = hub.enroll(&["--project", "medviet", "--all", &s(&parent)]);
    assert_eq!(r.code, 1);
    assert_eq!(hub.repos().len(), 0);
}

#[test]
fn a_differently_cased_path_to_the_same_folder_is_the_same_repo() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let root = tmp.dir().join("MixedCase");
    put(&root, "a.md", "x");
    let swapped = std::path::PathBuf::from(s(&root).replace("MixedCase", "mixedcase"));
    if !swapped.exists() {
        return; // a case-sensitive filesystem: two names are two folders
    }
    assert_eq!(
        hub.enroll(&["--project", "medviet", "--repo", &s(&root)])
            .code,
        0
    );
    let again = hub.enroll(&["--project", "medviet", "--repo", &s(&swapped)]);
    assert_eq!(again.code, 0);
    assert!(again.stdout.contains("cập nhật"));
    assert_eq!(hub.repos().len(), 1);
}
