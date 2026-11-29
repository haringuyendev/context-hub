//! Port of tests/plugin-sandbox-policy.test.ts
use ctxhub_plugin::sandbox_policy::{
    decide, Denial, Kind, SandboxConfig, ToolEvent, EXEC_TOOL, FIND_TOOL, READ_BLOCK_BYTES,
};
use serde_json::{json, Value};
use std::path::PathBuf;

struct Fixture {
    _dir: tempfile::TempDir,
    cwd: PathBuf,
    cfg_home: PathBuf,
    big_log: String,
    small_file: String,
    big_ts: String,
    big_png: String,
    big_binary: String,
}

fn fixture() -> Fixture {
    // the user settings come from the test home only, not from the profile of whoever runs the tests; no case here sets these
    std::env::remove_var("CLAUDE_CONFIG_DIR");
    std::env::remove_var("CLAUDE_SETTINGS_PATH");
    let dir = tempfile::Builder::new()
        .prefix("ctxhub-policy-")
        .tempdir()
        .unwrap();
    let cwd = dir.path().to_path_buf();
    let cfg_home = cwd.join("home"); // never the real ~/.claude/settings.json
    let text = "line of log text\n".repeat(1200);
    let w = |name: &str, bytes: &[u8]| {
        let p = cwd.join(name);
        std::fs::write(&p, bytes).unwrap();
        p.to_string_lossy().into_owned()
    };
    let big_log = w("big.log", text.as_bytes());
    let small_file = w("small.txt", b"tiny\n");
    let big_ts = w("big.ts", text.as_bytes());
    let big_png = w("big.png", text.as_bytes());
    let mut bin = b"ab\0cd".to_vec();
    bin.extend(vec![65u8; 20000]);
    let big_binary = w("big.dat", &bin);
    Fixture {
        _dir: dir,
        cwd,
        cfg_home,
        big_log,
        small_file,
        big_ts,
        big_png,
        big_binary,
    }
}

fn decide_pre(f: &Fixture, tool: &str, input: Value) -> Option<Denial> {
    let cfg = SandboxConfig {
        home: f.cfg_home.clone(),
        adapter: None,
    };
    decide(
        &ToolEvent {
            tool: tool.to_string(),
            input,
            cwd: f.cwd.to_string_lossy().into_owned(),
        },
        &cfg,
    )
}

fn kind_name(d: &Option<Denial>) -> Option<&'static str> {
    d.as_ref().map(|d| match d.kind {
        Kind::Http => "http",
        Kind::Build => "build",
        Kind::Read => "read",
        Kind::Dump => "dump",
    })
}

#[test]
fn constants() {
    assert_eq!(READ_BLOCK_BYTES, 16_384);
    assert_eq!(EXEC_TOOL, "mcp__plugin_context-hub_context-hub__hub_exec");
    assert_eq!(
        FIND_TOOL,
        "mcp__plugin_context-hub_context-hub__hub_find_output"
    );
}

#[test]
fn fixtures_exceed_the_threshold() {
    let f = fixture();
    assert!(std::fs::metadata(&f.big_log).unwrap().len() > 16_384);
    assert!(std::fs::metadata(&f.small_file).unwrap().len() < 16_384);
}

#[test]
fn blocked_kinds() {
    let f = fixture();
    let blocked: Vec<(&str, Value, &str)> = vec![
        ("Bash", json!({"command": "bun test"}), "build"),
        ("Bash", json!({"command": "cd x && npm run build"}), "build"),
        ("Bash", json!({"command": "curl -s https://a.b"}), "http"),
        (
            "Bash",
            json!({"command": "bun -e 'await fetch(\"http://x\")'"}),
            "http",
        ),
        ("Read", json!({"file_path": f.big_log}), "read"),
        (
            "Bash",
            json!({"command": format!("cat {}", f.big_log)}),
            "dump",
        ),
        (
            "Bash",
            json!({"command": format!("tail {}", f.big_log)}),
            "dump",
        ),
        ("Bash", json!({"command": "cat big.log"}), "dump"),
        ("Read", json!({"file_path": "big.log"}), "read"),
    ];
    for (t, i, k) in blocked {
        let got = kind_name(&decide_pre(&f, t, i.clone()));
        assert_eq!((t, &i, got), (t, &i, Some(k)));
    }
}

