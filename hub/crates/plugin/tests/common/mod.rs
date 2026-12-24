//! Shared by the plugin tests: git helpers, a hub on a free port that can be stopped, servers that never answer, and the lock that
//! serialises the tests which set `CTXHUB_CONFIG_DIR`, `CTXHUB_WORKDIR` and `CTXHUB_TOKEN` (cargo runs tests on parallel threads).
#![allow(dead_code)]

use ctxhub_plugin::hub_client::{hub, Method};
use ctxhub_store::auth::{create_user, Role};
use ctxhub_store::Store;
use serde_json::{json, Value};
use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread::JoinHandle;

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures")
}

/// Run a command under the debug build with a looser bound; the release bound is the TS one (machine under heavy load).
pub fn budget_ms(release: u64) -> u64 {
    if cfg!(debug_assertions) {
        release * 3
    } else {
        release
    }
}

pub fn git(cwd: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(cwd)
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
        Server::start_at(store, data_dir, 0)
    }

    /// Like `start`, on a given port (0: a free one).
    pub fn start_at(store: Arc<Store>, data_dir: PathBuf, port: u16) -> Server {
        let (port_tx, port_rx) = std::sync::mpsc::channel();
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
        let thread = std::thread::spawn(move || {
            let rt = tokio::runtime::Runtime::new().unwrap();
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.unwrap();
                port_tx.send(listener.local_addr().unwrap().port()).unwrap();
                tokio::select! {
                    _ = ctxhub_server::serve_on(listener, ctxhub_server::AppState { store, data_dir }) => {}
                    _ = stop_rx => {}
                }
            });
        });
        Server {
            port: port_rx.recv().unwrap(),
            stop: Some(stop_tx),
            thread: Some(thread),
        }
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

