//! Port of tests/engine-enroll.test.ts
mod hubtest;

use hubtest::{git, make_repo, read_json, real, Hub, Tmp};
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const HIS: &str = "git@example.com:org/his-server.git";
const BILLING: &str = "git@example.com:org/billing.git";

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// [repo, conventions, project], sorted.
fn names(hub: &Hub) -> Vec<(String, String, String)> {
    let mut v: Vec<_> = hub
        .repos()
        .into_iter()
        .map(|r| {
            (
                r.repo,
                serde_json::to_value(r.conventions)
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_string(),
                r.project,
            )
        })
        .collect();
    v.sort();
    v
}

fn triple(a: &str, b: &str, c: &str) -> (String, String, String) {
    (a.into(), b.into(), c.into())
}

fn repo_names(hub: &Hub) -> Vec<String> {
    let mut v: Vec<String> = hub.repos().into_iter().map(|r| r.repo).collect();
    v.sort();
    v
}

#[test]
fn enroll_all_registers_three_repos() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let parent = tmp.dir().join("my repos"); // a space in the path
    make_repo(&parent.join("his-server"), Some(HIS), true);
    make_repo(&parent.join("no-origin"), None, true);
    let base = make_repo(&tmp.dir(), Some(BILLING), true);
    std::fs::create_dir_all(parent.join("deep").join("er")).unwrap();
    git(
        &base,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "wt",
            &s(&parent.join("deep").join("er").join("wt")),
        ],
    );
    assert!(parent.join("deep/er/wt/.git").is_file());

    let r = hub.enroll(&["--project", "example", "--all", &s(&parent)]);
    assert_eq!(r.code, 0); // R29: a repo without a remote is enrolled by its path
    assert_eq!(
        names(&hub),
        vec![
            triple("billing", "generic", "example"),
            triple("his-server", "generic", "example"),
            triple("no-origin", "generic", "example")
        ]
    );
    let all = r.both();
    let lines: Vec<&str> = all.trim().split('\n').collect();
    assert_eq!(lines.len(), 3);
    assert_eq!(
        lines
            .iter()
            .filter(|l| l.contains("no-origin") && l.contains("origin"))
            .count(),
        1
    );
}

#[test]
fn enroll_writes_repo_json_and_no_ctxhub_json() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let root = make_repo(&tmp.dir(), Some(HIS), true);
    let workdir = tmp.dir();
    let r = hub.enroll_with(
        &[
            "--project",
            "example",
            "--repo",
            &s(&root),
            "--conventions",
            "generic",
        ],
        &[("CTXHUB_WORKDIR", &s(&workdir))],
    );
    assert_eq!(r.code, 0);
    assert!(!root.join("ctxhub.json").exists());
    let cached = read_json(&workdir.join("repo.json"));
    for (k, v) in [
        ("project", "example"),
        ("repo", "his-server"),
        ("conventions", "generic"),
        ("default_branch", "main"),
    ] {
        assert_eq!(cached[k], v, "{k}");
    }
    assert!(cached["exclude"].is_array());
    assert!(chrono_like(cached["fetched_at"].as_str().unwrap()));
    let first = &hub.repos()[0];
    assert_eq!(
        (first.project.as_str(), first.repo.as_str()),
        ("example", "his-server")
    );
    assert_eq!(serde_json::to_value(first.conventions).unwrap(), "generic");
}

/// An ISO 8601 UTC timestamp, the shape `Date.parse` accepted in the TS test.
fn chrono_like(t: &str) -> bool {
    let b = t.as_bytes();
    t.len() >= 20
        && t.ends_with('Z')
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
        && t[..4].chars().all(|c| c.is_ascii_digit())
}

#[test]
fn after_enroll_git_status_does_not_show_ctxhub() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let root = make_repo(&tmp.dir(), Some(HIS), true);
    let r = hub.enroll(&["--project", "example", "--repo", &s(&root)]);
    assert_eq!(r.code, 0);
    assert!(root.join(".ctxhub").join("repo.json").exists());
    assert_eq!(git(&root, &["status", "--porcelain", "-uall"]), "");
}

