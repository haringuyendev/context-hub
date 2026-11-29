//! A hub that runs on this machine: first-time setup (`init`) and the access files the plugin reads (src/local.ts). Backup and restore of the
//! data directory live in `ctxhub_store::backup`; `restore` here adds the access files.
use anyhow::Result;
use ctxhub_store::auth::{create_user, Role};
use ctxhub_store::backup::{self, resolve, Restored};
use ctxhub_store::Store;
use rusqlite::OptionalExtension;
use serde::Serialize;
use serde_json::Value;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub use crate::allow_run_tool::allow_run_tool as update_permissions;

const DEFAULT_PORT: u16 = 7777;
const DB_FILE: &str = "hub.sqlite";

/// What the plugin reads from `<config dir>/config.json`.
#[derive(Debug, Serialize)]
pub struct HubConfig {
    pub server_url: String,
    pub mode: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_dir: Option<String>,
    pub install_dir: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetch_allow: Option<Vec<Value>>,
}

pub struct InitOptions<'a> {
    pub data_dir: &'a Path,
    /// Where `config.json` and `token` go (`CTXHUB_CONFIG_DIR` for the command line).
    pub config_dir: &'a Path,
    pub owner: &'a str,
    pub port: Option<u16>,
    pub install_dir: &'a Path,
}

#[derive(Debug)]
pub struct InitReport {
    pub token: String,
}

/// `init` on a data dir that already has a user: the hub and its token are left as they are.
#[derive(Debug)]
pub struct AlreadyInitialized(pub String);

impl std::fmt::Display for AlreadyInitialized {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for AlreadyInitialized {}

/// Writes `config.json` and the 0600 `token` file into the config dir; a `fetch_allow` array already in `config.json` is kept.
fn save_local_access(
    config_dir: &Path,
    data_dir: &Path,
    port: Option<u16>,
    install_dir: &Path,
    token: &str,
) -> Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(config_dir)?;
    std::fs::set_permissions(config_dir, std::fs::Permissions::from_mode(0o700))?;
    let fetch_allow = std::fs::read_to_string(config_dir.join("config.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|old| match old.get("fetch_allow") {
            Some(Value::Array(a)) => Some(a.clone()),
            _ => None,
        });
    let config = HubConfig {
        server_url: format!("http://127.0.0.1:{}", port.unwrap_or(DEFAULT_PORT)),
        mode: "local",
        data_dir: Some(data_dir.to_string_lossy().into_owned()),
        install_dir: install_dir.to_string_lossy().into_owned(),
        fetch_allow,
    };
    std::fs::write(
        config_dir.join("config.json"),
        serde_json::to_string_pretty(&config)? + "\n",
    )?;
    let token_file = config_dir.join("token");
    // 0600 on the open file before the token goes in, so an existing 0644 file is never readable with the new content
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&token_file)?;
    out.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    std::io::Write::write_all(&mut out, format!("{token}\n").as_bytes())?;
    Ok(())
}

/// First-time setup of a hub that runs on this machine: db, an admin for the owner, `config.json` and `token`.
pub fn init(opts: &InitOptions) -> Result<InitReport> {
    let data = resolve(opts.data_dir);
    let token = {
        let store = Store::open(&data.join(DB_FILE))?;
        if store.read(|c| {
            Ok(c.query_row("SELECT 1 FROM users LIMIT 1", [], |_| Ok(()))
                .optional()?
                .is_some())
        })? {
            return Err(AlreadyInitialized(format!(
                "hub trong {} đã khởi tạo (đã có user)",
                data.display()
            ))
            .into());
        }
        create_user(&store, opts.owner, Role::Admin)?
    };
    save_local_access(opts.config_dir, &data, opts.port, opts.install_dir, &token)?;
    Ok(InitReport { token })
}

pub struct RestoreOptions<'a> {
    pub data_dir: &'a Path,
    pub config_dir: &'a Path,
    pub owner: Option<&'a str>,
    pub port: Option<u16>,
    pub install_dir: &'a Path,
}

/// Brings a hub back from a backup file into an empty (or missing) directory; the owner gets a new token, written to the config dir.
pub fn restore(file: &Path, opts: &RestoreOptions) -> Result<Restored> {
    let restored = backup::restore(file, opts.data_dir, opts.owner)?;
    save_local_access(
        opts.config_dir,
        &resolve(opts.data_dir),
        opts.port,
        opts.install_dir,
        &restored.token,
    )?;
    Ok(restored)
}

pub fn token_file(config_dir: &Path) -> PathBuf {
    config_dir.join("token")
}
