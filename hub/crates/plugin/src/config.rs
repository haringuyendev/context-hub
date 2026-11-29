//! What the plugin reads from the config dir (plugin/core/config.ts): `config.json` and the token. The Rust `init` (ctxhub_server::local)
//! writes the same file; tests/config.rs pins the two together.
use ctxhub_core::config::{config_dir, normalize_fetch_allow};
use serde_json::Value;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Local,
    Remote,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubConfig {
    pub server_url: String,
    pub mode: Mode,
    pub data_dir: Option<String>,
    /// The folder of the running `ctxhub` binary; empty when the file has none.
    pub install_dir: String,
    pub fetch_allow: Option<Vec<String>>,
}

/// `config.json` of `dir`; None when it is missing, unreadable, not an object or has no `server_url`.
pub fn read_config_in(dir: &Path) -> Option<HubConfig> {
    let raw: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("config.json")).ok()?).ok()?;
    let o = raw.as_object()?;
    let server_url = o
        .get("server_url")?
        .as_str()
        .filter(|s| !s.is_empty())?
        .to_string();
    Some(HubConfig {
        server_url,
        mode: if o.get("mode").and_then(Value::as_str) == Some("remote") {
            Mode::Remote
        } else {
            Mode::Local
        },
        data_dir: o.get("data_dir").and_then(Value::as_str).map(String::from),
        install_dir: o
            .get("install_dir")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        fetch_allow: o
            .get("fetch_allow")
            .and_then(Value::as_array)
            .map(|a| normalize_fetch_allow(a)),
    })
}

/// `config.json` of `CTXHUB_CONFIG_DIR` (default `~/.config/ctxhub`).
pub fn read_config() -> Option<HubConfig> {
    read_config_in(&config_dir())
}

/// `CTXHUB_TOKEN` (trimmed, non-empty), else the `token` file of `dir`.
pub fn read_token_in(dir: &Path, env_token: Option<&str>) -> Option<String> {
    if let Some(t) = env_token.map(str::trim).filter(|t| !t.is_empty()) {
        return Some(t.to_string());
    }
    Some(
        std::fs::read_to_string(dir.join("token"))
            .ok()?
            .trim()
            .to_string(),
    )
    .filter(|t| !t.is_empty())
}

pub fn read_token() -> Option<String> {
    read_token_in(&config_dir(), std::env::var("CTXHUB_TOKEN").ok().as_deref())
}