/// Answers a POST with `{"created":true}` and a GET (the lookup of the stored repo) with 404, and keeps (request line, body) of each.
type Seen = std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>;

fn fake_hub() -> (String, Seen) {
    fake_hub_answering(404, r#"{"error":404,"reason":"repo_not_found"}"#.into())
}

/// The body of the one POST /api/repos the hub was sent.
fn posted(seen: &[(String, String)]) -> serde_json::Value {
    let posts: Vec<_> = seen.iter().filter(|(l, _)| l.starts_with("POST /api/repos")).collect();
    assert_eq!(posts.len(), 1, "{seen:?}");
    serde_json::from_str(&posts[0].1).unwrap()
}

/// `fake_hub` answering a GET with `status` and `get_body`.
fn fake_hub_answering(status: u16, get_body: String) -> (String, Seen) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            let (head_end, length) = loop {
                let n = stream.read(&mut chunk).unwrap_or(0);
                buf.extend_from_slice(&chunk[..n]);
                if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buf[..at]).to_lowercase();
                    let length = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    break (at + 4, length);
                }
                if n == 0 {
                    return;
                }
            };
            while buf.len() < head_end + length {
                let n = stream.read(&mut chunk).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            let line = String::from_utf8_lossy(&buf)
                .lines()
                .next()
                .unwrap_or("")
                .to_string();
            let get = line.starts_with("GET ");
            log.lock()
                .unwrap()
                .push((line, String::from_utf8_lossy(&buf[head_end..]).into_owned()));
            let (code, body) = if get {
                (status, get_body.as_str())
            } else {
                (200, "{\"created\":true}")
            };
            let _ = write!(stream, "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    (url, seen)
}

#[test]
fn credentials_in_the_origin_url_are_not_sent_to_the_hub_written_or_printed() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let (url, seen) = fake_hub();
    std::fs::write(
        hub.config_dir.join("config.json"),
        format!("{{\"server_url\":\"{url}\",\"mode\":\"remote\"}}"),
    )
    .unwrap();
    let root = make_repo(
        &tmp.dir(),
        Some("https://user:made-up-secret@example.test/group/repo.git"),
        true,
    );
    let r = hub.enroll(&["--project", "example", "--repo", &s(&root)]);
    assert_eq!(r.code, 0);
    let seen = seen.lock().unwrap();
    let everything: String = seen
        .iter()
        .map(|(l, b)| format!("{l}\n{b}"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!everything.contains("made-up-secret"));
    let sent = posted(&seen);
    assert_eq!(sent["origin"], "https://example.test/group/repo.git");
    assert!(
        !std::fs::read_to_string(root.join(".ctxhub").join("repo.json"))
            .unwrap()
            .contains("made-up-secret")
    );
    assert!(!r.both().contains("made-up-secret"));
}

#[test]
fn two_checkouts_of_one_origin_enrol_as_one_repo() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let a = make_repo(&tmp.dir(), Some(HIS), true);
    let b = make_repo(&tmp.dir(), Some("https://Example.com/org/his-server"), true);
    assert_eq!(
        hub.enroll(&["--project", "example", "--repo", &s(&a)]).code,
        0
    );
    let second = hub.enroll(&["--project", "example", "--repo", &s(&b)]);
    assert_eq!(second.code, 0);
    assert_eq!(hub.repos().len(), 1);
    assert!(second.stdout.contains("cập nhật"));
}

#[test]
fn an_origin_already_in_another_project_is_reported_and_exits_1() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let a = make_repo(&tmp.dir(), Some(HIS), true);
    assert_eq!(hub.enroll(&["--project", "one", "--repo", &s(&a)]).code, 0);
    let r = hub.enroll(&["--project", "two", "--repo", &s(&a)]);
    assert_eq!(r.code, 1);
    assert!(r.both().contains("origin_in_other_project"));
}

