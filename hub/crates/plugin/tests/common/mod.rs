//! Shared by the plugin tests: git helpers, a hub on a free port that can be stopped, servers that never answer, and the lock that
//! serialises the tests which set `CTXHUB_CONFIG_DIR`, `CTXHUB_WORKDIR` and `CTXHUB_TOKEN` (cargo runs tests on parallel threads).
#![allow(dead_code)]

/// Cases of the TS suites that drive the hooks (`runHook`): the hook runner is Task 21, so they exist here as ignored stubs that fail when
/// run with `--include-ignored` (never a vacuous pass). Task 21 replaces each stub by the real port.
#[macro_export]
macro_rules! hook_cases {
    ($($name:ident),* $(,)?) => {$(
        #[test]
        #[ignore = "needs the hook runner (Task 21)"]
        fn $name() {
            unimplemented!("port of the hook-driven TS case, waits for Task 21");
        }
    )*};
}

use ctxhub_plugin::hub_client::{hub, Method};
use ctxhub_store::auth::{create_user, Role};
use ctxhub_store::Store;
use serde_json::{json, Value};
use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures")
}

/// Run a command under the debug build with a looser bound; the release bound is the TS one (machine under heavy load).
pub fn budget_ms(release: u64) -> u64 {
    if cfg!(debug_assertions) { release * 3 } else { release }
}

pub fn git(cwd: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git").args(args).current_dir(cwd).output().unwrap();
    assert!(out.status.success(), "git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

pub fn put(root: &Path, rel: &str, text: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// A server on 127.0.0.1 with a free port, on its own thread and runtime; `stop` closes the port.
pub struct Server {
    pub port: u16,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    pub fn start(store: Arc<Store>, data_dir: PathBuf) -> Server {
        let (port_tx, port_rx) = std::sync::mpsc::channel();
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
        let thread = std::thread::spawn(move || {
            let rt = tokio::runtime::Runtime::new().unwrap();
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                port_tx.send(listener.local_addr().unwrap().port()).unwrap();
                tokio::select! {
                    _ = ctxhub_server::serve_on(listener, ctxhub_server::AppState { store, data_dir }) => {}
                    _ = stop_rx => {}
                }
            });
        });
        Server { port: port_rx.recv().unwrap(), stop: Some(stop_tx), thread: Some(thread) }
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.stop.take() {
            let _ = tx.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A port that accepts connections and never answers; `first_error_after` answers the first request with a 500 after that long.
pub struct Silent {
    pub port: u16,
    pub requests: Arc<Mutex<usize>>,
}

impl Silent {
    pub fn start(first_error_after: Option<std::time::Duration>) -> Silent {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(0usize));
        let seen = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let n = {
                    let mut g = seen.lock().unwrap();
                    *g += 1;
                    *g
                };
                std::thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    let _ = stream.read(&mut buf);
                    if n == 1 {
                        if let Some(d) = first_error_after {
                            std::thread::sleep(d);
                            let _ = std::io::Write::write_all(&mut stream, b"HTTP/1.1 500 Internal Server Error\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}");
                            return;
                        }
                    }
                    // never answers: hold the connection open
                    std::thread::sleep(std::time::Duration::from_secs(30));
                });
            }
        });
        Silent { port, requests }
    }
}

static ENV: Mutex<()> = Mutex::new(());
const ENV_KEYS: [&str; 3] = ["CTXHUB_CONFIG_DIR", "CTXHUB_WORKDIR", "CTXHUB_TOKEN"];

/// A hub with project "medviet", a dev user "hai", a config dir pointing at it, and the repo `his` enrolled by origin through the real
/// route. Holds the env lock for its whole life and restores the three variables when dropped.
pub struct TestHub {
    _lock: MutexGuard<'static, ()>,
    saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
    dirs: Vec<tempfile::TempDir>,
    pub server: Server,
    pub token: String,
    pub config_dir: PathBuf,
}

impl TestHub {
    pub fn new() -> TestHub {
        let lock = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let saved = ENV_KEYS.iter().map(|k| (*k, std::env::var_os(k))).collect();
        std::env::remove_var("CTXHUB_TOKEN");
        std::env::remove_var("CTXHUB_WORKDIR");
        let cfg = tempfile::tempdir().unwrap();
        let config_dir = cfg.path().to_path_buf();
        std::env::set_var("CTXHUB_CONFIG_DIR", &config_dir);
        let (server, token, data) = new_hub();
        let h = TestHub { _lock: lock, saved, dirs: vec![cfg, data], server, token, config_dir };
        h.write_config(&format!("http://127.0.0.1:{}", h.server.port), true);
        let res = hub(
            Method::Post,
            "/api/repos",
            Some(&json!({"project": "medviet", "repo": "his", "origin": "git@example.com:org/his.git", "conventions": "his-server", "default_branch": "main", "exclude": [], "feature_regex": ""})),
            2000,
        );
        assert!(res.is_some());
        h
    }

    pub fn write_config(&self, url: &str, with_token: bool) {
        std::fs::write(self.config_dir.join("config.json"), json!({"server_url": url, "mode": "local", "install_dir": "/nonexistent"}).to_string()).unwrap();
        if with_token {
            std::fs::write(self.config_dir.join("token"), &self.token).unwrap();
        }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.server.port)
    }

    /// A temp dir that lives as long as the hub; its path is canonical.
    pub fn tmp(&mut self) -> PathBuf {
        let d = tempfile::tempdir().unwrap();
        let p = std::fs::canonicalize(d.path()).unwrap();
        self.dirs.push(d);
        p
    }

    /// A git repo with one commit, optionally with an origin.
    pub fn make_repo(&mut self, origin: Option<&str>) -> PathBuf {
        let root = self.tmp();
        init_repo(&root, origin);
        root
    }

    /// Replaces the server by a new hub (a new store, a new token): the old one is stopped.
    pub fn restart_with_new_hub(&mut self) {
        self.server.stop();
        let (server, token, data) = new_hub();
        self.server = server;
        self.token = token;
        self.dirs.push(data);
        self.write_config(&self.url(), true);
    }
}

pub fn init_repo(root: &Path, origin: Option<&str>) {
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["config", "user.email", "t@example.com"]);
    git(root, &["config", "user.name", "T"]);
    std::fs::write(root.join("a.txt"), "x").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "init"]);
    if let Some(o) = origin {
        git(root, &["remote", "add", "origin", o]);
    }
}

fn new_hub() -> (Server, String, tempfile::TempDir) {
    let store = Arc::new(Store::open_memory().unwrap());
    store.write(|c| { c.execute("INSERT INTO projects(slug, name, default_branch) VALUES ('medviet', 'M', 'main')", [])?; Ok(()) }).unwrap();
    let token = create_user(&store, "hai", Role::Dev).unwrap();
    let data = tempfile::tempdir().unwrap();
    (Server::start(store, data.path().to_path_buf()), token, data)
}

impl Drop for TestHub {
    fn drop(&mut self) {
        for (k, v) in &self.saved {
            match v {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
    }
}

pub fn enrol_by_path(repo: &str, path: &Path) -> Option<Value> {
    hub(
        Method::Post,
        "/api/repos",
        Some(&json!({"project": "medviet", "repo": repo, "origin": "", "local_path": path.to_string_lossy(), "conventions": "generic", "default_branch": "main", "exclude": [], "feature_regex": ""})),
        2000,
    )
}
