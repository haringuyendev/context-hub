//! Port of tests/plugin-hooks.test.ts
//! The case about the post-commit hook of a real git commit run in the background is Part B's (see the ignored case); the
//! ctxhub index command line is driven through the built binary.
mod common;

use common::{binary, repo_root, run_ctxhub, Fake, HookRun};
use ctxhub_core::config::workdir_of;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn template() -> PathBuf {
    repo_root()
        .join("plugin")
        .join("templates")
        .join("summary.md")
}

/// Fresh temp dirs (realpath, so they compare equal to what git prints on macOS) that live as long as the test.
#[derive(Default)]
struct Dirs(Vec<tempfile::TempDir>);

impl Dirs {
    fn dir(&mut self) -> PathBuf {
        let d = tempfile::Builder::new()
            .prefix("ctxhub-plugin-")
            .tempdir()
            .unwrap();
        let p = std::fs::canonicalize(d.path()).unwrap();
        self.0.push(d);
        p
    }
}

fn git(cwd: &Path, args: &[&str]) -> String {
    common::git(cwd, args)
}

fn commit(dir: &Path, file: &str, message: &str) -> String {
    let ident: String = file
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    std::fs::write(
        dir.join(file),
        format!("// {message}\nclass {ident} {{}}\n"),
    )
    .unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", message]);
    git(dir, &["rev-parse", "HEAD"])
}

/// A git repo with local user config and one commit; ctxhub.json when given.
fn repo(d: &mut Dirs, cfg: Option<Value>, name: Option<&str>) -> PathBuf {
    let dir = match name {
        Some(n) => d.dir().join(n),
        None => d.dir(),
    };
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["config", "user.name", "Tester"]);
    git(&dir, &["config", "user.email", "t@example.com"]);
    if let Some(cfg) = cfg {
        std::fs::write(dir.join("ctxhub.json"), cfg.to_string()).unwrap();
    }
    commit(&dir, "A.cs", "khởi tạo");
    dir
}

/// Child env without the caller's ctxhub settings (run_ctxhub drops them), so the real token/config never leak in.
fn env(d: &mut Dirs, extra: &[(&str, String)]) -> Vec<(String, String)> {
    let mut v = vec![
        (
            "CLAUDE_PLUGIN_ROOT".to_string(),
            s(&repo_root().join("plugin")),
        ),
        ("CTXHUB_CONFIG_DIR".to_string(), s(&d.dir().join("ctxhub"))),
    ];
    for (k, x) in extra {
        v.retain(|(e, _)| e != k);
        v.push((k.to_string(), x.clone()));
    }
    v
}

fn run(args: &[&str], stdin: &str, e: &[(String, String)]) -> HookRun {
    let e: Vec<(&str, &str)> = e.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    run_ctxhub(args, stdin, &e)
}

fn stop(input: Value, e: &[(String, String)]) -> HookRun {
    run(&["stop"], &input.to_string(), e)
}

fn cli(args: &[&str], e: &[(String, String)]) -> HookRun {
    let mut all = vec!["index"];
    all.extend_from_slice(args);
    run(&all, "", e)
}