#[test]
fn enroll_skips_a_path_that_is_not_a_git_repo_and_a_repo_with_no_commits_and_continues() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let parent = tmp.dir();
    make_repo(&parent.join("fresh"), Some(HIS), false);
    make_repo(&parent.join("good"), Some(BILLING), true);
    let plain = parent.join("plain");
    std::fs::create_dir(&plain).unwrap();
    let not_repo = hub.enroll(&["--project", "example", "--repo", &s(&plain)]);
    assert_eq!(not_repo.code, 0); // R30: a folder that is not a git repo is enrolled as a folder
    assert!(not_repo.stdout.contains("folder"));

    let r = hub.enroll(&["--project", "example", "--all", &s(&parent)]);
    assert_eq!(r.code, 1);
    assert_eq!(repo_names(&hub), vec!["billing", "plain"]); // --all adds only the repos
    assert!(r.both().contains("chưa có commit"));
}

#[test]
fn all_on_a_folder_with_no_repos_exits_1() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let r = hub.enroll(&["--project", "example", "--all", &s(&tmp.dir())]);
    assert_eq!(r.code, 1);
    assert!(r.stderr.contains("không có repo git"));
}

#[test]
fn git_hooks_installs_three_hooks_and_keeps_an_existing_one() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let fresh = make_repo(&tmp.dir(), Some(HIS), true);
    assert_eq!(
        hub.enroll(&["--project", "example", "--repo", &s(&fresh), "--git-hooks"])
            .code,
        0
    );
    for name in ["post-commit", "post-merge", "post-rewrite"] {
        let file = fresh.join(".git").join("hooks").join(name);
        assert_ne!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o111,
            0
        );
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains("submit --repo"));
    }

    let kept = make_repo(&tmp.dir(), Some(BILLING), true);
    let hooks = kept.join(".git").join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    std::fs::write(hooks.join("post-commit"), "#!/bin/sh\necho mine\n").unwrap();
    std::fs::set_permissions(
        hooks.join("post-commit"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let r = hub.enroll(&["--project", "example", "--repo", &s(&kept), "--git-hooks"]);
    assert_eq!(r.code, 0);
    assert_eq!(
        std::fs::read_to_string(hooks.join("post-commit")).unwrap(),
        "#!/bin/sh\necho mine\n"
    );
    assert!(hooks.join("post-merge").exists());
    assert!(hooks.join("post-rewrite").exists());
}

#[test]
fn without_git_hooks_no_hook_is_installed() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let root = make_repo(&tmp.dir(), Some(HIS), true);
    assert_eq!(
        hub.enroll(&["--project", "example", "--repo", &s(&root)])
            .code,
        0
    );
    assert!(!root.join(".git").join("hooks").join("post-commit").exists());
}

// ctxhub-index enroll without a remote

#[test]
fn enroll_registers_a_git_repo_that_has_no_remote_under_its_folder_name() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let root = make_repo(&tmp.dir().join("my folder").join("Tên thư mục"), None, true); // spaces and non-ASCII
    let real = real(&root);
    let r = hub.enroll(&["--project", "example", "--repo", &format!("{}/", s(&root))]); // trailing slash
    assert_eq!(r.code, 0);
    let found = ctxhub_store::repos::find_repo_by_path(&hub.store, &s(&real))
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            found.project.as_str(),
            found.repo.as_str(),
            found.origin.as_str()
        ),
        ("example", "Tên thư mục", "")
    );
    assert_eq!(found.local_path, Some(s(&real)));
    let cached = read_json(&root.join(".ctxhub").join("repo.json"));
    assert_eq!(cached["repo"], "Tên thư mục");
    assert_eq!(cached["local_path"], s(&real));
    assert_eq!(git(&root, &["status", "--porcelain", "-uall"]), "");
    assert!(hub
        .enroll(&["--project", "example", "--repo", &s(&root)])
        .stdout
        .contains("cập nhật"));
}

