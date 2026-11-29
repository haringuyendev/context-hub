//! Port of tests/plugin-tool-exec.test.ts
//! The TS cases drive the MCP bridge (plugin/bin/mcp-bridge.ts, Task 26) and LOCAL_TOOLS; here the same inputs go to
//! `exec_tool` / `check_shell` directly, with the same assertions on the answer. The tool-list case reads the catalogue (`local_tools::TOOLS`).
#[path = "common/sdk.rs"]
mod sdk;

use ctxhub_plugin::output_store::Store;
use ctxhub_plugin::sandbox_policy::{decide, SandboxConfig, ToolEvent, EXEC_TOOL};
use ctxhub_plugin::tools::exec::{check_shell, exec_tool};
use ctxhub_plugin::tools::{ToolCtx, ToolResult, ToolStore};
use serde_json::{json, Value};
use std::path::PathBuf;

struct Fix {
    _env: sdk::EnvGuard,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
    cfg: PathBuf,
    work: PathBuf,
}

fn fix() -> Fix {
    let (c, w) = (
        tempfile::Builder::new()
            .prefix("ctxhub-cfg-")
            .tempdir()
            .unwrap(),
        tempfile::Builder::new()
            .prefix("ctxhub-work-")
            .tempdir()
            .unwrap(),
    );
    let (cfg, work) = (
        std::fs::canonicalize(c.path()).unwrap(),
        std::fs::canonicalize(w.path()).unwrap(),
    );
    std::fs::write(
        cfg.join("config.json"),
        json!({"server_url": "http://127.0.0.1:1", "mode": "remote", "install_dir": ""})
            .to_string(),
    )
    .unwrap();
    std::fs::create_dir_all(cfg.join("home").join(".claude")).unwrap();
    let env = sdk::EnvGuard::new(&cfg, &cfg.join("home"));
    Fix {
        _env: env,
        _dirs: (c, w),
        cfg,
        work,
    }
}

impl Fix {
    /// `call(b, "hub_exec", args)` of the TS tests: the tool's answer on a store in the config dir (None when it cannot be opened).
    fn call(&self, args: Value) -> ToolResult {
        let store = Store::open(&self.cfg.join("sandbox")).ok();
        let get = || store.as_ref().map(|s| s as &dyn ToolStore);
        exec_tool(&args, &ToolCtx::new(&self.work, &self.work, "s", &get))
    }

    fn call_json(&self, args: Value) -> Value {
        let r = self.call(args);
        assert!(!r.is_error, "{}", r.text);
        serde_json::from_str(&r.text).unwrap()
    }

    fn write_settings(&self, permissions: Value) {
        std::fs::create_dir_all(self.work.join(".claude")).unwrap();
        std::fs::write(
            self.work.join(".claude").join("settings.json"),
            json!({"permissions": permissions}).to_string(),
        )
        .unwrap();
    }
}

fn sh(code: &str) -> Value {
    json!({"language": "shell", "code": code})
}

#[test]
fn tools_list_has_hub_exec_not_hub_run_and_hub_exec_has_no_read_only_hint() {
    // tools/list of the bridge is the catalogue (local_tools::TOOLS) plus the hub's own tools
    let names: Vec<&str> = ctxhub_plugin::local_tools::TOOLS
        .iter()
        .map(|t| t.name)
        .collect();
    assert!(names.contains(&"hub_exec"));
    assert!(!names.contains(&"hub_run"));
    let def = ctxhub_plugin::local_tools::TOOLS
        .iter()
        .find(|t| t.name == "hub_exec")
        .unwrap();
    assert!(def
        .annotations
        .is_none_or(|a| serde_json::from_str::<Value>(a)
            .unwrap()
            .get("readOnlyHint")
            .is_none()));
}

#[test]
fn small_output_comes_back_whole() {
    let f = fix();
    let r = f.call_json(sh("echo hi"));
    assert_eq!(
        (
            r["exit_code"].clone(),
            r["stored"].clone(),
            r["excerpt"].clone()
        ),
        (json!(0), json!(false), json!("hi\n"))
    );
}

