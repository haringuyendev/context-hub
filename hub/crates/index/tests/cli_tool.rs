//! Tests of the `ctxhub index` command line (run, submit, setup, the post-commit hook, usage). tests/plugin-tool.test.ts, the other
//! source the plan names for this file, tests the Claude Code PostToolUse hook; it is ported with the hook (Task 21), not here.
mod hubtest;

use ctxhub_core::config::workdir_of;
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
    for args in [
        vec![],
        vec!["bogus"],
        vec!["run", "--nope"],
        vec!["run", "--out"],
        vec!["enroll", "--repo", "x"],
        vec!["enroll", "--project", "p"],
        vec![
            "enroll",
            "--project",
            "p",
            "--repo",
            "x",
            "--conventions",
            "folder",
        ],
    ] {
        let r = hub.index(&args, &[]);
        assert_eq!(r.code, 1, "{args:?}");
        assert!(
            r.stderr.starts_with("usage: ctxhub index run [--full]"),
            "{args:?}: {}",
            r.stderr
        );
    }
}

#[test]
fn run_writes_the_index_and_its_meta_and_says_so() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = tmp.dir().join("mini-his");
    assert!(Command::new("cp")
        .args(["-R", &s(&hubtest::fixtures().join("mini-his")), &s(&repo)])
        .status()
        .unwrap()
        .success());
    let out = tmp.dir().join("elsewhere").join("index.json.gz");
    let r = hub.index(
        &["run", "--full", "--repo", &s(&repo), "--out", &s(&out)],
        &[],
    );
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert!(r.stdout.starts_with("indexed "), "{}", r.stdout);
    assert!(r.stdout.contains(" files in ") && r.stdout.contains("KB, "));
    assert!(out.exists());
    let meta = read_json(&workdir_of(&repo).join("index.meta.json"));
    assert_eq!(meta["size_bytes"], std::fs::metadata(&out).unwrap().len());
    assert!(meta["ms"].is_u64() && meta["warnings"].is_u64());
}

#[test]
fn submit_without_a_token_exits_1_and_says_how_to_set_one() {
    let mut tmp = Tmp::default();
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    let empty = tmp.dir();
    let r = ctxhub(
        &["index", "submit", "--repo", &s(&repo)],
        None,
        &[("CTXHUB_CONFIG_DIR", &s(&empty)), ("HOME", &s(&empty))],
    );
    assert_eq!(r.code, 1);
    assert!(r.stderr.contains("thiếu token"));
}

#[test]
fn submit_builds_the_index_and_posts_it_to_the_hub() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    assert_eq!(
        hub.enroll(&["--project", "example", "--repo", &s(&repo)])
            .code,
        0
    );
    let r = hub.index(&["submit", "--repo", &s(&repo)], &[]);
    assert_eq!((r.code, r.stderr.as_str()), (0, ""));
    assert!(
        r.stdout.contains("indexed ") && r.stdout.contains("submitted #"),
        "{}",
        r.stdout
    );
    let meta = read_json(&workdir_of(&repo).join("index.meta.json"));
    assert_eq!(meta["commit"], git(&repo, &["rev-parse", "HEAD"]));
}

#[test]
fn submit_to_a_hub_that_is_down_exits_1() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    let r = hub.index(
        &["submit", "--repo", &s(&repo)],
        &[("CTXHUB_URL", "http://127.0.0.1:1")],
    );
    assert_eq!(r.code, 1);
    assert!(
        r.stderr
            .contains("không kết nối được server http://127.0.0.1:1"),
        "{}",
        r.stderr
    );
}

#[test]
fn submit_with_a_secret_in_the_summary_exits_2_and_sends_nothing() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    let summary = tmp.dir().join("summary.md");
    std::fs::write(&summary, "password = hunter2hunter2\n").unwrap();
    let r = hub.index(
        &["submit", "--repo", &s(&repo), "--summary", &s(&summary)],
        &[],
    );
    assert_eq!(r.code, 2);
    assert!(r.stderr.contains("secrets found in summary"));
    assert!(!workdir_of(&repo).join("index.json.gz").exists());
}