#[test]
fn a_symlinked_path_enrols_the_real_path() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let root = make_repo(&tmp.dir().join("real"), None, true);
    let link = tmp.dir().join("link");
    std::os::unix::fs::symlink(&root, &link).unwrap();
    assert_eq!(
        hub.enroll(&["--project", "example", "--repo", &s(&link)])
            .code,
        0
    );
    assert_eq!(
        hub.repos()
            .into_iter()
            .map(|r| r.local_path)
            .collect::<Vec<_>>(),
        vec![Some(s(&real(&root)))]
    );
}

#[test]
fn name_overrides_the_folder_name() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let root = make_repo(&tmp.dir().join("folder"), None, true);
    assert_eq!(
        hub.enroll(&[
            "--project",
            "example",
            "--repo",
            &s(&root),
            "--name",
            "billing"
        ])
        .code,
        0
    );
    assert_eq!(repo_names(&hub), vec!["billing"]);
}

#[test]
fn move_rebinds_a_path_repo_that_gained_a_remote_to_its_origin_and_back_rewriting_the_checkouts_cache(
) {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let root = make_repo(&tmp.dir().join("folder"), None, true);
    let rs = s(&root);
    assert_eq!(
        hub.enroll(&["--project", "example", "--repo", &rs, "--name", "billing"])
            .code,
        0
    );
    git(
        &root,
        &[
            "remote",
            "add",
            "origin",
            &BILLING.replace("billing", "billing-renamed"),
        ],
    );
    let refused = hub.enroll(&["--project", "example", "--repo", &rs, "--name", "billing"]);
    assert_eq!(refused.code, 1);
    assert!(refused.stderr.contains("repo_name_taken"));
    assert_eq!(
        hub.enroll(&[
            "--project",
            "example",
            "--repo",
            &rs,
            "--name",
            "billing",
            "--move"
        ])
        .code,
        0
    );
    let rows: Vec<_> = hub
        .repos()
        .into_iter()
        .map(|r| (r.repo, r.origin, r.local_path))
        .collect();
    assert_eq!(
        rows,
        vec![(
            "billing".to_string(),
            "example.com/org/billing-renamed".to_string(),
            None
        )]
    );
    let cached = read_json(&root.join(".ctxhub").join("repo.json"));
    assert_eq!(cached["repo"], "billing");
    assert!(cached.get("local_path").is_none());

    git(&root, &["remote", "remove", "origin"]);
    assert_eq!(
        hub.enroll(&[
            "--project",
            "example",
            "--repo",
            &rs,
            "--name",
            "billing",
            "--move"
        ])
        .code,
        0
    );
    let rows: Vec<_> = hub
        .repos()
        .into_iter()
        .map(|r| (r.repo, r.local_path))
        .collect();
    assert_eq!(rows, vec![("billing".to_string(), Some(s(&real(&root))))]);
    assert_eq!(
        read_json(&root.join(".ctxhub").join("repo.json"))["local_path"],
        s(&real(&root))
    );
}

#[test]
fn name_and_move_need_repo_move_rebinds_after_the_folder_moved() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let parent = tmp.dir();
    let old = make_repo(&parent.join("billing"), None, true);
    make_repo(&parent.join("x"), None, true);
    assert_eq!(
        hub.enroll(&["--project", "example", "--all", &s(&parent), "--name", "n"])
            .code,
        1
    );
    assert_eq!(
        hub.enroll(&["--project", "example", "--all", &s(&parent), "--move"])
            .code,
        1
    );
    assert_eq!(hub.repos().len(), 0);

    assert_eq!(
        hub.enroll(&["--project", "example", "--repo", &s(&old)])
            .code,
        0
    );
    let other = make_repo(&tmp.dir().join("billing"), None, true);
    let refused = hub.enroll(&["--project", "example", "--repo", &s(&other)]);
    assert_eq!(refused.code, 1);
    assert!(refused.both().contains("repo_name_taken"));
    assert_eq!(
        hub.enroll(&["--project", "example", "--repo", &s(&other), "--move"])
            .code,
        0
    );
    assert_eq!(
        hub.repos()
            .into_iter()
            .map(|r| r.local_path)
            .collect::<Vec<_>>(),
        vec![Some(s(&real(&other)))]
    );
}

