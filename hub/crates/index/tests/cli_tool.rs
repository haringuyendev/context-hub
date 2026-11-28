//! Tests of the `ctxhub index` command line (run, submit, setup, the post-commit hook, usage). tests/plugin-tool.test.ts, the other
//! source the plan names for this file, tests the Claude Code PostToolUse hook; it is ported with the hook (Task 21), not here.
mod hubtest;

use hubtest::{ctxhub, git, make_repo, read_json, Hub, Tmp};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

const HIS: &str = "git@example.com:org/his-server.git";

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn wait_for(file: &Path, needle: &str) -> String {
    let until = Instant::now() + Duration::from_secs(90);
    loop {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        if text.contains(needle) || Instant::now() > until {
            return text;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn a_wrong_command_or_flag_prints_the_usage_and_exits_1() {
    let hub = Hub::start();
    for args in [vec![], vec!["bogus"], vec!["run", "--nope"], vec!["run", "--out"], vec!["enroll", "--repo", "x"], vec!["enroll", "--project", "p"], vec!["enroll", "--project", "p", "--repo", "x", "--conventions", "folder"]] {
        let r = hub.index(&args, &[]);
        assert_eq!(r.code, 1, "{args:?}");
        assert!(r.stderr.starts_with("usage: ctxhub index run [--full]"), "{args:?}: {}", r.stderr);
    }
}

#[test]
fn run_writes_the_index_and_its_meta_and_says_so() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = tmp.dir().join("mini-his");
    assert!(Command::new("cp").args(["-R", &s(&hubtest::fixtures().join("mini-his")), &s(&repo)]).status().unwrap().success());
    let out = tmp.dir().join("elsewhere").join("index.json.gz");
    let r = hub.index(&["run", "--full", "--repo", &s(&repo), "--out", &s(&out)], &[]);
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert!(r.stdout.starts_with("indexed "), "{}", r.stdout);
    assert!(r.stdout.contains(" files in ") && r.stdout.contains("KB, "));
    assert!(out.exists());
    let meta = read_json(&repo.join(".ctxhub").join("index.meta.json"));
    assert_eq!(meta["size_bytes"], std::fs::metadata(&out).unwrap().len());
    assert!(meta["ms"].is_u64() && meta["warnings"].is_u64());
}

#[test]
fn submit_without_a_token_exits_1_and_says_how_to_set_one() {
    let mut tmp = Tmp::default();
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    let empty = tmp.dir();
    let r = ctxhub(&["index", "submit", "--repo", &s(&repo)], None, &[("CTXHUB_CONFIG_DIR", &s(&empty)), ("HOME", &s(&empty))]);
    assert_eq!(r.code, 1);
    assert!(r.stderr.contains("thiếu token"));
}

#[test]
fn submit_builds_the_index_and_posts_it_to_the_hub() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    assert_eq!(hub.enroll(&["--project", "medviet", "--repo", &s(&repo)]).code, 0);
    let r = hub.index(&["submit", "--repo", &s(&repo)], &[]);
    assert_eq!((r.code, r.stderr.as_str()), (0, ""));
    assert!(r.stdout.contains("indexed ") && r.stdout.contains("submitted #"), "{}", r.stdout);
    let meta = read_json(&repo.join(".ctxhub").join("index.meta.json"));
    assert_eq!(meta["commit"], git(&repo, &["rev-parse", "HEAD"]));
}

#[test]
fn submit_to_a_hub_that_is_down_exits_1() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    let r = hub.index(&["submit", "--repo", &s(&repo)], &[("CTXHUB_URL", "http://127.0.0.1:1")]);
    assert_eq!(r.code, 1);
    assert!(r.stderr.contains("không kết nối được server http://127.0.0.1:1"), "{}", r.stderr);
}

#[test]
fn submit_with_a_secret_in_the_summary_exits_2_and_sends_nothing() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    let summary = tmp.dir().join("summary.md");
    std::fs::write(&summary, "password = hunter2hunter2\n").unwrap();
    let r = hub.index(&["submit", "--repo", &s(&repo), "--summary", &s(&summary)], &[]);
    assert_eq!(r.code, 2);
    assert!(r.stderr.contains("secrets found in summary"));
    assert!(!repo.join(".ctxhub").join("index.json.gz").exists());
}

