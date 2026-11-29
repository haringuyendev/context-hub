//! Port of tests/plugin-work.test.ts
mod common;

use common::{git, put};
use ctxhub_plugin::journal::{start_journal, Journal};
use ctxhub_plugin::repo::RepoContext;
use ctxhub_plugin::types::RepoConfig;
use ctxhub_plugin::work::{note_refs, session_work, unnoted, SessionWork};
use std::path::Path;

const FEATURE_REGEX: &str = "(?<![A-Za-z0-9])([A-Z][A-Z0-9]{1,2})F([0-9]{5})(?![0-9])";

fn commit(root: &Path, rel: &str, message: &str, email: &str) {
    put(root, rel, message);
    git(root, &["add", "--", rel]);
    git(
        root,
        &[
            "-c",
            &format!("user.email={email}"),
            "commit",
            "-q",
            "-m",
            message,
        ],
    );
}

fn make_repo(branch: &str) -> (RepoContext, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    git(&root, &["init", "-q", "-b", branch]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["config", "user.name", "T"]);
    commit(&root, "a.cs", "init", "t@example.com");
    let head = git(&root, &["rev-parse", "HEAD"]);
    let cfg = RepoConfig {
        project: "p".into(),
        repo: "r".into(),
        conventions: "his-server".into(),
        default_branch: "main".into(),
        feature_regex: FEATURE_REGEX.into(),
        ..Default::default()
    };
    (
        RepoContext {
            workdir: root.join(".ctxhub"),
            root,
            git: true,
            branch: branch.into(),
            head,
            cfg,
        },
        dir,
    )
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn session_work_counts_tool_edits_new_dirty_files_and_session_commits() {
    let (ctx, _d) = make_repo("main");
    let mut j = start_journal(&ctx, "s1");
    put(&ctx.root, "x1.cs", "x");
    git(&ctx.root, &["add", "x1.cs"]);
    git(&ctx.root, &["commit", "-q", "-m", "add x1"]);
    put(&ctx.root, "x2.cs", "x");
    put(&ctx.root, "y.cs", "x"); // written by a shell command, not through a tool
    j.edited = strs(&["x1.cs", "x2.cs"]);
    let work = session_work(&ctx, &j);
    assert_eq!(sorted(work.files), strs(&["x1.cs", "x2.cs", "y.cs"]));
    assert_eq!(work.commits.len(), 1);
    assert!(work.dirty);
}

#[test]
fn pulled_commits_and_files_dirty_before_the_session_do_not_count() {
    let (ctx, _d) = make_repo("main");
    put(&ctx.root, "old-dirty.cs", "x");
    let j = start_journal(&ctx, "s1");
    for n in [1, 2, 3] {
        commit(
            &ctx.root,
            &format!("theirs{n}.cs"),
            &format!("theirs {n}"),
            "other@example.com",
        );
    }
    put(&ctx.root, "mine.cs", "x");
    let work = session_work(&ctx, &j);
    assert_eq!(work.files, strs(&["mine.cs"]));
    assert!(work.commits.is_empty());
}

#[test]
fn a_new_file_inside_a_new_directory_is_listed_by_its_own_path() {
    let (ctx, _d) = make_repo("main");
    let j = start_journal(&ctx, "s1");
    put(&ctx.root, "M02/M02F00720Service.cs", "x");
    assert_eq!(
        session_work(&ctx, &j).files,
        strs(&["M02/M02F00720Service.cs"])
    );
}

#[test]
fn files_under_the_workdir_never_count() {
    let (ctx, _d) = make_repo("main");
    let mut j = start_journal(&ctx, "s1");
    put(&ctx.root, ".ctxhub/outbox/n.json", "x");
    j.edited = vec![
        ctx.workdir
            .join("sessions")
            .join("s1.json")
            .to_string_lossy()
            .into_owned(),
        ctx.root.join("real.cs").to_string_lossy().into_owned(),
    ];
    put(&ctx.root, "real.cs", "x");
    assert_eq!(session_work(&ctx, &j).files, strs(&["real.cs"]));
}

#[test]
fn a_merge_pull_made_in_the_session_is_not_session_work() {
    let (mut ctx, _d) = make_repo("main");
    git(&ctx.root, &["checkout", "-q", "-b", "upstream"]);
    commit(&ctx.root, "theirs.cs", "theirs", "other@example.com");
    git(&ctx.root, &["checkout", "-q", "main"]);
    commit(
        &ctx.root,
        "local.cs",
        "local before the session",
        "t@example.com",
    );
    ctx.head = git(&ctx.root, &["rev-parse", "HEAD"]); // the session starts here
    let j = start_journal(&ctx, "s1");
    git(
        &ctx.root,
        &["merge", "-q", "--no-ff", "--no-edit", "upstream"],
    ); // what `git pull` does without --rebase
    let work = session_work(&ctx, &j);
    assert!(work.commits.is_empty());
    assert!(work.files.is_empty());
}

#[test]
fn pull_rebase_an_older_local_commit_replayed_in_the_session_is_not_session_work() {
    let (ctx, _d) = make_repo("main");
    git(&ctx.root, &["checkout", "-q", "-b", "upstream"]);
    commit(&ctx.root, "theirs.cs", "theirs", "other@example.com");
    git(&ctx.root, &["checkout", "-q", "main"]);
    put(&ctx.root, "old-local.cs", "x");
    git(&ctx.root, &["add", "old-local.cs"]);
    let r = std::process::Command::new("git")
        .args(["commit", "-q", "-m", "unpushed, older"])
        .current_dir(&ctx.root)
        .env("GIT_AUTHOR_DATE", "2020-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2020-01-01T00:00:00Z")
        .output()
        .unwrap();
    assert!(r.status.success());
    let j = start_journal(&ctx, "s1");
    git(&ctx.root, &["rebase", "-q", "upstream"]); // replays old-local.cs with a new committer date
    let work = session_work(&ctx, &j);
    assert!(work.files.is_empty());
    assert!(work.commits.is_empty());
}

#[test]
fn a_committed_file_with_a_non_ascii_name_is_listed_by_its_real_path() {
    let (ctx, _d) = make_repo("main");
    let j = start_journal(&ctx, "s1");
    commit(&ctx.root, "tài-liệu.md", "thêm tài liệu", "t@example.com");
    let work = session_work(&ctx, &j);
    assert_eq!(work.files, strs(&["tài-liệu.md"]));
    assert_eq!(work.commits.len(), 1);
}

#[test]
fn unnoted_removes_files_and_commits_already_noted() {
    let j = Journal {
        noted_files: strs(&["a.cs"]),
        noted_head: Some("c2".into()),
        ..Default::default()
    };
    let out = unnoted(
        &SessionWork {
            files: strs(&["a.cs", "b.cs"]),
            commits: strs(&["c3", "c2", "c1"]),
            dirty: true,
        },
        &j,
    );
    assert_eq!(
        out,
        SessionWork {
            files: strs(&["b.cs"]),
            commits: strs(&["c3"]),
            dirty: true
        }
    );
    assert!(
        !unnoted(
            &SessionWork {
                files: strs(&["a.cs"]),
                commits: vec![],
                dirty: true
            },
            &j
        )
        .dirty
    );
}

#[test]
fn note_refs_takes_feature_codes_and_tickets_from_branch_commit_messages_and_paths() {
    let (ctx, _d) = make_repo("fix/PROJ-2498-x");
    commit(
        &ctx.root,
        "M02/M02F00720Service.cs",
        "fix PROJ-2498 and OPS-7",
        "t@example.com",
    );
    let hash = git(&ctx.root, &["rev-parse", "HEAD"]);
    let refs = note_refs(
        &ctx,
        &SessionWork {
            files: strs(&["M02/M02F00720Service.cs"]),
            commits: vec![hash],
            dirty: false,
        },
    );
    assert_eq!(refs.tickets, strs(&["PROJ-2498", "OPS-7"]));
    assert_eq!(refs.features, strs(&["M02F00720"]));
    assert_eq!(refs.files, strs(&["M02/M02F00720Service.cs"]));
    assert!(refs.symbols.is_empty());
}