#[test]
fn large_output_is_stored_reply_4096_and_names_hub_find_output() {
    let f = fix();
    let t = f.call(json!({"language": "javascript", "code": "for (let i=0;i<50000;i++) console.log(i)", "intent": "49999"})).text;
    assert!(t.len() <= 4096);
    let r: Value = serde_json::from_str(&t).unwrap();
    assert!(r["excerpt"].as_str().unwrap().contains("49999"));
    assert_eq!(r["stored"], json!(true));
    assert!(t.contains("hub_find_output"));
    // hub_find_output itself is Task 25's: the stored output is reachable by id through the store it reads
    let store = Store::open(&f.cfg.join("sandbox")).unwrap();
    let found = store
        .search(
            "49999",
            &ctxhub_plugin::output_store::FindOpts {
                id: r["id"].as_str().map(String::from),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(found.hits.iter().any(|h| h.text.contains("49999")));
}

#[test]
fn typescript_runs_and_the_exit_code_is_reported() {
    let f = fix();
    let r = f.call_json(json!({"language": "typescript", "code": "const n: number = 3; console.log(n); process.exit(n);"}));
    assert_eq!(
        (r["exit_code"].clone(), r["excerpt"].clone()),
        (json!(3), json!("3\n"))
    );
}

#[test]
fn formerly_blocked_forms_now_run_the_prompt_is_the_guard() {
    let f = fix();
    for code in [
        "echo a | sort",
        "echo hi",
        "ls",
        "bun test --help >/dev/null; echo done",
    ] {
        assert_eq!(
            (code, f.call_json(sh(code))["exit_code"].clone()),
            (code, json!(0))
        );
    }
}

#[test]
fn deny_and_ask_rules_and_secret_files_are_refused_for_shell_with_the_spec_messages() {
    let f = fix();
    f.write_settings(json!({"deny": ["Bash(git push:*)"], "ask": ["Bash(git commit:*)"]}));
    for code in ["git push", "echo a && git push origin", "echo x; git push"] {
        let r = f.call(sh(code));
        assert_eq!(
            (code, r.is_error, r.text.as_str()),
            (
                code,
                true,
                "từ chối: lệnh bị cấm bởi luật Bash trong settings"
            )
        );
    }
    let ask = f.call(sh("git commit -m x"));
    assert!(ask.is_error);
    assert_eq!(
        ask.text,
        "lệnh cần anh xác nhận: chạy bằng Bash để Claude Code hỏi anh"
    );
    let secret = f.call(sh("cat .env"));
    assert!(secret.is_error);
    assert_eq!(secret.text, "từ chối: file chứa secret");
}

#[test]
fn javascript_is_not_checked_against_bash_rules_or_secrets() {
    let f = fix();
    f.write_settings(json!({"deny": ["Bash(git push:*)"]}));
    let r = f.call(json!({"language": "javascript", "code": "console.log('git push', '.env')"}));
    assert!(!r.is_error, "{}", r.text);
    assert!(serde_json::from_str::<Value>(&r.text).unwrap()["excerpt"]
        .as_str()
        .unwrap()
        .contains("git push"));
}

#[test]
fn cwd_outside_the_project_is_refused_a_nested_cwd_is_used() {
    let f = fix();
    let out = f.call(json!({"language": "shell", "code": "pwd", "cwd": std::env::temp_dir()}));
    assert!(out.is_error);
    assert!(
        out.text.contains("cwd phải nằm trong thư mục dự án"),
        "{}",
        out.text
    );
    std::fs::create_dir(f.work.join("sub")).unwrap();
    let inside = f.call_json(json!({"language": "shell", "code": "pwd", "cwd": "sub"}));
    assert_eq!(
        inside["excerpt"].as_str().unwrap().trim(),
        f.work.join("sub").to_str().unwrap()
    );
    let missing = f.call(json!({"language": "shell", "code": "pwd", "cwd": "nope"}));
    assert!(missing.is_error);
    assert!(missing.text.contains("cwd"));
}

#[test]
fn bad_arguments_are_errors_not_crashes() {
    let f = fix();
    for args in [
        json!({"code": "echo"}),
        json!({"language": "ruby", "code": "x"}),
        json!({"language": "shell"}),
        json!({"language": "shell", "code": ""}),
    ] {
        assert!(f.call(args.clone()).is_error, "{args}");
    }
    assert!(!f.call(sh("echo still works")).is_error);
}

#[test]
fn a_non_finite_timeout_ms_falls_back_to_the_default_and_the_command_runs() {
    let f = fix();
    let r = f.call_json(json!({"language": "shell", "code": "echo ok", "timeout_ms": "soon"}));
    assert_eq!(r["excerpt"], json!("ok\n"));
}

#[test]
fn a_non_string_intent_gets_a_normal_reply() {
    let f = fix();
    let r = f.call(json!({"language": "shell", "code": "echo ok", "intent": 5}));
    assert!(!r.is_error);
    assert_eq!(
        serde_json::from_str::<Value>(&r.text).unwrap()["excerpt"],
        json!("ok\n")
    );
    let big = f.call(json!({"language": "shell", "code": "seq 1 20000", "intent": 5}));
    assert!(!big.is_error);
    assert_eq!(
        serde_json::from_str::<Value>(&big.text).unwrap()["stored"],
        json!(true)
    );
}

#[test]
fn a_timeout_reports_exit_code_124() {
    let f = fix();
    assert_eq!(
        f.call_json(json!({"language": "shell", "code": "sleep 30", "timeout_ms": 300}))
            ["exit_code"],
        json!(124)
    );
}

#[test]
fn a_store_that_cannot_open_gives_is_error_not_a_crash() {
    let f = fix();
    std::fs::write(
        f.cfg.join("sandbox"),
        "a file where the store directory should be",
    )
    .unwrap();
    assert!(f.call(sh("echo hi")).is_error); // the store does not open: no store in the ctx
    std::fs::remove_file(f.cfg.join("sandbox")).unwrap();
    assert!(!f.call(sh("echo hi")).is_error); // and the next call is fine (the bridge staying up is Task 26's)
}

mod check_shell_cases {
    use super::*;

    #[test]
    fn returns_null_for_an_allowed_command_and_the_refusal_text_otherwise() {
        let f = fix();
        f.write_settings(json!({"deny": ["Bash(rm:*)"]}));
        let get = || None;
        let ctx = ToolCtx::new(&f.work, &f.work, "s", &get);
        assert_eq!(check_shell("echo hi", &ctx), None);
        assert!(check_shell("rm -rf x", &ctx).unwrap().contains("từ chối"));
        assert!(check_shell("cat server.pem", &ctx)
            .unwrap()
            .contains("secret"));
    }
}

mod hook_replacement {
    use super::*;

    #[test]
    fn hook_deny_names_hub_exec_with_the_hook_cwd() {
        let f = fix();
        let cfg = SandboxConfig {
            home: f.cfg.join("home"),
            adapter: None,
        };
        let ev = ToolEvent {
            tool: "Bash".into(),
            input: json!({"command": "bun test"}),
            cwd: f.work.to_string_lossy().into_owned(),
        };
        let d = decide(&ev, &cfg).unwrap();
        assert!(
            d.reason.contains(&format!(
                "{EXEC_TOOL}({{\"language\":\"shell\",\"code\":\"bun test\",\"cwd\":\"{}\"",
                f.work.display()
            )),
            "{}",
            d.reason
        );
        assert!(d.reason.len() <= 600);
        assert_eq!(EXEC_TOOL, "mcp__plugin_context-hub_context-hub__hub_exec");
    }
}