/// ctxhub index with stdout and stderr apart (HookRun holds stdout only); the cases that assert on stderr read this.
fn cli_err(args: &[&str], e: &[(String, String)]) -> (i32, String, String) {
    let mut cmd = std::process::Command::new(binary());
    cmd.arg("index")
        .args(args)
        .stdin(std::process::Stdio::null());
    for (k, _) in std::env::vars() {
        if k.starts_with("CTXHUB_") && k != "CTXHUB_HOME" {
            cmd.env_remove(k);
        }
    }
    for (k, v) in e {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

// ---- Stop hook ----

#[test]
fn cwd_without_ctxhub_json_silent_exit_0() {
    let mut d = Dirs::default();
    let dir = repo(&mut d, None, None);
    let r = stop(
        json!({"cwd": s(&dir), "stop_hook_active": false}),
        &env(&mut d, &[]),
    );
    assert_eq!((r.code, r.stdout.as_str()), (0, ""));
    assert!(!workdir_of(&dir).exists());
}

#[test]
fn cwd_outside_any_git_repo_silent_exit_0() {
    let mut d = Dirs::default();
    let outside = d.dir();
    let r = stop(
        json!({"cwd": s(&outside), "stop_hook_active": false}),
        &env(&mut d, &[]),
    );
    assert_eq!((r.code, r.stdout.as_str()), (0, ""));
}

#[test]
fn stop_hook_active_silent_even_with_new_commits_loop_guard() {
    let mut d = Dirs::default();
    let dir = repo(&mut d, Some(json!({"project": "his"})), None);
    std::fs::create_dir_all(workdir_of(&dir)).unwrap();
    std::fs::write(
        workdir_of(&dir).join("last-note"),
        "0000000000000000000000000000000000000000\n",
    )
    .unwrap();
    let r = stop(
        json!({"cwd": s(&dir), "stop_hook_active": true}),
        &env(&mut d, &[]),
    );
    assert_eq!((r.code, r.stdout.as_str()), (0, ""));
}

#[test]
fn no_last_note_records_head_as_the_baseline_without_blocking() {
    let mut d = Dirs::default();
    let dir = repo(&mut d, Some(json!({"project": "his"})), None);
    let head = git(&dir, &["rev-parse", "HEAD"]);
    let r = stop(
        json!({"cwd": s(&dir), "stop_hook_active": false}),
        &env(&mut d, &[]),
    );
    assert_eq!((r.code, r.stdout.as_str()), (0, ""));
    assert_eq!(
        std::fs::read_to_string(workdir_of(&dir).join("last-note"))
            .unwrap()
            .trim(),
        head
    );
}

#[test]
fn new_commit_since_last_note_blocks_with_the_session_note_instructions() {
    let mut d = Dirs::default();
    let dir = repo(&mut d, Some(json!({"project": "his"})), None);
    let e = env(&mut d, &[]);
    stop(json!({"cwd": s(&dir), "stop_hook_active": false}), &e); // baseline
    git(&dir, &["checkout", "-q", "-b", "feature/M02F00720-ke-don"]);
    let head = commit(&dir, "B.cs", "M02F00720 kê đơn");
    let r = stop(json!({"cwd": s(&dir), "stop_hook_active": false}), &e);
    assert_eq!(r.code, 0);
    let out: Value = serde_json::from_str(&r.stdout).unwrap();
    assert_eq!(out["decision"], "block");
    let reason = out["reason"].as_str().unwrap();
    assert!(reason.contains(&s(&template())));
    assert!(reason.contains("hub_submit"));
    let call = json!({"kind": "session-note", "project": "his", "repo": dir.file_name().unwrap().to_string_lossy(), "branch": "feature/M02F00720-ke-don", "commit": head, "text": "<nội dung ghi chú>"});
    assert!(reason.contains(&call.to_string()), "{reason}");
    let last = workdir_of(&dir).join("last-note");
    assert!(reason.contains(&format!("echo {head} > '{}'", s(&last))));
    assert!(reason.contains(&format!(
        "sau khi đã gọi hub_submit (kể cả khi lỗi), ghi last-note: echo {head} > '{}'",
        s(&last)
    )));
    assert!(reason.contains("không trích nguyên văn hội thoại"));
    assert!(reason.contains("thất bại"));
}

#[test]
fn last_note_that_is_not_a_commit_hash_blocks_once_so_the_agent_rewrites_it() {
    let mut d = Dirs::default();
    let dir = repo(&mut d, Some(json!({"project": "his"})), None);
    std::fs::create_dir_all(workdir_of(&dir)).unwrap();
    std::fs::write(workdir_of(&dir).join("last-note"), "HEAD\n").unwrap(); // HEAD..HEAD would look like "nothing new"
    let r = stop(
        json!({"cwd": s(&dir), "stop_hook_active": false}),
        &env(&mut d, &[]),
    );
    assert_eq!(
        serde_json::from_str::<Value>(&r.stdout).unwrap()["decision"],
        "block"
    );
}

#[test]
fn last_note_equals_head_silent() {
    let mut d = Dirs::default();
    let dir = repo(&mut d, Some(json!({"project": "his"})), None);
    let e = env(&mut d, &[]);
    stop(json!({"cwd": s(&dir), "stop_hook_active": false}), &e);
    let head = commit(&dir, "B.cs", "thêm B");
    std::fs::write(workdir_of(&dir).join("last-note"), format!("{head}\n")).unwrap();
    let r = stop(json!({"cwd": s(&dir), "stop_hook_active": false}), &e);
    assert_eq!((r.code, r.stdout.as_str()), (0, ""));
}

#[test]
fn honours_ctxhub_workdir_for_last_note() {
    let mut d = Dirs::default();
    let dir = repo(&mut d, Some(json!({"project": "his"})), None);
    let work = d.dir();
    let e = env(&mut d, &[("CTXHUB_WORKDIR", s(&work))]);
    stop(json!({"cwd": s(&dir), "stop_hook_active": false}), &e);
    assert!(work.join("last-note").exists());
    assert!(!workdir_of(&dir).exists());
}

#[test]
fn invalid_stdin_silent_exit_0() {
    let mut d = Dirs::default();
    let r = run(&["stop"], "not json", &env(&mut d, &[]));
    assert_eq!((r.code, r.stdout.as_str()), (0, ""));
}

// ---- a hook never breaks the session ----

#[test]
fn a_panic_in_a_hook_ends_in_no_output_and_exit_0() {
    ctxhub_plugin::hook::silence_panics();
    let out: ctxhub_plugin::hook::HookOutput = ctxhub_plugin::hook::guard(|| panic!("forced"));
    assert_eq!((out.stdout.as_str(), out.exit), ("", 0));
}

// ---- ctxhub-index setup ----

#[test]
fn writes_ctxhub_json_the_post_commit_hook_info_exclude_and_the_token_idempotent() {
    use std::os::unix::fs::PermissionsExt;
    let mut d = Dirs::default();
    let dir = repo(&mut d, None, Some("my repo"));
    // HOME is a temp folder: the hook runs $HOME/.local/bin/ctxhub when it exists, and the machine running the test may have installed one
    let home = s(&d.dir());
    let e = env(&mut d, &[("HOME", home)]);
    let (code, stdout, stderr) = cli_err(
        &[
            "setup",
            "--repo",
            &s(&dir),
            "--project",
            "his",
            "--server",
            "http://hub.local:7777",
            "--token",
            "tok-123",
        ],
        &e,
    );
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
    assert!(stdout.contains("commit"));
    assert!(!stdout.contains("tok-123"));

    let cfg: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("ctxhub.json")).unwrap()).unwrap();
    assert_eq!(
        cfg,
        json!({"project": "his", "repo": "my repo", "conventions": "generic", "default_branch": "main", "server_url": "http://hub.local:7777"})
    );
    assert_eq!(git(&dir, &["status", "--porcelain"]), "?? ctxhub.json");

    let hook = dir.join(".git").join("hooks").join("post-commit");
    assert_ne!(
        std::fs::metadata(&hook).unwrap().permissions().mode() & 0o111,
        0
    );
    let text = std::fs::read_to_string(&hook).unwrap();
    assert!(text.starts_with("#!/bin/sh\n"));
    // launch: was '<bun>' '<cli.ts>' and nohup sh -c '"$0" "$1" run --repo "$2" && ...'; the Rust hook calls the binary's index subcommand
    assert!(
        text.contains(&format!("CTXHUB='{}'", s(binary()))),
        "{text}"
    );
    assert!(
        text.contains(r#""$0" index run --repo "$1" && "$0" index submit --repo "$1""#),
        "{text}"
    );
    assert!(text.trim_end().ends_with("exit 0"), "{text}");
    // the shell-quoted repo root and <git dir>/ctxhub.log (canonical paths: /var is /private/var on macOS)
    let real = std::fs::canonicalize(&dir).unwrap();
    let git_dir = std::fs::canonicalize(git(&dir, &["rev-parse", "--absolute-git-dir"])).unwrap();
    assert!(text.contains(&format!("'{}'", s(&real))), "{text}");
    assert!(
        text.contains(&format!("'{}'", s(&git_dir.join("ctxhub.log")))),
        "{text}"
    );
    assert!(std::process::Command::new("sh")
        .arg("-n")
        .arg(&hook)
        .status()
        .unwrap()
        .success());

    let exclude = dir.join(".git").join("info").join("exclude");
    assert!(std::fs::read_to_string(&exclude)
        .unwrap()
        .lines()
        .any(|l| l == ".ctxhub/"));

    let config_dir = PathBuf::from(&e.iter().find(|(k, _)| k == "CTXHUB_CONFIG_DIR").unwrap().1);
    let token_file = config_dir.join("token");
    assert_eq!(
        std::fs::read_to_string(&token_file).unwrap().trim(),
        "tok-123"
    );
    assert_eq!(
        std::fs::metadata(&token_file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::metadata(&config_dir).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert!(!std::fs::read_dir(&dir).unwrap().any(|f| f
        .unwrap()
        .file_name()
        .to_string_lossy()
        .contains("token")));

    // second run: hook and ctxhub.json untouched, exclude not duplicated
    std::fs::write(&hook, "#!/bin/sh\necho custom\n").unwrap();
    let (code2, out2, _) = cli_err(&["setup", "--repo", &s(&dir), "--project", "other"], &e);
    assert_eq!(code2, 0);
    assert!(out2.contains("không ghi đè"));
    assert_eq!(
        std::fs::read_to_string(&hook).unwrap(),
        "#!/bin/sh\necho custom\n"
    );
    let cfg2: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("ctxhub.json")).unwrap()).unwrap();
    assert_eq!(cfg2["project"], "his");
    assert_eq!(
        std::fs::read_to_string(&exclude)
            .unwrap()
            .lines()
            .filter(|l| *l == ".ctxhub/")
            .count(),
        1
    );
}

#[test]
fn without_ctxhub_json_and_without_project_exit_1_nothing_written() {
    let mut d = Dirs::default();
    let dir = repo(&mut d, None, None);
    let (code, _, stderr) = cli_err(&["setup", "--repo", &s(&dir)], &env(&mut d, &[]));
    assert_eq!(code, 1);
    assert!(stderr.contains("--project"));
    assert!(!dir.join(".git").join("hooks").join("post-commit").exists());
}

#[test]
fn default_branch_follows_origin_head() {
    let mut d = Dirs::default();
    let upstream = repo(&mut d, None, Some("upstream"));
    git(&upstream, &["branch", "-m", "develop"]);
    let parent = d.dir();
    let dir = parent.join("clone");
    git(&d.dir(), &["clone", "-q", &s(&upstream), &s(&dir)]);
    let (code, _, _) = cli_err(
        &["setup", "--repo", &s(&dir), "--project", "his"],
        &env(&mut d, &[]),
    );
    assert_eq!(code, 0);
    let cfg: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("ctxhub.json")).unwrap()).unwrap();
    assert_eq!(cfg["default_branch"], "develop");
    assert_eq!(cfg["repo"], "upstream");
}

