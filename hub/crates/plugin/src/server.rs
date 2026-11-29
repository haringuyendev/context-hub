//! Starts the hub on this machine when a session hook finds it down (plugin/core/server.ts). One process starts it: the callers line up on
//! an exclusive lock on `<config dir>/server.lock`, and the one holding it spawns `ctxhub serve` (own process group, so it outlives the hook)
//! and waits for `/health`. A caller that gets the lock after another has started the server finds it up and starts nothing.
use crate::config::{HubConfig, Mode};
use anyhow::{Context, Result};
use ctxhub_core::config::config_dir;
use serde_json::Value;
use std::fs::{File, OpenOptions, TryLockError};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long `/health` is waited for after the spawn, and how long a caller waits for the lock.
const WAIT: Duration = Duration::from_millis(3000);
const PROBE: Duration = Duration::from_millis(400);
const POLL: Duration = Duration::from_millis(40);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnsureOutcome {
    /// The hub answered `/health` already (or another caller started it while this one waited for the lock).
    Running,
    /// This call started it.
    Started { pid: u32 },
    /// Nothing is serving and this call did not manage to start it; the text says why.
    Failed(String),
}

fn is_up(server_url: &str) -> bool {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(PROBE))
        .http_status_as_error(false)
        .max_idle_connections(0)
        .proxy(None)
        .build()
        .into();
    let Ok(mut res) = agent
        .get(format!("{}/health", server_url.trim_end_matches('/')))
        .call()
    else {
        return false;
    };
    res.status().is_success()
        && res
            .body_mut()
            .read_to_string()
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .is_some_and(|v| v["ok"] == true)
}

/// The port of a local `server_url`; None when the address is not this machine or has no usable port.
fn local_port(server_url: &str) -> Option<u16> {
    let (scheme, rest) = server_url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let (host, port) = match authority.strip_prefix('[') {
        Some(v6) => {
            let (h, tail) = v6.split_once(']')?;
            (format!("[{h}]"), tail.strip_prefix(':'))
        }
        None => match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), Some(p)),
            None => (authority.to_string(), None),
        },
    };
    if !matches!(
        host.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "[::1]"
    ) {
        return None;
    }
    let port: u16 = match port.filter(|p| !p.is_empty()) {
        Some(p) => p.parse().ok()?,
        None if scheme == "https" => 443,
        None => 80,
    };
    (port > 0).then_some(port)
}

/// Takes the exclusive lock on `server.lock`, trying until `deadline`; None when another process kept it that long.
fn take_lock(deadline: Instant) -> Result<Option<File>> {
    let dir = config_dir();
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .with_context(|| format!("create {}", dir.display()))?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(dir.join("server.lock"))
        .context("open server.lock")?;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => std::thread::sleep(POLL),
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(e)) => return Err(e).context("lock server.lock"),
        }
    }
}

/// Spawns `<bin> serve` on 127.0.0.1:`port` over `data_dir` in its own process group, then waits for `/health`.
fn start(cfg: &HubConfig, data_dir: &str, port: u16, bin: &Path) -> EnsureOutcome {
    let mut cmd = Command::new(bin);
    cmd.arg("serve")
        .env("CTXHUB_DATA", data_dir)
        .env("PORT", port.to_string())
        .env("HOST", "127.0.0.1")
        .env_remove("CTXHUB_TOKEN");
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return EnsureOutcome::Failed(format!("cannot start {}: {e}", bin.display())),
    };
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        std::thread::sleep(POLL);
        if is_up(&cfg.server_url) {
            let pid = child.id();
            std::thread::spawn(move || drop(child.wait())); // reaped when it ends, so a long-lived caller (the bridge) leaves no zombie
            return EnsureOutcome::Started { pid };
        }
        if let Ok(Some(status)) = child.try_wait() {
            return EnsureOutcome::Failed(format!("the server exited at start ({status})"));
            // e.g. the port is held by something else
        }
    }
    EnsureOutcome::Failed(format!(
        "no answer from {}/health within {} ms",
        cfg.server_url.trim_end_matches('/'),
        WAIT.as_millis()
    ))
}

/// Makes sure the hub of `cfg` answers. In local mode a hub that is down is started with `<bin> serve`; in remote mode, for an address that
/// is not this machine, or with no data dir, nothing is ever started.
pub fn ensure_server(cfg: &HubConfig, bin: &Path) -> Result<EnsureOutcome> {
    if is_up(&cfg.server_url) {
        return Ok(EnsureOutcome::Running);
    }
    if cfg.mode != Mode::Local {
        return Ok(EnsureOutcome::Failed("remote hub: not started".into()));
    }
    let Some(data_dir) = cfg.data_dir.as_deref().filter(|d| !d.is_empty()) else {
        return Ok(EnsureOutcome::Failed("config has no data_dir".into()));
    };
    let Some(port) = local_port(&cfg.server_url) else {
        return Ok(EnsureOutcome::Failed(format!(
            "{} is not an address of this machine",
            cfg.server_url
        )));
    };

    let Some(_lock) = take_lock(Instant::now() + WAIT)? else {
        return Ok(if is_up(&cfg.server_url) {
            EnsureOutcome::Running
        } else {
            EnsureOutcome::Failed("another process is starting the server".into())
        });
    };
    if is_up(&cfg.server_url) {
        return Ok(EnsureOutcome::Running); // started by whoever held the lock before
    }
    Ok(start(cfg, data_dir, port, bin))
}