#[test]
fn setup_writes_config_hook_exclude_and_token_and_is_safe_to_run_again() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    let cfg = tmp.dir().join("cfg");
    let env = [("CTXHUB_CONFIG_DIR", s(&cfg))];
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let r = hub.index(
        &[
            "setup",
            "--repo",
            &s(&repo),
            "--project",
            "example",
            "--server",
            "http://hub.example",
            "--token",
            "t0ken",
        ],
        &env,
    );
    assert_eq!((r.code, r.stderr.as_str()), (0, ""));
    let config = read_json(&repo.join("ctxhub.json"));
    for (k, v) in [
        ("project", "example"),
        ("repo", "his-server"),
        ("conventions", "generic"),
        ("default_branch", "main"),
        ("server_url", "http://hub.example"),
    ] {
        assert_eq!(config[k], v, "{k}");
    }
    let hook = repo.join(".git").join("hooks").join("post-commit");
    let text = std::fs::read_to_string(&hook).unwrap();
    assert_ne!(
        std::fs::metadata(&hook).unwrap().permissions().mode() & 0o111,
        0
    );
    assert!(
        text.contains(&format!("CTXHUB='{}'", s(hubtest::binary())))
            && text.contains("index run --repo"),
        "{text}"
    );
    assert!(text.contains(r#""$0" index run --repo "$1" && "$0" index submit --repo "$1""#));
    assert!(
        std::fs::read_to_string(repo.join(".git").join("info").join("exclude"))
            .unwrap()
            .lines()
            .any(|l| l == ".ctxhub/")
    );
    let token = cfg.join("token");
    assert_eq!(std::fs::read_to_string(&token).unwrap(), "t0ken\n");
    assert_eq!(
        std::fs::metadata(&token).unwrap().permissions().mode() & 0o777,
        0o600
    );

    let again = hub.index(&["setup", "--repo", &s(&repo)], &env);
    assert_eq!(again.code, 0);
    assert!(again.stdout.contains("ctxhub.json đã có, giữ nguyên"));
    assert!(again.stdout.contains("không ghi đè"));
    assert_eq!(std::fs::read_to_string(&hook).unwrap(), text);
    let excludes = std::fs::read_to_string(repo.join(".git").join("info").join("exclude")).unwrap();
    assert_eq!(excludes.lines().filter(|l| *l == ".ctxhub/").count(), 1);
}

#[test]
fn setup_writes_the_convention_the_enrolment_cache_holds() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    std::fs::create_dir_all(workdir_of(&repo)).unwrap();
    std::fs::write(
        workdir_of(&repo).join("repo.json"),
        r#"{"conventions":"his-server"}"#,
    )
    .unwrap();
    let cfg = tmp.dir().join("cfg");
    let r = hub.index(
        &["setup", "--repo", &s(&repo), "--project", "example"],
        &[("CTXHUB_CONFIG_DIR", &s(&cfg))],
    );
    assert_eq!((r.code, r.stderr.as_str()), (0, ""));
    // a generic ctxhub.json would win over the cache for good
    assert_eq!(
        read_json(&repo.join("ctxhub.json"))["conventions"],
        "his-server"
    );
}

#[test]
fn setup_without_a_config_needs_a_project_and_outside_git_it_refuses() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    let r = hub.index(&["setup", "--repo", &s(&repo)], &[]);
    assert_eq!(r.code, 1);
    assert!(r
        .stderr
        .contains("chưa có ctxhub.json: cần --project <slug>"));
    let plain = tmp.dir();
    let r = hub.index(&["setup", "--repo", &s(&plain), "--project", "p"], &[]);
    assert_eq!(r.code, 1);
    assert!(r.stderr.contains("không phải repo git"));
}

#[test]
fn the_post_commit_hook_indexes_and_submits_and_logs_to_git_ctxhub_log() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    assert_eq!(
        hub.enroll(&["--project", "example", "--repo", &s(&repo)])
            .code,
        0
    );
    assert_eq!(
        hub.index(&["setup", "--repo", &s(&repo), "--project", "example"], &[])
            .code,
        0
    );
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
    assert!(
        log.contains("indexed ") && log.contains("submitted #"),
        "{log}"
    );
}

// ---- hooks the Bun version installed (cutover): they call a program that is gone ----

/// The post-commit text of the Bun version (plugin/bin/post-commit filled in by `ctxhub-index setup`).
const BUN_HOOK: &str = "#!/bin/sh\n# context-hub: sau mỗi commit, index repo rồi nộp lên hub, chạy nền nên commit không phải chờ.\n# Do \"ctxhub-index setup\" sinh ra từ plugin/bin/post-commit; kết quả ghi vào file LOG.\nBUN='/gone/bun'\nCLI='/gone/engine/cli.ts'\nREPO='/gone/repo'\nLOG='/gone/ctxhub.log'\nnohup sh -c '\"$0\" \"$1\" run --repo \"$2\" && \"$0\" \"$1\" submit --repo \"$2\"' \"$BUN\" \"$CLI\" \"$REPO\" >>\"$LOG\" 2>&1 </dev/null &\nexit 0\n";
const HOOK_NAMES: [&str; 3] = ["post-commit", "post-merge", "post-rewrite"];