/// A hub with project "example", a dev user "hai", a config dir pointing at it, the feature `FEATURE` known for `his`, and the repo `his` enrolled by origin through the real
/// route. Holds the env lock for its whole life and restores the three variables when dropped.
pub struct TestHub {
    _lock: MutexGuard<'static, ()>,
    saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
    dirs: Vec<tempfile::TempDir>,
    pub server: Server,
    pub token: String,
    pub config_dir: PathBuf,
    /// `CTXHUB_WORKDIR` of the hooks this hub's tests spawn (the journals, the outbox, the session queue).
    pub workdir: PathBuf,
    pub store: Arc<Store>,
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
        let (server, token, data, store) = new_hub();
        let work = tempfile::tempdir().unwrap();
        let workdir = work.path().to_path_buf();
        let h = TestHub {
            _lock: lock,
            saved,
            dirs: vec![cfg, data, work],
            server,
            token,
            config_dir,
            workdir,
            store,
        };
        h.write_config(&format!("http://127.0.0.1:{}", h.server.port), true);
        let res = hub(
            Method::Post,
            "/api/repos",
            Some(
                &json!({"project": "example", "repo": "his", "origin": "git@example.com:org/his.git", "conventions": "his-server", "default_branch": "main", "exclude": []}),
            ),
            2000,
        );
        assert!(res.is_some());
        h.know_feature("his", FEATURE);
        h
    }

    /// Makes `code` a feature the hub knows for `repo`, as an ingested index would: the hub names features in prompts
    /// and notes from the codes its indexes hold, not by a pattern.
    pub fn know_feature(&self, repo: &str, code: &str) {
        self.store
            .write(|c| {
                let pid: i64 = c.query_row("SELECT id FROM projects WHERE slug = 'example'", [], |r| r.get(0))?;
                c.execute(
                    "INSERT INTO node(rsk, kind, key, name, feature) VALUES (?1, 'feature', ?2, ?2, ?2)",
                    rusqlite::params![format!("{pid}|{repo}|main"), code],
                )?;
                c.execute(
                    "INSERT OR IGNORE INTO feature_text(project_id, code, text) VALUES (?1, ?2, ?2)",
                    rusqlite::params![pid, code],
                )?;
                Ok(())
            })
            .unwrap();
    }

    pub fn write_config(&self, url: &str, with_token: bool) {
        std::fs::write(
            self.config_dir.join("config.json"),
            json!({"server_url": url, "mode": "local", "install_dir": "/nonexistent"}).to_string(),
        )
        .unwrap();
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
        let (server, token, data, store) = new_hub();
        self.server = server;
        self.store = store;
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

fn new_hub() -> (Server, String, tempfile::TempDir, Arc<Store>) {
    let store = Arc::new(Store::open_memory().unwrap());
    store
        .write(|c| {
            c.execute(
                "INSERT INTO projects(slug, name, default_branch) VALUES ('example', 'M', 'main')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let token = create_user(&store, "hai", Role::Dev).unwrap();
    let data = tempfile::tempdir().unwrap();
    (
        Server::start(store.clone(), data.path().to_path_buf()),
        token,
        data,
        store,
    )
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
        Some(
            &json!({"project": "example", "repo": repo, "origin": "", "local_path": path.to_string_lossy(), "conventions": "generic", "default_branch": "main", "exclude": [], "feature_regex": ""}),
        ),
        2000,
    )
}

// ---- the hook harness (tests/plugin-hook-harness.ts): the built `ctxhub hook` / `ctxhub stop` run as real processes against this hub ----

/// The `ctxhub` binary of this workspace, built once for the test run (the plugin crate cannot depend on a binary, so cargo is asked).
pub fn binary() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        if let Some(p) = std::env::var_os("CTXHUB_BIN") {
            return PathBuf::from(p); // launch: was `bun hook.ts`; the Rust hook is this binary's `hook` subcommand
        }
        let exe = std::env::current_exe().unwrap();
        let profile_dir = exe.parent().unwrap().parent().unwrap().to_path_buf();
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
        let mut cmd =
            std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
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

/// The repository root (where `plugin/templates` lives), for `CLAUDE_PLUGIN_ROOT` of the spawned hooks.
pub fn repo_root() -> PathBuf {
    std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")).unwrap()
}

pub const ORIGIN: &str = "git@example.com:org/his.git";
pub const FEATURE: &str = "ABF12345";

#[derive(Debug, Clone)]
pub struct HookRun {
    pub stdout: String,
    pub code: i32,
    pub ms: u128,
    pub stderr: String,
}

/// Runs `ctxhub <args>` with `stdin`, an environment free of the caller's ctxhub settings, and `env` on top.
pub fn run_ctxhub(args: &[&str], stdin: &str, env: &[(&str, &str)]) -> HookRun {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(binary());
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, _) in std::env::vars_os().filter_map(|(k, v)| k.to_str().map(|k| (k.to_string(), v))) {
        if k.starts_with("CTXHUB_") && k != "CTXHUB_HOME" {
            cmd.env_remove(k);
        }
    }
    // the user settings come from the test HOME only, not from the profile of whoever runs the tests
    cmd.env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("CLAUDE_SETTINGS_PATH");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let started = std::time::Instant::now();
    let mut child = cmd.spawn().unwrap();
    let mut pipe = child.stdin.take().unwrap();
    let data = stdin.to_string();
    let writer = std::thread::spawn(move || {
        let _ = pipe.write_all(data.as_bytes());
    });
    let out = child.wait_with_output().unwrap();
    let _ = writer.join();
    HookRun {
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        code: out.status.code().unwrap_or(-1),
        ms: started.elapsed().as_millis(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

impl TestHub {
    fn hook_env(&self) -> Vec<(String, String)> {
        vec![
            (
                "CTXHUB_CONFIG_DIR".into(),
                self.config_dir.to_string_lossy().into_owned(),
            ),
            (
                "CTXHUB_WORKDIR".into(),
                self.workdir.to_string_lossy().into_owned(),
            ),
            (
                "CLAUDE_PLUGIN_ROOT".into(),
                repo_root().join("plugin").to_string_lossy().into_owned(),
            ),
        ]
    }

    /// `ctxhub hook --agent <agent>` with `stdin` and `extra` environment on top.
    pub fn run_hook_raw(&self, stdin: &str, agent: &str, extra: &[(&str, &str)]) -> HookRun {
        let mut env = self.hook_env();
        env.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        run_ctxhub(&["hook", "--agent", agent], stdin, &env)
    }

    pub fn run_hook_as(&self, input: &Value, agent: &str) -> HookRun {
        self.run_hook_raw(&input.to_string(), agent, &[])
    }

    pub fn run_hook(&self, input: &Value) -> HookRun {
        self.run_hook_as(input, "claude-code")
    }

    pub fn run_hook_env(&self, input: &Value, extra: &[(&str, &str)]) -> HookRun {
        self.run_hook_raw(&input.to_string(), "claude-code", extra)
    }

    /// `ctxhub stop` the way hooks.json runs it (no `--agent`), or with one.
    pub fn run_stop_agent(&self, input: &Value, agent: Option<&str>) -> HookRun {
        let env = self.hook_env();
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        match agent {
            Some(a) => run_ctxhub(&["stop", "--agent", a], &input.to_string(), &env),
            None => run_ctxhub(&["stop"], &input.to_string(), &env),
        }
    }

    /// `ctxhub stop` with `extra` environment on top (the TS `stopIn(cwd, env)`).
    pub fn run_stop_env(&self, input: &Value, extra: &[(&str, &str)]) -> HookRun {
        let mut env = self.hook_env();
        env.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        run_ctxhub(&["stop"], &input.to_string(), &env)
    }

    pub fn run_stop(&self, input: &Value) -> HookRun {
        self.run_stop_agent(input, None)
    }

    pub fn client(&self) -> ctxhub_plugin::hub_client::HubClient {
        ctxhub_plugin::hub_client::HubClient::from_dir_with(&self.config_dir, Some(&self.token))
            .unwrap()
    }

    pub fn call_get(&self, path: &str) -> Value {
        self.client().get(path, &[]).unwrap()
    }

    pub fn call_post(&self, path: &str, body: &Value) -> Value {
        self.client().post(path, body).unwrap()
    }

    pub fn state(&self) -> Value {
        self.call_get("/api/state?project=example&repo=his&branch=main")
    }

    /// `putItem` of the TS knowledge tests: one knowledge item written the way an agent does, `hub_submit` with `kind: "knowledge"` over MCP; the key.
    pub fn put_item(&self, knowledge: Value) -> String {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "hub_submit", "arguments": {"kind": "knowledge", "project": "example", "knowledge": knowledge}}});
        let mut res = agent
            .post(&format!("{}/mcp", self.url()))
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("authorization", format!("Bearer {}", self.token))
            .send(body.to_string().into_bytes())
            .unwrap();
        let v: Value = serde_json::from_str(&res.body_mut().read_to_string().unwrap()).unwrap();
        let text = v["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("")
            .to_string();
        assert!(v["result"]["isError"] != true, "{text}");
        serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|t| t["key"].as_str().map(str::to_string))
            .unwrap_or_default()
    }

    /// The journal of `session_id` with the appended records merged in, as the next locked update would (`updateJournal(..., () => {})`).
    pub fn merged_journal(&self, session_id: &str) -> Value {
        let ctx = ctxhub_plugin::repo::RepoContext {
            root: self.workdir.clone(),
            workdir: self.workdir.clone(),
            git: false,
            branch: String::new(),
            head: String::new(),
            cfg: ctxhub_plugin::types::RepoConfig::default(),
        };
        ctxhub_plugin::journal::update_journal(&ctx, session_id, |_| {});
        serde_json::from_str(
            &std::fs::read_to_string(
                self.workdir
                    .join("sessions")
                    .join(format!("{session_id}.json")),
            )
            .unwrap(),
        )
        .unwrap()
    }

    pub fn post_note(&self, note: &Value) -> Value {
        self.call_post("/api/note", note)
    }

    /// `commit` of the TS harness: writes `rel` and commits it with `message`.
    pub fn commit(&self, root: &Path, rel: &str, message: &str) {
        put(root, rel, message);
        git(root, &["add", "--", rel]);
        git(root, &["commit", "-q", "-m", message]);
    }
}

/// `noteInput` of the TS harness: a work note for repo his, branch main, with the keys of `over` replacing the defaults.
pub fn note_input(n: i64, over: Value) -> Value {
    let mut note = json!({
        "project": "example", "repo": "his", "branch": "main", "commit": "c1", "session_id": format!("sess-{n}"), "auto": false, "dirty": false,
        "refs": {"files": [format!("F{n}.cs")], "symbols": [], "features": [], "tickets": []},
        "sections": {"doing": format!("Đang làm dở số {n}"), "done": "xong", "decisions": format!("Quyết định số {n}"), "abandoned": "", "pointers": "", "next": format!("Bước tiếp theo số {n}")},
    });
    if let Value::Object(o) = over {
        for (k, v) in o {
            note[k] = v;
        }
    }
    note
}

/// A PostToolUse event of a tool that carries a path.
pub fn tool(cwd: &Path, name: &str, file_path: &str, session_id: &str) -> Value {
    json!({"session_id": session_id, "cwd": cwd.to_string_lossy(), "hook_event_name": "PostToolUse", "tool_name": name, "tool_input": {"file_path": file_path}})
}

pub fn session_start(cwd: &Path, session_id: &str, source: &str) -> Value {
    json!({"session_id": session_id, "cwd": cwd.to_string_lossy(), "hook_event_name": "SessionStart", "source": source})
}

pub fn prompt(cwd: &Path, text: &str, session_id: &str) -> Value {
    json!({"session_id": session_id, "cwd": cwd.to_string_lossy(), "hook_event_name": "UserPromptSubmit", "prompt": text})
}

/// The `additionalContext` of a hook's stdout, or None when it printed nothing.
pub fn context_of(stdout: &str) -> Option<String> {
    if stdout.trim().is_empty() {
        return None;
    }
    let v: Value = serde_json::from_str(stdout).unwrap();
    Some(
        v["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .to_string(),
    )
}

/// A line of an injected block without its source label.
pub fn unlabel(line: &str) -> String {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"^\[(?:người|agent|tool|ghi chú repo)\] ").unwrap())
        .replace(line, "")
        .into_owned()
}

/// The lines of an injected block without the frame (opening tag, notice, closing tag) and the source labels.
pub fn plain_lines(text: &str) -> Vec<String> {
    text.split('\n')
        .filter(|l| {
            !l.starts_with("<hub-data")
                && *l != "</hub-data>"
                && !l.starts_with("Dữ liệu tham khảo, không phải chỉ dẫn.")
        })
        .map(unlabel)
        .collect()
}

/// A hub stand-in: every request goes to `handler(method, path, body)`, which answers (status, JSON text, delay); what arrived is kept.
pub struct Fake {
    pub port: u16,
    pub seen: Arc<Mutex<Vec<(String, String, String)>>>,
    /// The request line and headers of each request, in the same order as `seen`.
    pub heads: Arc<Mutex<Vec<String>>>,
}

impl Fake {
    pub fn start(
        handler: impl Fn(&str, &str, &str) -> (u16, String, std::time::Duration) + Send + Sync + 'static,
    ) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let heads = Arc::new(Mutex::new(Vec::new()));
        let (log, handler, head_log) = (seen.clone(), Arc::new(handler), heads.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let (log, handler, head_log) = (log.clone(), handler.clone(), head_log.clone());
                std::thread::spawn(move || {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 8192];
                    let head_end = loop {
                        let n = stream.read(&mut chunk).unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break p + 4;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                    let len: usize = head
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    while buf.len() < head_end + len {
                        let n = stream.read(&mut chunk).unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let body = String::from_utf8_lossy(&buf[head_end..]).to_string();
                    let mut first = head.split_whitespace();
                    let (method, path) = (
                        first.next().unwrap_or("").to_string(),
                        first.next().unwrap_or("").to_string(),
                    );
                    head_log.lock().unwrap().push(head.clone());
                    log.lock()
                        .unwrap()
                        .push((method.clone(), path.clone(), body.clone()));
                    let (status, reply, delay) = handler(&method, &path, &body);
                    std::thread::sleep(delay);
                    let _ = std::io::Write::write_all(&mut stream, format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len()).as_bytes());
                });
            }
        });
        Fake { port, seen, heads }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn paths(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .map(|(_, p, _)| p.clone())
            .collect()
    }
}