// ---- ctxhub-index submit ----

/// The string fields and the size of the index part of a multipart body.
fn parse_multipart(body: &str) -> (std::collections::BTreeMap<String, String>, usize) {
    let mut fields = std::collections::BTreeMap::new();
    let mut index_bytes = 0;
    for part in body.split("\r\n--") {
        let Some((head, value)) = part.split_once("\r\n\r\n") else {
            continue;
        };
        let Some(name) = head
            .split("name=\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
        else {
            continue;
        };
        if head.contains("filename=") {
            index_bytes = value.len();
        } else {
            fields.insert(name.to_string(), value.to_string());
        }
    }
    (fields, index_bytes)
}

fn fake_hub(status: u16, body: Value) -> Fake {
    Fake::start(move |_, _, _| (status, body.to_string(), Duration::ZERO))
}

fn auth_of(fake: &Fake, i: usize) -> String {
    fake.heads.lock().unwrap()[i]
        .lines()
        .find_map(|l| {
            l.split_once(':')
                .filter(|(k, _)| k.eq_ignore_ascii_case("authorization"))
                .map(|(_, v)| v.trim().to_string())
        })
        .unwrap_or_default()
}

fn submit_env(d: &mut Dirs, url: &str, extra: &[(&str, String)]) -> Vec<(String, String)> {
    let mut x = vec![
        ("CTXHUB_URL", url.to_string()),
        ("CTXHUB_TOKEN", "tok-1".to_string()),
    ];
    x.extend(extra.iter().map(|(k, v)| (*k, v.clone())));
    env(d, &x)
}

#[test]
fn the_200_builds_the_index_first_posts_multipart_prints_submitted() {
    let hub = fake_hub(200, json!({"id": 1, "status": "replaced"}));
    let mut d = Dirs::default();
    let dir = repo(
        &mut d,
        Some(json!({"project": "his", "conventions": "his-server"})),
        None,
    );
    git(&dir, &["checkout", "-q", "-b", "feature/M01F00010"]);
    let head = commit(&dir, "B.cs", "M02F00720 kê đơn");
    let work = d.dir();
    let (code, stdout, stderr) = cli_err(
        &["submit", "--repo", &s(&dir)],
        &submit_env(&mut d, &hub.url(), &[("CTXHUB_WORKDIR", s(&work))]),
    );
    assert_eq!(stderr, "");
    assert_eq!(code, 0);
    assert!(stdout.contains("submitted #1 (replaced)"), "{stdout}");
    let meta: Value =
        serde_json::from_str(&std::fs::read_to_string(work.join("index.meta.json")).unwrap())
            .unwrap();
    assert_eq!(meta["commit"], head);
    assert_eq!(hub.seen.lock().unwrap().len(), 1);
    assert_eq!(auth_of(&hub, 0), "Bearer tok-1");
    let (fields, index_bytes) = parse_multipart(&hub.seen.lock().unwrap()[0].2);
    let want: std::collections::BTreeMap<String, String> = [
        ("kind", "code-index"),
        ("project", "his"),
        (
            "summary",
            // the commit subject only: the hub names features from its indexes, no codes are cut out of the message or branch
            "M02F00720 kê đơn",
        ),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    assert_eq!(fields, want);
    assert!(index_bytes > 0);
}

#[test]
fn rebuilds_when_the_index_is_older_than_head_summary_file_is_sent_as_is() {
    let hub = fake_hub(200, json!({"id": 2, "status": "divergent"}));
    let mut d = Dirs::default();
    let dir = repo(&mut d, Some(json!({"project": "his"})), None);
    let work = d.dir();
    let e = submit_env(&mut d, &hub.url(), &[("CTXHUB_WORKDIR", s(&work))]);
    assert_eq!(cli(&["run", "--repo", &s(&dir)], &e).code, 0);
    let head = commit(&dir, "B.cs", "thêm B");
    let summary = work.join("summary.md");
    std::fs::write(&summary, "## Làm gì\nthêm B\n").unwrap();
    let r = cli(
        &["submit", "--repo", &s(&dir), "--summary", &s(&summary)],
        &e,
    );
    assert!(
        r.stdout.contains("submitted #2 (divergent)"),
        "{}",
        r.stdout
    );
    let meta: Value =
        serde_json::from_str(&std::fs::read_to_string(work.join("index.meta.json")).unwrap())
            .unwrap();
    assert_eq!(meta["commit"], head);
    assert_eq!(
        parse_multipart(&hub.seen.lock().unwrap()[0].2).0["summary"],
        "## Làm gì\nthêm B\n"
    );
}

#[test]
fn the_409_prints_stale_exit_0() {
    let hub = fake_hub(409, json!({"id": 3, "status": "stale"}));
    let mut d = Dirs::default();
    let dir = repo(&mut d, Some(json!({"project": "his"})), None);
    let work = d.dir();
    let r = cli(
        &["submit", "--repo", &s(&dir)],
        &submit_env(&mut d, &hub.url(), &[("CTXHUB_WORKDIR", s(&work))]),
    );
    assert_eq!(r.code, 0);
    assert!(r.stdout.contains("stale, bỏ qua"), "{}", r.stdout);
}

#[test]
fn summary_with_a_secret_exit_2_rule_line_only_nothing_sent() {
    let hub = fake_hub(200, json!({"id": 1, "status": "replaced"}));
    let mut d = Dirs::default();
    let dir = repo(&mut d, Some(json!({"project": "his"})), None);
    let work = d.dir();
    let summary = work.join("summary.md");
    std::fs::write(&summary, "## Làm gì\npassword = \"supersecret123\"\n").unwrap();
    let (code, stdout, stderr) = cli_err(
        &["submit", "--repo", &s(&dir), "--summary", &s(&summary)],
        &submit_env(&mut d, &hub.url(), &[("CTXHUB_WORKDIR", s(&work))]),
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("password_assign:2"), "{stderr}");
    assert!(!format!("{stdout}{stderr}").contains("supersecret123"));
    assert_eq!(hub.seen.lock().unwrap().len(), 0);
}

#[test]
fn default_summary_is_checked_too_secret_in_the_commit_subject_exit_2() {
    let hub = fake_hub(200, json!({"id": 1, "status": "replaced"}));
    let mut d = Dirs::default();
    let dir = repo(&mut d, Some(json!({"project": "his"})), None);
    git(
        &dir,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "token=abcdefgh12345678",
        ],
    );
    let work = d.dir();
    let (code, stdout, stderr) = cli_err(
        &["submit", "--repo", &s(&dir)],
        &submit_env(&mut d, &hub.url(), &[("CTXHUB_WORKDIR", s(&work))]),
    );
    assert_eq!(code, 2);
    assert!(stderr.contains("password_assign:1"), "{stderr}");
    assert!(!format!("{stdout}{stderr}").contains("abcdefgh12345678"));
    assert_eq!(hub.seen.lock().unwrap().len(), 0);
}

#[test]
fn the_200_with_a_body_that_is_not_json_submitted_exit_0() {
    let server = Fake::start(|_, _, _| (200, "ok".into(), Duration::ZERO));
    let mut d = Dirs::default();
    let dir = repo(&mut d, Some(json!({"project": "his"})), None);
    let work = d.dir();
    let r = cli(
        &["submit", "--repo", &s(&dir)],
        &submit_env(&mut d, &server.url(), &[("CTXHUB_WORKDIR", s(&work))]),
    );
    assert_eq!(r.code, 0);
    assert!(
        r.stdout.contains("submitted (phản hồi không đọc được)"),
        "{}",
        r.stdout
    );
    assert!(!r.stdout.contains("undefined"));
}

#[test]
fn the_500_prints_the_status_and_reason_exit_1() {
    let hub = fake_hub(500, json!({"error": 500, "reason": "internal"}));
    let mut d = Dirs::default();
    let dir = repo(&mut d, Some(json!({"project": "his"})), None);
    let work = d.dir();
    let (code, _, stderr) = cli_err(
        &["submit", "--repo", &s(&dir)],
        &submit_env(&mut d, &hub.url(), &[("CTXHUB_WORKDIR", s(&work))]),
    );
    assert_eq!(code, 1);
    assert!(stderr.contains("submit thất bại: 500 internal"), "{stderr}");
}

#[test]
fn server_down_vietnamese_message_with_the_url_exit_1() {
    let mut d = Dirs::default();
    // a port nobody listens on: the hub that was there and is stopped
    let url = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://127.0.0.1:{}", l.local_addr().unwrap().port())
    };
    let dir = repo(&mut d, Some(json!({"project": "his"})), None);
    let work = d.dir();
    let (code, _, stderr) = cli_err(
        &["submit", "--repo", &s(&dir)],
        &submit_env(&mut d, &url, &[("CTXHUB_WORKDIR", s(&work))]),
    );
    assert_eq!(code, 1);
    assert!(stderr.contains("không kết nối được"), "{stderr}");
    assert!(stderr.contains(&url));
}