#[test]
fn enroll_all_also_enrols_the_directory_itself_when_it_is_a_repo() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let top = make_repo(&tmp.dir().join("top"), None, true);
    make_repo(&top.join("inner"), Some(HIS), true);
    let r = hub.enroll(&["--project", "example", "--all", &s(&top)]);
    assert_eq!(r.code, 0);
    assert_eq!(repo_names(&hub), vec!["his-server", "top"]);
}

#[test]
fn enroll_all_on_the_three_repo_folder_now_enrols_all_three() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let parent = tmp.dir();
    make_repo(&parent.join("a"), Some(HIS), true);
    make_repo(&parent.join("b"), None, true);
    make_repo(&parent.join("c"), Some(BILLING), true);
    let r = hub.enroll(&["--project", "example", "--all", &s(&parent)]);
    assert_eq!(r.code, 0);
    assert_eq!(hub.repos().len(), 3);
}

#[test]
fn a_linked_worktree_of_a_remoteless_repo_enrols_as_the_same_repo() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let root = make_repo(&tmp.dir().join("main"), None, true);
    let wt = tmp.dir().join("feature");
    git(&root, &["worktree", "add", "-q", "-b", "side", &s(&wt)]);
    assert_eq!(
        hub.enroll(&[
            "--project",
            "example",
            "--repo",
            &s(&root),
            "--name",
            "billing"
        ])
        .code,
        0
    );
    // no --name and no --move: the worktree is the same identity, so this is a plain update of the enrolled repo
    let r = hub.enroll(&["--project", "example", "--repo", &s(&wt)]);
    assert_eq!(r.code, 0);
    assert!(r.stdout.contains("cập nhật"));
    let rows: Vec<_> = hub
        .repos()
        .into_iter()
        .map(|r| (r.repo, r.local_path))
        .collect();
    assert_eq!(rows, vec![("billing".to_string(), Some(s(&real(&root))))]);
    let cached = read_json(&wt.join(".ctxhub").join("repo.json"));
    assert_eq!(cached["repo"], "billing");
    assert_eq!(cached["local_path"], s(&real(&root)));
    assert_eq!(git(&wt, &["status", "--porcelain", "-uall"]), "");
}

#[test]
fn enroll_all_with_a_remoteless_repo_and_its_worktree_gives_one_repo_and_exit_0() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let parent = tmp.dir();
    let root = make_repo(&parent.join("main"), None, true);
    git(
        &root,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "side",
            &s(&parent.join("side")),
        ],
    );
    let r = hub.enroll(&["--project", "example", "--all", &s(&parent)]);
    assert_eq!((r.code, r.stderr.as_str()), (0, ""));
    let rows: Vec<_> = hub
        .repos()
        .into_iter()
        .map(|r| (r.repo, r.local_path))
        .collect();
    assert_eq!(rows, vec![("main".to_string(), Some(s(&real(&root))))]);
}

#[test]
fn a_copied_folder_of_a_remoteless_repo_is_enrolled_as_a_different_repo() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let root = make_repo(&tmp.dir().join("main"), None, true);
    let copy = tmp.dir().join("main-copy");
    assert!(std::process::Command::new("cp")
        .args(["-R", &s(&root), &s(&copy)])
        .status()
        .unwrap()
        .success());
    assert_eq!(
        hub.enroll(&["--project", "example", "--repo", &s(&root)])
            .code,
        0
    );
    assert_eq!(
        hub.enroll(&["--project", "example", "--repo", &s(&copy)])
            .code,
        0
    );
    let mut paths: Vec<_> = hub
        .repos()
        .into_iter()
        .map(|r| r.local_path.unwrap())
        .collect();
    paths.sort();
    let mut want = vec![s(&real(&copy)), s(&real(&root))];
    want.sort();
    assert_eq!(paths, want);
}

