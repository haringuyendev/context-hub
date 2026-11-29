//! plugin/core/sandbox-config.ts: the on/off switch of the output sandbox. A pure decision: it reads the environment and a few small JSON
//! files and writes nothing.
use crate::repo::root_of_dir;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const RAW_PREFIX: &str = "CTXHUB_RAW=1 ";

/// True when the command opts out of the sandbox: the prefix counts only at the very start.
pub fn is_raw(command: &str) -> bool {
    command.starts_with(RAW_PREFIX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    On,
    Off,
}

fn read_json(file: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

/// True when the settings file enables a plugin named `context-mode@...`.
pub fn context_mode_on(file: &Path) -> bool {
    let Some(Value::Object(plugins)) =
        read_json(file).and_then(|v| v.get("enabledPlugins").cloned())
    else {
        return false;
    };
    plugins
        .iter()
        .any(|(key, value)| key.starts_with("context-mode@") && *value == Value::Bool(true))
}

/// Order: env 0 -> off; env force -> on; ctxhub.json sandbox:false -> off; context-mode enabled -> off; else on.
pub fn sandbox_mode(cwd: &Path, env: &HashMap<String, String>, home: &Path) -> Mode {
    match env.get("CTXHUB_SANDBOX").map(String::as_str) {
        Some("0") => return Mode::Off,
        Some("force") => return Mode::On,
        _ => {}
    }
    let root = root_of_dir(cwd);
    if root
        .as_ref()
        .and_then(|r| read_json(&r.join("ctxhub.json")))
        .is_some_and(|v| v.get("sandbox") == Some(&Value::Bool(false)))
    {
        return Mode::Off;
    }
    // user files as the Bash rules read them: CLAUDE_SETTINGS_PATH, $CLAUDE_CONFIG_DIR/settings.json, ~/.claude/settings.json
    let mut files = ctxhub_core::config::claude_user_settings_files(&|k| env.get(k).cloned(), home);
    if let Some(root) = &root {
        files.push(root.join(".claude").join("settings.json"));
        files.push(root.join(".claude").join("settings.local.json"));
    }
    if files.iter().any(|f| context_mode_on(f)) {
        Mode::Off
    } else {
        Mode::On
    }
}

/// The user's home directory (`HOME`).
pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// `sandbox_mode` for the running process: its environment and its home.
pub fn current_mode(cwd: &Path) -> Mode {
    // every variable sandbox_mode reads: the switch itself and where the user settings live
    let env: HashMap<String, String> = [
        "CTXHUB_SANDBOX",
        "CLAUDE_CONFIG_DIR",
        "CLAUDE_SETTINGS_PATH",
    ]
    .iter()
    .filter_map(|k| std::env::var(k).ok().map(|v| (k.to_string(), v)))
    .collect();
    sandbox_mode(cwd, &env, &home_dir())
}