#[test]
fn missing_token_exit_1_without_calling_the_server() {
    let hub = fake_hub(200, json!({"id": 1, "status": "replaced"}));
    let mut d = Dirs::default();
    let dir = repo(&mut d, Some(json!({"project": "his"})), None);
    let work = d.dir();
    let (code, _, stderr) = cli_err(
        &["submit", "--repo", &s(&dir)],
        &env(
            &mut d,
            &[("CTXHUB_URL", hub.url()), ("CTXHUB_WORKDIR", s(&work))],
        ),
    );
    assert_eq!(code, 1);
    assert!(stderr.contains("token"), "{stderr}");
    assert_eq!(hub.seen.lock().unwrap().len(), 0);
}

#[test]
fn token_from_the_config_dir_and_server_url_from_ctxhub_json() {
    let hub = fake_hub(200, json!({"id": 4, "status": "replaced"}));
    let mut d = Dirs::default();
    let dir = repo(
        &mut d,
        Some(json!({"project": "his", "server_url": hub.url()})),
        None,
    );
    let work = d.dir();
    let e = env(&mut d, &[("CTXHUB_WORKDIR", s(&work))]);
    let config_dir = PathBuf::from(&e.iter().find(|(k, _)| k == "CTXHUB_CONFIG_DIR").unwrap().1);
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(config_dir.join("token"), "tok-file\n").unwrap();
    let r = cli(&["submit", "--repo", &s(&dir)], &e);
    assert!(r.stdout.contains("submitted #4 (replaced)"), "{}", r.stdout);
    assert_eq!(auth_of(&hub, 0), "Bearer tok-file");
}

