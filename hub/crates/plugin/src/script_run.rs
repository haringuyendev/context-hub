//! plugin/core/script-run.ts: runs a hub_exec script (shell, javascript, typescript) in its own process group, stdout and stderr merged,
//! killed as a group on timeout or when the output passes its cap. javascript and typescript still run under bun (node as the fallback for
//! javascript) with the `hub` object preloaded from assets/sdk-prelude.js, which talks to a loopback SDK server this call starts.
use crate::sdk_server;
use anyhow::{anyhow, Context, Result};
use ctxhub_core::config::config_dir;
use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

pub const SCRIPT_TIMEOUT_MS: u64 = 120_000;
pub const SCRIPT_TIMEOUT_MAX_MS: u64 = 600_000;
pub const SCRIPT_MAX_OUTPUT: u64 = 50 * 1024 * 1024;
pub const CAP_MARKER: &str = "\n…[dừng: output vượt 50 MB]";

const STREAM_GRACE: Duration = Duration::from_millis(200);
const PRELUDE: &str = include_str!("../assets/sdk-prelude.js");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Shell,
    Javascript,
    Typescript,
}

impl Language {
    pub fn parse(s: &str) -> Option<Language> {
        match s {
            "shell" => Some(Language::Shell),
            "javascript" => Some(Language::Javascript),
            "typescript" => Some(Language::Typescript),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Language::Shell => "shell",
            Language::Javascript => "javascript",
            Language::Typescript => "typescript",
        }
    }