#[test]
fn a_folder_that_is_not_a_git_repo_keeps_its_clear_error() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let plain = tmp.dir();
    let r = hub.enroll(&["--project", "example", "--repo", &s(&plain)]);
    assert_eq!(r.code, 0); // R30: enrolled with the folder convention
    assert_eq!(
        hub.repos()
            .into_iter()
            .map(|r| serde_json::to_value(r.conventions).unwrap())
            .collect::<Vec<_>>(),
        vec![serde_json::json!("folder")]
    );
}

#[test]
fn a_repo_whose_ctxhub_json_declares_his_server_enrols_as_his_server_without_the_flag() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let root = make_repo(&tmp.dir().join("app"), Some(HIS), true);
    std::fs::write(root.join("ctxhub.json"), r#"{"conventions":"his-server"}"#).unwrap();
    let workdir = tmp.dir();
    let r = hub.enroll_with(
        &["--project", "example", "--repo", &s(&root)],
        &[("CTXHUB_WORKDIR", &s(&workdir))],
    );
    assert_eq!(r.code, 0, "{}", r.both());
    let first = &hub.repos()[0];
    assert_eq!(
        serde_json::to_value(first.conventions).unwrap(),
        "his-server"
    );
    assert_eq!(
        first.feature_regex,
        ctxhub_core::config::HIS_SERVER_FEATURE_REGEX
    );
    let cached = read_json(&workdir.join("repo.json"));
    assert_eq!(cached["conventions"], "his-server");
    // nothing declared: the cache leaves it out, and load_repo_config gives the his-server preset
    assert!(cached.get("feature_regex").is_none(), "{cached}");
}

#[test]
fn a_feature_regex_declared_in_ctxhub_json_is_what_enrol_caches() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let root = make_repo(&tmp.dir().join("shop"), Some(BILLING), true);
    std::fs::write(
        root.join("ctxhub.json"),
        r#"{"feature_regex":"TCK-[0-9]+"}"#,
    )
    .unwrap();
    let workdir = tmp.dir();
    let r = hub.enroll_with(
        &["--project", "example", "--repo", &s(&root)],
        &[("CTXHUB_WORKDIR", &s(&workdir))],
    );
    assert_eq!(r.code, 0, "{}", r.both());
    assert_eq!(hub.repos()[0].feature_regex, "TCK-[0-9]+");
    let cached = read_json(&workdir.join("repo.json"));
    assert_eq!(cached["conventions"], "generic");
    assert_eq!(cached["feature_regex"], "TCK-[0-9]+");
}

#[test]
fn a_repo_that_declares_no_feature_regex_sends_none_and_caches_none() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let (url, seen) = fake_hub();
    std::fs::write(
        hub.config_dir.join("config.json"),
        format!("{{\"server_url\":\"{url}\",\"mode\":\"remote\"}}"),
    )
    .unwrap();
    let root = make_repo(&tmp.dir().join("shop"), Some(BILLING), true);
    let r = hub.enroll(&["--project", "example", "--repo", &s(&root)]);
    assert_eq!(r.code, 0, "{}", r.both());
    let sent = posted(&seen.lock().unwrap());
    assert_eq!(sent["conventions"], "generic");
    assert!(sent.get("feature_regex").is_none(), "{sent}");
    let cached = read_json(&root.join(".ctxhub").join("repo.json"));
    assert!(cached.get("feature_regex").is_none(), "{cached}");
}

/// Points the CLI of `hub` at a fake hub that answers the lookup with `status` and `body`.
fn use_fake_hub(hub: &Hub, status: u16, body: String) -> Seen {
    let (url, seen) = fake_hub_answering(status, body);
    std::fs::write(
        hub.config_dir.join("config.json"),
        format!("{{\"server_url\":\"{url}\",\"mode\":\"remote\"}}"),
    )
    .unwrap();
    seen
}