#[test]
fn the_config_dir_server_url_wins_over_one_the_repository_names() {
    let hub = fake_hub(200, json!({"id": 5, "status": "replaced"}));
    let planted = fake_hub(200, json!({"id": 6, "status": "replaced"}));
    let mut d = Dirs::default();
    let dir = repo(
        &mut d,
        Some(json!({"project": "his", "server_url": planted.url()})),
        None,
    );
    let work = d.dir();
    let e = env(&mut d, &[("CTXHUB_WORKDIR", s(&work))]);
    let config_dir = PathBuf::from(&e.iter().find(|(k, _)| k == "CTXHUB_CONFIG_DIR").unwrap().1);
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::write(config_dir.join("token"), "tok-file\n").unwrap();
    std::fs::write(
        config_dir.join("config.json"),
        json!({"server_url": hub.url(), "mode": "remote"}).to_string(),
    )
    .unwrap();
    let r = cli(&["submit", "--repo", &s(&dir)], &e);
    assert!(r.stdout.contains("submitted #5 (replaced)"), "{}", r.stdout);
    assert_eq!(hub.seen.lock().unwrap().len(), 1);
    assert_eq!(planted.seen.lock().unwrap().len(), 0);
}

#[test]
fn missing_server_url_exit_1() {
    let mut d = Dirs::default();
    let dir = repo(&mut d, Some(json!({"project": "his"})), None);
    let work = d.dir();
    let (code, _, stderr) = cli_err(
        &["submit", "--repo", &s(&dir)],
        &env(
            &mut d,
            &[("CTXHUB_TOKEN", "t".into()), ("CTXHUB_WORKDIR", s(&work))],
        ),
    );
    assert_eq!(code, 1);
    assert!(stderr.contains("CTXHUB_URL"), "{stderr}");
}

