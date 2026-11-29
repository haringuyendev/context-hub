//! Review finding (Security 1): the Bash deny/ask rules come from every Claude Code user settings file, the one `admin init` writes
//! (CLAUDE_SETTINGS_PATH, else $CLAUDE_CONFIG_DIR/settings.json) as well as ~/.claude/settings.json, for hub_exec and the PreToolUse sandbox.
use ctxhub_plugin::adapters::adapter;
use ctxhub_plugin::events::sandbox::on_tool_pre;
use ctxhub_plugin::tools::exec::check_shell;
use ctxhub_plugin::tools::ToolCtx;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The cases set HOME, CLAUDE_CONFIG_DIR, CLAUDE_SETTINGS_PATH, CTXHUB_SANDBOX and CTXHUB_CONFIG_DIR: they take turns.
static ENV: Mutex<()> = Mutex::new(());
const KEYS: [&str; 5] = [
    "HOME",
    "CLAUDE_CONFIG_DIR",
    "CLAUDE_SETTINGS_PATH",
    "CTXHUB_SANDBOX",
    "CTXHUB_CONFIG_DIR",
];

struct Env {
    _lock: std::sync::MutexGuard<'static, ()>,
    saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
    base: tempfile::TempDir,
}

impl Env {
    fn new() -> Env {
        let lock = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let saved = KEYS.iter().map(|k| (*k, std::env::var_os(k))).collect();
        let base = tempfile::Builder::new()
            .prefix("ctxhub-settings-")
            .tempdir()
            .unwrap();
        for d in ["home/.claude", "ccd", "repo/.git", "cfg"] {
            std::fs::create_dir_all(base.path().join(d)).unwrap();
        }
        std::env::set_var("HOME", base.path().join("home"));
        std::env::set_var("CLAUDE_CONFIG_DIR", base.path().join("ccd"));
        std::env::remove_var("CLAUDE_SETTINGS_PATH");
        std::env::set_var("CTXHUB_SANDBOX", "force");
        std::env::set_var("CTXHUB_CONFIG_DIR", base.path().join("cfg")); // the usage report must not reach a real hub
        Env {
            _lock: lock,
            saved,
            base,
        }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.base.path().join(rel)
    }

    fn repo(&self) -> PathBuf {
        std::fs::canonicalize(self.path("repo")).unwrap()
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        for (k, v) in &self.saved {
            match v {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
    }
}

fn rules(file: &Path, permissions: Value) {
    std::fs::write(file, json!({ "permissions": permissions }).to_string()).unwrap();
}

fn shell(e: &Env, code: &str) -> Option<String> {
    let get = || None;
    let repo = e.repo();
    check_shell(code, &ToolCtx::new(&repo, &repo, "s", &get))
}

fn pre(e: &Env, command: &str) -> Option<String> {
    let input = json!({"session_id": "s", "cwd": e.repo().to_string_lossy(), "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": command}});
    on_tool_pre(adapter("claude-code").unwrap(), &input)
}

#[test]
fn a_deny_rule_only_in_claude_config_dir_makes_hub_exec_refuse_and_the_sandbox_leave_the_command_to_claude_code(
) {
    let e = Env::new();
    rules(
        &e.path("ccd/settings.json"),
        json!({"deny": ["Bash(bun test:*)"]}),
    );
    let refusal = shell(&e, "bun test").expect("hub_exec refuses a command under a deny rule");
    assert!(refusal.contains("từ chối"), "{refusal}");
    assert_eq!(
        pre(&e, "bun test"),
        None,
        "under the rule: left to Claude Code, not redirected to hub_exec"
    );
    let other: Value = serde_json::from_str(
        &pre(&e, "bunx tsc --noEmit").expect("a build with no rule is redirected"),
    )
    .unwrap();
    assert_eq!(other["hookSpecificOutput"]["permissionDecision"], "deny");
}

#[test]
fn claude_settings_path_is_read_and_home_settings_still_count_when_claude_config_dir_is_set() {
    let e = Env::new();
    std::env::set_var("CLAUDE_SETTINGS_PATH", e.path("custom.json"));
    rules(&e.path("custom.json"), json!({"ask": ["Bash(make:*)"]}));
    rules(
        &e.path("home/.claude/settings.json"),
        json!({"deny": ["Bash(git push:*)"]}),
    );
    let ask = shell(&e, "make all").expect("an ask rule in CLAUDE_SETTINGS_PATH applies");
    assert!(ask.contains("xác nhận"), "{ask}");
    let deny = shell(&e, "git push").expect("~/.claude/settings.json still applies");
    assert!(deny.contains("từ chối"), "{deny}");
    assert_eq!(shell(&e, "echo hi"), None);
}
