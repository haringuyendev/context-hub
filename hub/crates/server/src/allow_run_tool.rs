//! Pre-approves five read-style plugin tools (never hub_exec, hub_batch, hub_fetch, hub_purge) in the Claude Code user settings (src/allow-run-tool.ts).
use anyhow::Result;
use serde_json::{json, Value};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub const EXEC_TOOL: &str = "mcp__plugin_context-hub_context-hub__hub_exec";
const PREFIX: &str = "mcp__plugin_context-hub_context-hub__";
const LEGACY_PREFIX: &str = "mcp__plugin_medviet-context-hub_context-hub__";
pub const FIND_TOOL: &str = "mcp__plugin_context-hub_context-hub__hub_find_output";
const PREALLOWED_NAMES: [&str; 5] = [
    "hub_find_output",
    "hub_resume",
    "hub_stats",
    "hub_doctor",
    "hub_index",
];

pub fn preallowed_tools() -> Vec<String> {
    PREALLOWED_NAMES
        .iter()
        .map(|n| format!("{PREFIX}{n}"))
        .collect()
}

/// The same five as an init before 0.6.0 added them, under the plugin's old name medviet-context-hub; init removes exactly these.
pub fn legacy_preallowed_tools() -> Vec<String> {
    PREALLOWED_NAMES
        .iter()
        .map(|n| format!("{LEGACY_PREFIX}{n}"))
        .collect()
}

/// The Claude Code user settings file init edits: CLAUDE_SETTINGS_PATH, else settings.json in CLAUDE_CONFIG_DIR (the folder Claude Code
/// itself uses when set), else ~/.claude/settings.json. An empty variable counts as unset.
pub fn claude_settings_path(env: &dyn Fn(&str) -> Option<String>, home: &Path) -> PathBuf {
    let set = |k: &str| env(k).filter(|v| !v.is_empty());
    if let Some(p) = set("CLAUDE_SETTINGS_PATH") {
        return PathBuf::from(p);
    }
    if let Some(d) = set("CLAUDE_CONFIG_DIR") {
        return Path::new(&d).join("settings.json");
    }
    home.join(".claude").join("settings.json")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Allowed {
    Added,
    Present,
    /// The file exists but is not JSON or has a `permissions`/`allow` of the wrong type: it is left as is (a warning went to stderr).
    Skipped,
}

fn skip(why: String) -> Result<Allowed> {
    eprintln!("{why}");
    Ok(Allowed::Skipped)
}

/// Adds the five tools to `permissions.allow` and drops the old-name five from it; any other entry stays. Backs the old file up once as
/// `<file>.bak-ctxhub`; never rewrites a file it cannot parse.
pub fn allow_run_tool(settings_path: &Path) -> Result<Allowed> {
    let shown = settings_path.display();
    let exists = settings_path.exists();
    let mut settings = json!({});
    if exists {
        match std::fs::read_to_string(settings_path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
            Some(v) if v.is_object() => settings = v,
            _ => return skip(format!("cảnh báo: {shown} không phải JSON hợp lệ, giữ nguyên và không thêm quyền cho các tool hub")),
        }
    }
    let wrong_type = format!("cảnh báo: \"permissions\" trong {shown} có kiểu không đúng, giữ nguyên và không thêm quyền cho các tool hub");
    let permissions = match settings.get("permissions") {
        None | Some(Value::Null) => json!({}),
        Some(p) => p.clone(),
    };
    let Some(perm_map) = permissions.as_object() else {
        return skip(wrong_type);
    };
    let allow: Vec<Value> = match perm_map.get("allow") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(a)) => a.clone(),
        Some(_) => return skip(wrong_type),
    };
    let legacy = legacy_preallowed_tools();
    // the old-name five go; any other entry, even an old-name hub_run, stays
    let mut kept: Vec<Value> = allow
        .iter()
        .filter(|t| !t.as_str().is_some_and(|s| legacy.iter().any(|l| l == s)))
        .cloned()
        .collect();
    let missing: Vec<Value> = preallowed_tools()
        .into_iter()
        .map(Value::String)
        .filter(|t| !kept.contains(t))
        .collect();
    if missing.is_empty() && kept.len() == allow.len() {
        return Ok(Allowed::Present);
    }
    kept.extend(missing);
    let mut next = perm_map.clone();
    next.insert("allow".into(), Value::Array(kept));
    settings["permissions"] = Value::Object(next);
    let backup = PathBuf::from(format!("{shown}.bak-ctxhub"));
    if exists && !backup.exists() {
        std::fs::copy(settings_path, &backup)?;
    }
    if let Some(dir) = settings_path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = PathBuf::from(format!("{shown}.tmp-ctxhub"));
    // the new file never gets a wider mode than the old one: created with it, and set exactly before the rename
    let old_mode = if exists {
        Some(std::fs::metadata(settings_path)?.permissions().mode() & 0o7777)
    } else {
        None
    };
    let mut open = std::fs::OpenOptions::new();
    open.write(true).create(true).truncate(true);
    if let Some(m) = old_mode {
        open.mode(m);
    }
    let mut out = open.open(&tmp)?;
    if let Some(m) = old_mode {
        out.set_permissions(std::fs::Permissions::from_mode(m))?;
    }
    out.write_all((serde_json::to_string_pretty(&settings)? + "\n").as_bytes())?;
    drop(out);
    std::fs::rename(&tmp, settings_path)?;
    Ok(Allowed::Added)
}