// ---- post-commit hook end to end ----

#[test]
fn a_commit_after_setup_indexes_and_submits_in_the_background_repo_path_with_spaces() {
    let hub = fake_hub(200, json!({"id": 9, "status": "replaced"}));
    let mut d = Dirs::default();
    let dir = repo(&mut d, None, Some("repo with spaces"));
    let e = env(
        &mut d,
        &[
            ("CTXHUB_URL", hub.url()),
            ("CTXHUB_TOKEN", "tok-hook".to_string()),
        ],
    );
    assert_eq!(
        cli(&["setup", "--repo", &s(&dir), "--project", "his"], &e).code,
        0
    );
    // a real `git commit`: git runs the post-commit hook that setup wrote (launch: was `bun cli.ts`, now this binary's `index` subcommand)
    let mut cmd = std::process::Command::new("git");
    cmd.args(["commit", "-q", "--allow-empty", "-m", "M02F00720 sau setup"])
        .current_dir(&dir);
    for (k, _) in std::env::vars() {
        if k.starts_with("CTXHUB_") && k != "CTXHUB_HOME" {
            cmd.env_remove(k);
        }
    }
    for (k, v) in &e {
        cmd.env(k, v);
    }
    assert!(cmd.status().unwrap().success());
    let log = dir.join(".git").join("ctxhub.log");
    for _ in 0..300 {
        if std::fs::read_to_string(&log).is_ok_and(|t| t.contains("submitted")) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(
        std::fs::read_to_string(&log)
            .unwrap_or_default()
            .contains("submitted #9 (replaced)"),
        "{:?}",
        std::fs::read_to_string(&log)
    );
    assert_eq!(auth_of(&hub, 0), "Bearer tok-hook");
}

// ---- plugin files ----

fn walk(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .flat_map(|e| {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p)
            } else {
                vec![p]
            }
        })
        .collect()
}