    fn ext(self) -> &'static str {
        match self {
            Language::Shell => "sh",
            Language::Javascript => "js",
            Language::Typescript => "ts",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScriptOpts {
    pub language: Language,
    pub code: String,
    pub cwd: PathBuf,
    /// Clamped to 1..=SCRIPT_TIMEOUT_MAX_MS.
    pub timeout_ms: u64,
    /// The project root a javascript/typescript script's `hub` object works in (CTXHUB_SDK_PROJECT).
    pub project_dir: PathBuf,
    /// Output bytes after which the group is killed (default SCRIPT_MAX_OUTPUT).
    pub max_output_bytes: u64,
    /// Where the temporary script file goes (default `<CTXHUB_CONFIG_DIR>/sandbox/tmp`).
    pub tmp_dir: Option<PathBuf>,
    /// Replaces PATH for looking up bun/node and for the script's own environment (default: inherit).
    pub env_path: Option<OsString>,
}

impl ScriptOpts {
    pub fn new(
        language: Language,
        code: impl Into<String>,
        cwd: impl Into<PathBuf>,
        timeout_ms: u64,
        project_dir: impl Into<PathBuf>,
    ) -> ScriptOpts {
        ScriptOpts {
            language,
            code: code.into(),
            cwd: cwd.into(),
            timeout_ms,
            project_dir: project_dir.into(),
            max_output_bytes: SCRIPT_MAX_OUTPUT,
            tmp_dir: None,
            env_path: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptResult {
    pub stdout: String,
    /// 124 after a timeout; 128 + n when a signal n ended it; None only when the status cannot be read.
    pub exit: Option<i32>,
    pub timed_out: bool,
    pub capped: bool,
}

pub struct ProcessResult {
    pub text: String,
    pub code: Option<i32>,
    pub timed_out: bool,
    pub capped: bool,
}

struct Shared {
    buf: Mutex<Vec<u8>>,
    closed: AtomicBool,
    capped: AtomicBool,
}

fn kill_group(pgid: i32) {
    // SAFETY: killpg only sends a signal; the group is the child's own (process_group(0))
    unsafe {
        libc::killpg(pgid, libc::SIGKILL);
    }
}

/// Runs `prog args` in its own process group, merging stdout and stderr in the order they arrive; kills the group on timeout or when the
/// output passes `max_bytes`. A background child that keeps the pipe open after the shell exits is read for a short grace period only.
pub fn run_process(
    prog: &Path,
    args: &[OsString],
    cwd: &Path,
    timeout: Duration,
    max_bytes: u64,
    envs: &[(String, String)],
    path: Option<&OsStr>,
) -> std::io::Result<ProcessResult> {
    let (mut reader, writer) = std::io::pipe()?;
    let mut cmd = Command::new(prog);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .process_group(0);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    if let Some(p) = path {
        cmd.env("PATH", p);
    }
    let mut child = cmd.spawn()?;
    drop(cmd); // our copies of the write end close here: EOF comes when the script's own processes let go
    let pgid = child.id() as i32;
    let shared = Arc::new(Shared {
        buf: Mutex::new(Vec::new()),
        closed: AtomicBool::new(false),
        capped: AtomicBool::new(false),
    });
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let sh = shared.clone();
    std::thread::spawn(move || {
        let mut chunk = vec![0u8; 64 * 1024];
        let mut total = 0u64;
        loop {
            let n = match reader.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            if sh.closed.load(Ordering::SeqCst) {
                break;
            }
            total += n as u64;
            if let Ok(mut b) = sh.buf.lock() {
                b.extend_from_slice(&chunk[..n]);
            }
            if total > max_bytes {
                sh.capped.store(true, Ordering::SeqCst);
                kill_group(pgid);
                break;
            }
        }
        let _ = done_tx.send(());
    });
    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if Instant::now() >= deadline {
            timed_out = true;
            kill_group(pgid);
            let _ = child.kill();
            break child.wait()?;
        }
        std::thread::sleep(Duration::from_millis(3));
    };
    let _ = done_rx.recv_timeout(STREAM_GRACE);
    shared.closed.store(true, Ordering::SeqCst);
    let mut text =
        String::from_utf8_lossy(&shared.buf.lock().map(|b| b.clone()).unwrap_or_default())
            .into_owned();
    let capped = shared.capped.load(Ordering::SeqCst);
    if capped {
        text.push_str(CAP_MARKER);
    }
    let code = if timed_out {
        Some(124)
    } else {
        status.code().or_else(|| status.signal().map(|s| 128 + s))
    };
    Ok(ProcessResult {
        text,
        code,
        timed_out,
        capped,
    })
}

fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// `name` on `path` (default: the PATH of this process); bun also in `~/.bun/bin` when PATH is inherited, where a hook-started tool may lack it.
fn find_exe(name: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    let own = std::env::var_os("PATH");
    let dirs = path.map(OsStr::to_os_string).or(own).unwrap_or_default();
    if let Some(found) = std::env::split_paths(&dirs)
        .filter(|d| !d.as_os_str().is_empty())
        .map(|d| d.join(name))
        .find(|c| is_executable(c))
    {
        return Some(found);
    }
    if name == "bun" && path.is_none() {
        let home = crate::sandbox_config::home_dir();
        let install = std::env::var_os("BUN_INSTALL").map(PathBuf::from);
        return install
            .into_iter()
            .chain(std::iter::once(home.join(".bun")))
            .map(|d| d.join("bin").join("bun"))
            .find(|c| is_executable(c));
    }
    None
}

fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

fn write_private(file: &Path, content: &str) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(file)?
        .write_all(content.as_bytes())
}

fn random_name() -> Result<String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|e| anyhow!("no random bytes: {e}"))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Runs the script. Errors: no runtime for the language (the message names bun), or the process could not start.
pub fn run(o: ScriptOpts) -> Result<ScriptResult> {
    let dir = o
        .tmp_dir
        .clone()
        .unwrap_or_else(|| config_dir().join("sandbox").join("tmp"));
    private_dir(&dir).with_context(|| "không tạo được thư mục tạm của script")?;
    let id = random_name()?;
    let script = dir.join(format!("{id}.{}", o.language.ext()));
    let prelude = dir.join(format!("{id}.prelude.mjs"));
    let path = o.env_path.as_deref();
    let timeout = Duration::from_millis(o.timeout_ms.clamp(1, SCRIPT_TIMEOUT_MAX_MS));

    // the runtime first: no file is written when there is nothing to run it
    let (prog, mut args): (PathBuf, Vec<OsString>) = match o.language {
        Language::Shell => (PathBuf::from("/bin/sh"), vec![]),
        Language::Typescript => (find_exe("bun", path).ok_or_else(|| anyhow!("không tìm thấy bun trong PATH, cần để chạy typescript; cài bun (https://bun.sh) hoặc dùng shell"))?, vec!["--preload".into(), prelude.clone().into()]),
        Language::Javascript => match find_exe("bun", path) {
            Some(b) => (b, vec!["--preload".into(), prelude.clone().into()]),
            None => (find_exe("node", path).ok_or_else(|| anyhow!("không tìm thấy bun hoặc node trong PATH, cần để chạy javascript; cài bun (https://bun.sh) hoặc dùng shell"))?, vec!["--import".into(), prelude.clone().into()]),
        },
    };
    args.push(script.clone().into());

    let result = (|| -> Result<ScriptResult> {
        write_private(&script, &o.code)?;
        let mut envs: Vec<(String, String)> = vec![];
        let _sdk = if o.language == Language::Shell {
            None
        } else {
            write_private(&prelude, PRELUDE)?;
            let handle = sdk_server::start_lazy(&o.project_dir, &o.cwd)?;
            envs.push(("CTXHUB_SDK_URL".into(), handle.url.clone()));
            envs.push(("CTXHUB_SDK_TOKEN".into(), handle.token.clone()));
            envs.push((
                "CTXHUB_SDK_PROJECT".into(),
                o.project_dir.to_string_lossy().into_owned(),
            ));
            Some(handle)
        };
        let r = run_process(
            &prog,
            &args,
            &o.cwd,
            timeout,
            o.max_output_bytes,
            &envs,
            path,
        )?;
        Ok(ScriptResult {
            stdout: r.text,
            exit: r.code,
            timed_out: r.timed_out,
            capped: r.capped,
        })
    })();
    let _ = std::fs::remove_file(&script);
    let _ = std::fs::remove_file(&prelude);
    result
}
