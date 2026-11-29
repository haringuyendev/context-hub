//! Shared by the CLI tests: a real hub (server::serve_on on a free port, in-memory store), the cargo-built `ctxhub` binary and git helpers.
#![allow(dead_code)]

use ctxhub_server::{serve_on, AppState};
use ctxhub_store::auth::{create_user, Role};
use ctxhub_store::repos::{list_repos, RepoConfig};
use ctxhub_store::Store;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, OnceLock};
use tempfile::TempDir;

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures")
}

/// Temp folders that live as long as the test.
#[derive(Default)]
pub struct Tmp(Vec<TempDir>);

impl Tmp {
    pub fn dir(&mut self) -> PathBuf {
        let d = tempfile::Builder::new()
            .prefix("ctxhub-")
            .tempdir()
            .unwrap();
        let path = d.path().to_path_buf();
        self.0.push(d);
        path
    }
}

pub struct Out {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
}

impl Out {
    pub fn both(&self) -> String {
        format!("{}{}", self.stdout, self.stderr)
    }
}

/// The `ctxhub` binary of this workspace, built once for the test run.
pub fn binary() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let exe = std::env::current_exe().unwrap();
        let profile_dir = exe.parent().unwrap().parent().unwrap().to_path_buf();
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
        let mut cmd = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
        cmd.args(["build", "-q", "-p", "ctxhub", "--manifest-path"])
            .arg(manifest);
        if profile_dir.file_name().is_some_and(|n| n == "release") {
            cmd.arg("--release");
        }
        assert!(
            cmd.status().unwrap().success(),
            "cargo build -p ctxhub failed"
        );
        profile_dir.join("ctxhub")
    })
}

/// Runs `ctxhub` with a clean hub environment: no token, no URL, no workdir; `env` adds to it.
pub fn ctxhub(args: &[&str], cwd: Option<&Path>, env: &[(&str, &str)]) -> Out {
    let mut cmd = Command::new(binary());
    cmd.args(args)
        .env_remove("CTXHUB_TOKEN")
        .env_remove("CTXHUB_URL")
        .env_remove("CTXHUB_WORKDIR")
        .stdin(Stdio::null());
    if let Some(cwd) = cwd {
        cmd.current_dir(cwd);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    Out {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        code: out.status.code().unwrap_or(-1),
    }
}

pub struct Hub {
    pub store: Arc<Store>,
    pub url: String,
    pub token: String,
    pub config_dir: PathBuf,
    pub home: PathBuf,
    _dirs: Tmp,
}

impl Hub {
    pub fn start() -> Hub {
        let mut dirs = Tmp::default();
        let (data_dir, config_dir, home) = (dirs.dir(), dirs.dir(), dirs.dir());
        let store = Arc::new(Store::open_memory().unwrap());
        let token = create_user(&store, "owner", Role::Admin).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let state = AppState {
            store: store.clone(),
            data_dir,
        };
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                tx.send(listener.local_addr().unwrap().port()).unwrap();
                serve_on(listener, state).await.unwrap();
            });
        });
        let url = format!("http://127.0.0.1:{}", rx.recv().unwrap());
        let hub = Hub {
            store,
            url,
            token,
            config_dir,
            home,
            _dirs: dirs,
        };
        hub.write_config(&hub.url);
        std::fs::write(hub.config_dir.join("token"), &hub.token).unwrap();
        hub
    }

    pub fn write_config(&self, url: &str) {
        std::fs::write(
            self.config_dir.join("config.json"),
            format!(
                "{{\"server_url\":\"{url}\",\"mode\":\"local\",\"install_dir\":\"/nonexistent\"}}"
            ),
        )
        .unwrap();
    }

    /// `ctxhub index <args>` against this hub.
    pub fn index(&self, args: &[&str], env: &[(&str, &str)]) -> Out {
        self.index_in(None, args, env)
    }

    pub fn index_in(&self, cwd: Option<&Path>, args: &[&str], env: &[(&str, &str)]) -> Out {
        let (config, home) = (
            self.config_dir.to_string_lossy().into_owned(),
            self.home.to_string_lossy().into_owned(),
        );
        let mut all = vec![
            ("CTXHUB_CONFIG_DIR", config.as_str()),
            ("HOME", home.as_str()),
        ];
        all.extend_from_slice(env);
        let mut argv = vec!["index"];
        argv.extend_from_slice(args);
        ctxhub(&argv, cwd, &all)
    }

    pub fn enroll(&self, args: &[&str]) -> Out {
        self.enroll_with(args, &[])
    }

    pub fn enroll_with(&self, args: &[&str], env: &[(&str, &str)]) -> Out {
        let mut argv = vec!["enroll"];
        argv.extend_from_slice(args);
        self.index(&argv, env)
    }

    pub fn repos(&self) -> Vec<RepoConfig> {
        list_repos(&self.store, None).unwrap()
    }
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {}: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A repo at `root` with one commit; `origin` None means no remote.
pub fn make_repo(root: &Path, origin: Option<&str>, commit: bool) -> PathBuf {
    std::fs::create_dir_all(root).unwrap();
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.email", "t@example.com"]);
    git(root, &["config", "user.name", "T"]);
    if commit {
        std::fs::write(root.join("a.txt"), "a").unwrap();
        git(root, &["add", "a.txt"]);
        git(root, &["commit", "-q", "-m", "init"]);
    }
    if let Some(origin) = origin {
        git(root, &["remote", "add", "origin", origin]);
    }
    root.to_path_buf()
}

pub fn put(root: &Path, rel: &str, text: &str) {
    let file = root.join(rel);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

pub fn read_json(file: &Path) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

pub fn real(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap()
}