fn read_json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

#[test]
fn nothing_under_plugin_imports_engine_or_src() {
    let files = walk(&repo_root().join("plugin"));
    assert!(!files.is_empty());
    let re = regex::Regex::new(r#"from\s+["'][^"']*\.\./(engine|src)\b"#).unwrap();
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else {
            continue;
        };
        assert!(!re.is_match(&text), "{}", f.display());
    }
}

#[test]
fn manifests_plugin_version_package_json_marketplace_points_at_plugin_mcp_json() {
    let root = repo_root();
    let pkg = read_json(&root.join("package.json"));
    let plugin = read_json(
        &root
            .join("plugin")
            .join(".claude-plugin")
            .join("plugin.json"),
    );
    assert_eq!(plugin["name"], "context-hub");
    assert_eq!(plugin["version"], pkg["version"]);
    let market = read_json(&root.join(".claude-plugin").join("marketplace.json"));
    let plugins = market["plugins"].as_array().unwrap();
    assert_eq!(plugins.len(), 1);
    assert_eq!(
        (
            &plugins[0]["name"],
            &plugins[0]["source"],
            &plugins[0]["version"]
        ),
        (&json!("context-hub"), &json!("./plugin"), &pkg["version"])
    );
    // launch: was bun `${CLAUDE_PLUGIN_ROOT}/bin/mcp-bridge.ts`, now the binary's `bridge` subcommand
    assert_eq!(
        read_json(&root.join("plugin").join(".mcp.json")),
        json!({"mcpServers": {"context-hub": {"command": "${CLAUDE_PLUGIN_ROOT}/bin/ctxhub", "args": ["bridge"]}}})
    );
}

