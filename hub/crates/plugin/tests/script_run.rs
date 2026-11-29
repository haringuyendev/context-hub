//! Port of tests/plugin-script-run.test.ts
//! Added per the brief: no_runtime_gives_clear_error and timeout_kills_process_group.
use ctxhub_plugin::sandbox_run::build_excerpt;
use ctxhub_plugin::script_run::{run, Language, ScriptOpts};
use std::path::PathBuf;

struct Fix {
    _root: tempfile::TempDir,
    cwd: PathBuf,
    tmp: PathBuf,
}

fn fix() -> Fix {
    let root = tempfile::Builder::new()
        .prefix("ctxhub-script-")
        .tempdir()
        .unwrap();
    let base = std::fs::canonicalize(root.path()).unwrap();
    let (cwd, tmp) = (base.join("work"), base.join("tmp"));
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::create_dir_all(&tmp).unwrap();
    Fix {
        _root: root,
        cwd,
        tmp,
    }
}

fn opts(f: &Fix, language: Language, code: &str) -> ScriptOpts {
    let mut o = ScriptOpts::new(language, code, &f.cwd, 120_000, &f.cwd);
    o.tmp_dir = Some(f.tmp.clone());
    o
}

#[test]
fn shell_script_output_and_exit_code() {
    let f = fix();
    let r = run(opts(&f, Language::Shell, "echo hi; exit 3")).unwrap();
    assert_eq!(
        (r.stdout.as_str(), r.exit, r.timed_out),
        ("hi\n", Some(3), false)
    );
}

#[test]
fn javascript_and_typescript_run_with_bun() {
    let f = fix();
    assert_eq!(
        run(opts(&f, Language::Javascript, "console.log(1+1)"))
            .unwrap()
            .stdout,
        "2\n"
    );
    assert_eq!(
        run(opts(
            &f,
            Language::Typescript,
            "const n: number = 3; console.log(n)"
        ))
        .unwrap()
        .stdout,
        "3\n"
    );
}

#[test]
fn runs_in_cwd() {
    let f = fix();
    assert_eq!(
        run(opts(&f, Language::Shell, "pwd")).unwrap().stdout.trim(),
        f.cwd.to_str().unwrap()
    );
}

#[test]
fn timeout_kills_the_group_and_reports_124() {
    let f = fix();
    let mut o = opts(&f, Language::Shell, "sleep 30 & sleep 30");
    o.timeout_ms = 300;
    let r = run(o).unwrap();
    assert_eq!((r.exit, r.timed_out), (Some(124), true));
}

#[test]
fn timeout_kills_process_group() {
    let f = fix();
    let mut o = opts(&f, Language::Shell, "sleep 30 & echo $!; sleep 30");
    o.timeout_ms = 500;
    let t = std::time::Instant::now();
    let r = run(o).unwrap();
    assert!(r.timed_out);
    assert!(t.elapsed().as_secs() < 5);
    let child: i32 = r
        .stdout
        .trim()
        .parse()
        .unwrap_or_else(|_| panic!("no background pid in {:?}", r.stdout));
    // the background child is gone (the kill reached the whole group); allow the kernel a moment to reap it
    let alive = || unsafe { libc::kill(child, 0) == 0 };
    for _ in 0..40 {
        if !alive() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert!(!alive(), "background child {child} survived the timeout");
}

#[test]
fn no_runtime_gives_clear_error() {
    let f = fix();
    let mut o = opts(&f, Language::Typescript, "console.log(1)");
    o.env_path = Some("".into());
    let err = run(o).unwrap_err().to_string();
    assert!(err.contains("bun"), "{err}");
    assert_eq!(
        std::fs::read_dir(&f.tmp).unwrap().count(),
        0,
        "no temp file is left behind"
    );
}

#[test]
fn output_cap_stops_a_runaway_script() {
    let f = fix();
    let mut o = opts(&f, Language::Shell, "yes");
    o.max_output_bytes = 100_000;
    let r = run(o).unwrap();
    assert!(r.capped);
    assert!(r.stdout.ends_with("…[dừng: output vượt 50 MB]"));
}

#[test]
fn temp_script_file_is_removed() {
    let f = fix();
    run(opts(&f, Language::Shell, "true")).unwrap();
    assert_eq!(std::fs::read_dir(&f.tmp).unwrap().count(), 0);
    run(opts(&f, Language::Javascript, "1")).unwrap();
    assert_eq!(std::fs::read_dir(&f.tmp).unwrap().count(), 0);
}

#[test]
fn build_excerpt_is_exported_and_honors_intent_and_budget() {
    let text: Vec<String> = (0..200)
        .map(|i| {
            if i == 100 {
                "needle here".to_string()
            } else {
                format!("line {i}")
            }
        })
        .collect();
    let e = build_excerpt(&text.join("\n"), "needle", 400, None);
    assert!(e.contains("needle here"));
    assert!(e.len() <= 400);
}