#[test]
fn setup_writes_config_hook_exclude_and_token_and_is_safe_to_run_again() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    let cfg = tmp.dir().join("cfg");
    let env = [("CTXHUB_CONFIG_DIR", s(&cfg))];
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let r = hub.index(&["setup", "--repo", &s(&repo), "--project", "medviet", "--server", "http://hub.example", "--token", "t0ken"], &env);
    assert_eq!((r.code, r.stderr.as_str()), (0, ""));
    let config = read_json(&repo.join("ctxhub.json"));
    for (k, v) in [("project", "medviet"), ("repo", "his-server"), ("conventions", "his-server"), ("default_branch", "main"), ("server_url", "http://hub.example")] {
        assert_eq!(config[k], v, "{k}");
    }
    let hook = repo.join(".git").join("hooks").join("post-commit");
    let text = std::fs::read_to_string(&hook).unwrap();
    assert_ne!(std::fs::metadata(&hook).unwrap().permissions().mode() & 0o111, 0);
    assert!(text.contains(&format!("BUN='{}'", s(hubtest::binary()))) && text.contains("CLI='index'"), "{text}");
    assert!(text.contains(r#""$0" "$1" run --repo "$2" && "$0" "$1" submit --repo "$2""#));
    assert!(std::fs::read_to_string(repo.join(".git").join("info").join("exclude")).unwrap().lines().any(|l| l == ".ctxhub/"));
    let token = cfg.join("token");
    assert_eq!(std::fs::read_to_string(&token).unwrap(), "t0ken\n");
    assert_eq!(std::fs::metadata(&token).unwrap().permissions().mode() & 0o777, 0o600);

    let again = hub.index(&["setup", "--repo", &s(&repo)], &env);
    assert_eq!(again.code, 0);
    assert!(again.stdout.contains("ctxhub.json đã có, giữ nguyên"));
    assert!(again.stdout.contains("không ghi đè"));
    assert_eq!(std::fs::read_to_string(&hook).unwrap(), text);
    let excludes = std::fs::read_to_string(repo.join(".git").join("info").join("exclude")).unwrap();
    assert_eq!(excludes.lines().filter(|l| *l == ".ctxhub/").count(), 1);
}

#[test]
fn setup_without_a_config_needs_a_project_and_outside_git_it_refuses() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    let r = hub.index(&["setup", "--repo", &s(&repo)], &[]);
    assert_eq!(r.code, 1);
    assert!(r.stderr.contains("chưa có ctxhub.json: cần --project <slug>"));
    let plain = tmp.dir();
    let r = hub.index(&["setup", "--repo", &s(&plain), "--project", "p"], &[]);
    assert_eq!(r.code, 1);
    assert!(r.stderr.contains("không phải repo git"));
}

#[test]
fn the_post_commit_hook_indexes_and_submits_and_logs_to_git_ctxhub_log() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    assert_eq!(hub.enroll(&["--project", "medviet", "--repo", &s(&repo)]).code, 0);
    assert_eq!(hub.index(&["setup", "--repo", &s(&repo), "--project", "medviet"], &[]).code, 0);
    let hook = repo.join(".git").join("hooks").join("post-commit");
    let status = Command::new("sh")
        .arg(&hook)
        .current_dir(&repo)
        .env("CTXHUB_CONFIG_DIR", &hub.config_dir)
        .env("HOME", &hub.home)
        .env_remove("CTXHUB_TOKEN")
        .env_remove("CTXHUB_URL")
        .status()
        .unwrap();
    assert!(status.success()); // the hook returns at once; the work runs in the background
    let log = wait_for(&repo.join(".git").join("ctxhub.log"), "submitted #");
    assert!(log.contains("indexed ") && log.contains("submitted #"), "{log}");
}

/// The hook with its `BUN` and `CLI` lines replaced, as the Bun engine writes them.
fn bun_style_hook(hook: &Path, bun: &Path, cli: &str) {
    let text = std::fs::read_to_string(hook).unwrap();
    let lines: Vec<String> = text
        .lines()
        .map(|l| match l {
            _ if l.starts_with("BUN=") => format!("BUN='{}'", bun.display()),
            _ if l.starts_with("CLI=") => format!("CLI='{cli}'"),
            _ => l.to_string(),
        })
        .collect();
    std::fs::write(hook, lines.join("\n") + "\n").unwrap();
}

#[test]
fn a_bun_style_hook_switches_to_ctxhub_on_path() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    assert_eq!(hub.enroll(&["--project", "medviet", "--repo", &s(&repo)]).code, 0);
    assert_eq!(hub.index(&["setup", "--repo", &s(&repo), "--project", "medviet"], &[]).code, 0);
    let hook = repo.join(".git").join("hooks").join("post-commit");
    bun_style_hook(&hook, Path::new("/nonexistent/bun"), "/nonexistent/engine/cli.ts");
    let path = format!("{}:/usr/bin:/bin", hubtest::binary().parent().unwrap().display());
    let status = Command::new("sh")
        .arg(&hook)
        .current_dir(&repo)
        .env("PATH", path)
        .env("CTXHUB_CONFIG_DIR", &hub.config_dir)
        .env("HOME", &hub.home)
        .status()
        .unwrap();
    assert!(status.success());
    let log = wait_for(&repo.join(".git").join("ctxhub.log"), "submitted #");
    assert!(log.contains("indexed ") && log.contains("submitted #"), "{log}");
}

#[test]
fn a_bun_style_hook_without_ctxhub_still_runs_the_bun_engine() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    assert_eq!(hub.index(&["setup", "--repo", &s(&repo), "--project", "medviet"], &[]).code, 0);
    let hook = repo.join(".git").join("hooks").join("post-commit");
    let bin = tmp.dir();
    let fake_bun = bin.join("bun");
    std::fs::write(&fake_bun, "#!/bin/sh\necho \"fake-bun $@\"\n").unwrap();
    std::fs::set_permissions(&fake_bun, std::fs::Permissions::from_mode(0o755)).unwrap();
    bun_style_hook(&hook, &fake_bun, "/nonexistent/engine/cli.ts");
    let status = Command::new("sh").arg(&hook).current_dir(&repo).env("PATH", "/usr/bin:/bin").status().unwrap();
    assert!(status.success());
    let log = wait_for(&repo.join(".git").join("ctxhub.log"), "fake-bun");
    // setup records the canonical repo path (macOS /var -> /private/var)
    let canonical = std::fs::canonicalize(&repo).unwrap();
    assert!(log.contains(&format!("fake-bun /nonexistent/engine/cli.ts run --repo {}", s(&canonical))), "{log}");
}