fn put_hooks(repo: &Path, text: &str) {
    let hooks = repo.join(".git").join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    for name in HOOK_NAMES {
        std::fs::write(hooks.join(name), text).unwrap();
        std::fs::set_permissions(hooks.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

fn hook_of(repo: &Path, name: &str) -> String {
    std::fs::read_to_string(repo.join(".git").join("hooks").join(name)).unwrap()
}

#[test]
fn setup_rewrites_the_three_hooks_of_the_bun_version_and_they_index_and_log() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    assert_eq!(
        hub.enroll(&["--project", "example", "--repo", &s(&repo)])
            .code,
        0
    );
    put_hooks(&repo, BUN_HOOK);
    let r = hub.index(&["setup", "--repo", &s(&repo), "--project", "example"], &[]);
    assert_eq!(r.code, 0, "{}", r.stderr);
    for name in HOOK_NAMES {
        let text = hook_of(&repo, name);
        assert!(
            text.contains("index run") && text.contains("index submit"),
            "{name}: {text}"
        );
        assert!(
            !text.contains("engine/cli.ts") && !text.contains("/gone/"),
            "{name}: {text}"
        );
        assert_eq!(
            std::fs::metadata(repo.join(".git").join("hooks").join(name))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
    }
    let status = Command::new("sh")
        .arg(repo.join(".git").join("hooks").join("post-commit"))
        .current_dir(&repo)
        .env("CTXHUB_CONFIG_DIR", &hub.config_dir)
        .env("HOME", &hub.home)
        .env_remove("CTXHUB_TOKEN")
        .env_remove("CTXHUB_URL")
        .status()
        .unwrap();
    assert!(status.success());
    let log = wait_for(&repo.join(".git").join("ctxhub.log"), "submitted #");
    assert!(
        log.contains("indexed ") && log.contains("submitted #"),
        "{log}"
    );
}

#[test]
fn enroll_leaves_a_bun_hook_alone_without_git_hooks_and_rewrites_it_with_git_hooks() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    put_hooks(&repo, BUN_HOOK);
    assert_eq!(
        hub.enroll(&["--project", "example", "--repo", &s(&repo)])
            .code,
        0
    );
    for name in HOOK_NAMES {
        assert_eq!(
            hook_of(&repo, name),
            BUN_HOOK,
            "{name} changed without --git-hooks"
        );
    }
    let r = hub.enroll(&["--project", "example", "--repo", &s(&repo), "--git-hooks"]);
    assert_eq!(r.code, 0);
    for name in HOOK_NAMES {
        assert!(hook_of(&repo, name).contains("index run"), "{name}");
    }
}

#[test]
fn a_bun_hook_with_one_line_of_the_users_added_is_not_touched_by_setup() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    assert_eq!(
        hub.enroll(&["--project", "example", "--repo", &s(&repo)])
            .code,
        0
    );
    let one_more = format!("{BUN_HOOK}echo mine\n");
    put_hooks(&repo, &one_more);
    assert_eq!(
        hub.index(&["setup", "--repo", &s(&repo), "--project", "example"], &[])
            .code,
        0
    );
    for name in HOOK_NAMES {
        assert_eq!(hook_of(&repo, name), one_more, "{name}");
    }
}

#[test]
fn the_hook_runs_the_binary_pinned_in_home_local_bin_when_it_is_there_else_the_running_one() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let first = make_repo(&tmp.dir(), Some(HIS), true);
    assert_eq!(
        hub.index(
            &["setup", "--repo", &s(&first), "--project", "example"],
            &[]
        )
        .code,
        0
    );
    let exe = hubtest::binary().to_path_buf();
    assert!(
        hook_of(&first, "post-commit").contains(&s(&exe)),
        "no pinned binary: the running one"
    );
    let pinned_dir = hub.home.join(".local").join("bin");
    std::fs::create_dir_all(&pinned_dir).unwrap();
    let pinned = pinned_dir.join("ctxhub");
    std::fs::write(&pinned, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&pinned, std::fs::Permissions::from_mode(0o755)).unwrap();
    let second = make_repo(&tmp.dir(), Some("git@example.com:org/other.git"), true);
    assert_eq!(
        hub.index(
            &["setup", "--repo", &s(&second), "--project", "example"],
            &[]
        )
        .code,
        0
    );
    let hook = hook_of(&second, "post-commit");
    assert!(
        hook.contains(&s(&pinned)) && !hook.contains(&s(&exe)),
        "{hook}"
    );
}