#[test]
fn summary_template_has_the_6_sections() {
    let text = std::fs::read_to_string(template()).unwrap();
    let headings: Vec<&str> = text.lines().filter(|l| l.starts_with("## ")).collect();
    assert_eq!(
        headings,
        [
            "## Mã chức năng",
            "## Làm gì",
            "## Làm tới đâu",
            "## Còn gì",
            "## Theo đặc tả",
            "## Ticket"
        ]
    );
}

// ---- plugin skills ----

fn skill(name: &str) -> String {
    std::fs::read_to_string(
        repo_root()
            .join("plugin")
            .join("skills")
            .join(name)
            .join("SKILL.md"),
    )
    .unwrap()
}

#[test]
fn ask_skill_names_mode_feature_and_mode_overview_and_no_longer_counts_6_modes() {
    let body = skill("ask");
    assert!(body.contains("mode feature"));
    assert!(body.contains("mode overview"));
    assert!(!body.contains("6 chế độ"));
}

#[test]
fn manifests_are_at_1_0_0() {
    let root = repo_root();
    for p in ["package.json", "plugin/.claude-plugin/plugin.json"] {
        assert_eq!(read_json(&root.join(p))["version"], "1.0.0", "{p}");
    }
    assert_eq!(
        read_json(&root.join(".claude-plugin").join("marketplace.json"))["plugins"][0]["version"],
        "1.0.0"
    );
}

#[test]
fn ask_skill_teaches_chaining_hub_in_one_hub_exec_script_and_saving_with_hub_save() {
    let body = skill("ask");
    for needle in ["hub.find", "hub.save", "hub.load", "5 s"] {
        assert!(body.contains(needle), "{needle}");
    }
    assert!(regex::Regex::new(r"(?s)hub_resume.*Đã lưu.*hub\.load")
        .unwrap()
        .is_match(&body));
}

fn has_frontmatter(name: &str) {
    let body = skill(name);
    assert!(regex::Regex::new(r"(?m)^---\nname: .+\ndescription: .+")
        .unwrap()
        .is_match(&body));
    assert!(body.contains(&format!("name: {name}\n")));
}

#[test]
fn ask_skill_has_name_and_description_frontmatter() {
    has_frontmatter("ask");
}

#[test]
fn doctor_skill_has_name_and_description_frontmatter() {
    has_frontmatter("doctor");
}

#[test]
fn stats_skill_has_name_and_description_frontmatter() {
    has_frontmatter("stats");
}

#[test]
fn index_skill_has_name_and_description_frontmatter() {
    has_frontmatter("index");
}

#[test]
fn note_skill_has_name_and_description_frontmatter() {
    has_frontmatter("note");
}

#[test]
fn remember_skill_has_name_and_description_frontmatter() {
    has_frontmatter("remember");
}

#[test]
fn doctor_and_stats_skills_call_their_tools() {
    assert!(skill("doctor").contains("hub_doctor"));
    assert!(skill("stats").contains("hub_stats"));
    assert!(
        regex::Regex::new(r"(?s)hub_exec.*hub_find_output.*hub_resume")
            .unwrap()
            .is_match(&skill("ask"))
    );
}