#[test]
fn allowed_runs() {
    let f = fixture();
    let allowed: Vec<(&str, Value)> = vec![
        ("Bash", json!({"command": "bun test 2>&1 | tail -20"})),
        (
            "Bash",
            json!({"command": format!("cat {} | grep ERR", f.big_log)}),
        ),
        (
            "Bash",
            json!({"command": format!("head -n 50 {}", f.big_log)}),
        ),
        ("Bash", json!({"command": "CTXHUB_RAW=1 bun test"})),
        ("Bash", json!({"command": format!("cat {}", f.small_file)})),
        ("Bash", json!({"command": "echo 'bun test'"})),
        ("Bash", json!({"command": "git status"})),
        (
            "Read",
            json!({"file_path": f.big_log, "offset": 1, "limit": 50}),
        ),
        ("Read", json!({"file_path": f.big_ts})),
        ("Read", json!({"file_path": f.big_png})),
        ("Read", json!({"file_path": f.big_binary})),
        ("Read", json!({"file_path": "/nope"})),
        ("Bash", json!({"command": "cat <<EOF\nbun test\nEOF"})),
        ("Bash", json!({"command": "bun test > out.txt"})),
        ("Bash", json!({"command": "echo 'unclosed && bun test"})),
        ("Edit", json!({})),
    ];
    for (t, i) in allowed {
        let got = decide_pre(&f, t, i.clone());
        assert!(got.is_none(), "{t} {i}: {got:?}");
    }
}

#[test]
fn reason_names_the_full_hub_exec_call_and_the_raw_prefix() {
    let f = fixture();
    let r = decide_pre(&f, "Bash", json!({"command": "bun test"})).unwrap();
    assert!(r.reason.contains(&format!(
        "{EXEC_TOOL}({{\"language\":\"shell\",\"code\":\"bun test\""
    )));
    assert!(r.reason.contains("CTXHUB_RAW=1"));
    assert!(r.reason.len() <= 600);
}

#[test]
fn webfetch_is_never_blocked_claude_code_already_returns_a_model_processed_answer_not_the_raw_page()
{
    let f = fixture();
    for url in [
        "https://a.b",
        "https://code.claude.com/docs/en/statusline",
        "http://127.0.0.1:7777/",
    ] {
        assert!(
            decide_pre(&f, "WebFetch", json!({"url": url})).is_none(),
            "{url}"
        );
    }
}

#[test]
fn read_reason_carries_a_shell_cat_of_the_path() {
    let f = fixture();
    let r = decide_pre(&f, "Read", json!({"file_path": f.big_log})).unwrap();
    assert!(
        r.reason.contains(&format!(
            "{EXEC_TOOL}({{\"language\":\"shell\",\"code\":\"cat {}\"",
            f.big_log
        )),
        "{}",
        r.reason
    );
}

#[test]
fn fix_round_1_replacement_carries_the_whole_original_command() {
    let f = fixture();
    let r = decide_pre(&f, "Bash", json!({"command": "cd x && npm run build"})).unwrap();
    assert!(r.reason.contains("\"code\":\"cd x && npm run build\""));
}

#[test]
fn fix_round_1_informational_flags_let_build_tools_run() {
    let f = fixture();
    for command in [
        "tsc --version",
        "bun test --help",
        "mvn -v",
        "gradle --version",
    ] {
        assert!(
            decide_pre(&f, "Bash", json!({"command": command})).is_none(),
            "{command}"
        );
    }
    assert_eq!(
        kind_name(&decide_pre(&f, "Bash", json!({"command": "bun test"}))),
        Some("build")
    );
}

#[test]
fn reason_carries_the_hooks_cwd_in_the_replacement_call_and_stays_within_600_bytes() {
    let f = fixture();
    for (tool, input) in [
        ("Bash", json!({"command": "bun test"})),
        ("Read", json!({"file_path": f.big_log})),
    ] {
        let r = decide_pre(&f, tool, input).unwrap();
        let cwd = serde_json::to_string(&f.cwd.to_string_lossy()).unwrap();
        assert!(r.reason.contains(&format!("\"cwd\":{cwd}")), "{}", r.reason);
        assert!(r.reason.len() <= 600);
    }
}