#[test]
fn a_hook_of_the_user_is_not_touched_by_setup_or_enroll_even_one_that_carries_our_mark() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = make_repo(&tmp.dir(), Some(HIS), true);
    let hooks = repo.join(".git").join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    // a plain user hook, and the Bun hook with lines of the user's added to it
    let mine = "#!/bin/sh\necho mine\n";
    let extended = format!("{BUN_HOOK}echo one\necho two\necho three\necho four\n");
    std::fs::write(hooks.join("post-commit"), mine).unwrap();
    std::fs::write(hooks.join("post-merge"), &extended).unwrap();
    assert_eq!(
        hub.enroll(&["--project", "example", "--repo", &s(&repo)])
            .code,
        0
    );
    assert_eq!(
        hub.index(&["setup", "--repo", &s(&repo), "--project", "example"], &[])
            .code,
        0
    );
    assert_eq!(hook_of(&repo, "post-commit"), mine);
    assert_eq!(hook_of(&repo, "post-merge"), extended);
    assert!(!hooks.join("post-rewrite").exists());
}
#[test]
fn run_names_the_features_it_found() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = tmp.dir().join("mini-his");
    assert!(Command::new("cp")
        .args(["-R", &s(&hubtest::fixtures().join("mini-his")), &s(&repo)])
        .status()
        .unwrap()
        .success());
    let out = tmp.dir().join("elsewhere").join("index.json.gz");
    let r = hub.index(
        &["run", "--full", "--repo", &s(&repo), "--out", &s(&out)],
        &[],
    );
    assert_eq!(r.code, 0, "{}", r.stderr);
    let line = r
        .stdout
        .lines()
        .find(|l| l.contains(" features over "))
        .unwrap_or_else(|| panic!("{}", r.stdout));
    assert!(
        line.starts_with("2 features over ") && line.contains("M02F00720 "),
        "{line}"
    );
}

#[test]
fn features_lists_every_feature_and_the_files_of_one_from_the_local_index() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = tmp.dir().join("mini-his");
    assert!(Command::new("cp")
        .args(["-R", &s(&hubtest::fixtures().join("mini-his")), &s(&repo)])
        .status()
        .unwrap()
        .success());
    let out = tmp.dir().join("i").join("index.json.gz");
    assert_eq!(
        hub.index(
            &["run", "--full", "--repo", &s(&repo), "--out", &s(&out)],
            &[]
        )
        .code,
        0
    );
    let r = hub.index(&["features", "--index", &s(&out)], &[]);
    assert_eq!(r.code, 0, "{}", r.stderr);
    let lines: Vec<&str> = r.stdout.lines().collect();
    assert!(lines[0].starts_with("2 features over "), "{}", r.stdout);
    assert!(
        lines
            .iter()
            .any(|l| l.trim_start().starts_with("M02F00720 ")),
        "{}",
        r.stdout
    );
    let r = hub.index(
        &["features", "--index", &s(&out), "--code", "m02f00720"],
        &[],
    );
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert!(
        r.stdout.starts_with("M02F00720 (") && r.stdout.lines().count() > 1,
        "{}",
        r.stdout
    );
    let r = hub.index(&["features", "--index", &s(&out), "--code", "nope"], &[]);
    assert_eq!(r.code, 1);
    assert!(r.stderr.contains("no feature nope"), "{}", r.stderr);
}

#[test]
fn run_keeps_the_feature_names_of_the_last_local_index_of_the_repo() {
    let (hub, mut tmp) = (Hub::start(), Tmp::default());
    let repo = tmp.dir().join("mini-his");
    assert!(Command::new("cp")
        .args(["-R", &s(&hubtest::fixtures().join("mini-his")), &s(&repo)])
        .status()
        .unwrap()
        .success());
    let out = tmp.dir().join("i").join("index.json.gz");
    let run = || {
        hub.index(
            &["run", "--full", "--repo", &s(&repo), "--out", &s(&out)],
            &[],
        )
    };
    assert_eq!(run().code, 0);
    // the last index named the IAM feature otherwise (an earlier cut of the clusters)
    let read = || -> serde_json::Value {
        serde_json::from_reader(flate2::read::GzDecoder::new(
            std::fs::File::open(&out).unwrap(),
        ))
        .unwrap()
    };
    let mut index = read();
    for f in index["features"].as_array_mut().unwrap() {
        if f["code"] == "IAMF40030" {
            f["code"] = "user-admin".into();
        }
    }
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    std::io::Write::write_all(&mut gz, &serde_json::to_vec(&index).unwrap()).unwrap();
    std::fs::write(&out, gz.finish().unwrap()).unwrap();

    let r = run();
    assert_eq!(r.code, 0, "{}", r.stderr);
    let line = r
        .stdout
        .lines()
        .find(|l| l.contains(" features over "))
        .unwrap_or_else(|| panic!("{}", r.stdout));
    assert!(
        line.contains("user-admin ") && line.contains("M02F00720 "),
        "{line}"
    );
    let mut codes: Vec<String> = read()["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["code"].as_str().unwrap().to_string())
        .collect();
    codes.sort();
    assert_eq!(codes, ["M02F00720", "user-admin"], "{codes:?}");
}