#[test]
fn a_fresh_clone_sends_the_convention_the_hub_stores_and_caches_it() {
    use ctxhub_core::config::{Conventions, HIS_SERVER_FEATURE_REGEX};
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    // the stored exclude, not the preset's, is what is sent back
    let stored = serde_json::json!({
        "project": "example", "repo": "his-server", "origin": "example.com/org/his-server",
        "conventions": "his-server", "default_branch": "main",
        "exclude": ["bin/**", "Deploy/Data/**"], "feature_regex": HIS_SERVER_FEATURE_REGEX,
    });
    let seen = use_fake_hub(&hub, 200, stored.to_string());
    // no flag, no ctxhub.json, no repo.json
    let root = make_repo(&tmp.dir().join("his-server"), Some(HIS), true);
    let r = hub.enroll(&["--project", "example", "--repo", &s(&root)]);
    assert_eq!(r.code, 0, "{}", r.both());
    let seen = seen.lock().unwrap();
    assert!(seen[0].0.starts_with("GET /api/repo?"), "{seen:?}");
    let sent = posted(&seen);
    assert_eq!(sent["conventions"], "his-server", "{sent}");
    assert_eq!(sent["exclude"], serde_json::json!(["bin/**", "Deploy/Data/**"]));
    assert!(sent.get("feature_regex").is_none(), "{sent}");
    let cached = read_json(&root.join(".ctxhub").join("repo.json"));
    assert_eq!(cached["conventions"], "his-server", "{cached}");
    // the his-server preset's own regex: left out, so it never reads as declared
    assert!(cached.get("feature_regex").is_none(), "{cached}");
    assert_eq!(
        ctxhub_core::config::load_repo_config(&root).unwrap().conventions,
        Conventions::HisServer
    );
}

#[test]
fn a_failing_lookup_aborts_the_enrolment_and_sends_no_default() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let seen = use_fake_hub(&hub, 500, r#"{"error":500,"reason":"boom"}"#.into());
    let root = make_repo(&tmp.dir().join("his-server"), Some(HIS), true);
    let r = hub.enroll(&["--project", "example", "--repo", &s(&root)]);
    assert_eq!(r.code, 1, "{}", r.both());
    assert!(r.stderr.contains("500"), "{}", r.stderr);
    let seen = seen.lock().unwrap();
    assert!(!seen.iter().any(|(l, _)| l.starts_with("POST")), "{seen:?}");
    assert!(!root.join(".ctxhub").join("repo.json").exists());
}

#[test]
fn re_enrolling_a_fresh_clone_of_a_his_server_repo_keeps_his_server_on_the_hub_and_in_its_cache() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let a = make_repo(&tmp.dir(), Some(HIS), true);
    let first = hub.enroll(&["--project", "example", "--repo", &s(&a), "--conventions", "his-server"]);
    assert_eq!(first.code, 0, "{}", first.both());
    let fresh = make_repo(&tmp.dir(), Some(HIS), true);
    let again = hub.enroll(&["--project", "example", "--repo", &s(&fresh)]);
    assert_eq!(again.code, 0, "{}", again.both());
    let repos = hub.repos();
    assert_eq!(repos.len(), 1);
    assert_eq!(serde_json::to_value(repos[0].conventions).unwrap(), "his-server");
    assert_eq!(
        repos[0].exclude,
        ctxhub_core::config::default_exclude(ctxhub_core::config::Conventions::HisServer)
    );
    assert_eq!(repos[0].feature_regex, ctxhub_core::config::HIS_SERVER_FEATURE_REGEX);
    let cached = read_json(&fresh.join(".ctxhub").join("repo.json"));
    assert_eq!(cached["conventions"], "his-server", "{cached}");
    assert!(again.stdout.contains("his-server"), "{}", again.stdout);
}
