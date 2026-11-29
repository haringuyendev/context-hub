//! Shared by the server tests: the mini-his fixture indexed by the real indexer, a hub (store, data dir, dev user) with a way to call its
//! tools, and the synthetic hub of tests/hub-synthetic.ts.
#![allow(dead_code)]

use ctxhub_core::format::IndexJson;
use ctxhub_index::build::{build_index, BuildOptions};
use ctxhub_server::mcp::hub_tool::{run, HubArgs};
use ctxhub_server::mcp::tool_calls::call_tool;
use ctxhub_store::auth::{create_user, user_by_token, Role, User};
use ctxhub_store::Store;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures")
}

pub fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() == ".ctxhub" {
            continue;
        }
        let to = dst.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), &to).unwrap();
        }
    }
}

pub fn index_dir(dir: &Path) -> IndexJson {
    build_index(&BuildOptions {
        repo: dir.to_path_buf(),
        full: true,
        graph_json: None,
    })
    .unwrap()
}

/// A fixture repo copied to a temp dir and indexed with the real indexer.
pub fn index_fixture(name: &str) -> IndexJson {
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&fixtures().join(name), dir.path());
    index_dir(dir.path())
}

pub fn mini_his() -> IndexJson {
    static IDX: OnceLock<IndexJson> = OnceLock::new();
    IDX.get_or_init(|| index_fixture("mini-his")).clone()
}

pub fn gz_json(v: &Value) -> Vec<u8> {
    use std::io::Write;
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(&serde_json::to_vec(v).unwrap()).unwrap();
    e.finish().unwrap()
}

pub fn gz(idx: &IndexJson) -> Vec<u8> {
    gz_json(&serde_json::to_value(idx).unwrap())
}

/// The index with repo, branch, commit and ancestors set, as the TS tests spread them over the built index.
pub fn index_as(idx: &IndexJson, repo: &str, branch: &str, commit: &str) -> IndexJson {
    let mut i = idx.clone();
    i.repo = repo.into();
    i.branch = branch.into();
    i.commit = commit.into();
    i.ancestors = vec![];
    i
}

pub struct Out {
    pub is_error: bool,
    pub text: String,
    pub data: Value,
}

/// A hub: an in-memory store with its projects, a data dir and a dev user.
pub struct Hub {
    pub store: Store,
    pub dir: tempfile::TempDir,
    pub dev: User,
    pub dev_token: String,
}

impl Hub {
    pub fn new(projects: &[&str]) -> Hub {
        Hub::with_store(Store::open_memory().unwrap(), projects)
    }

    /// A hub over `store` (a file store, say): the projects are added if missing and a dev user made.
    pub fn with_store(store: Store, projects: &[&str]) -> Hub {
        store
            .write(|c| {
                for slug in projects {
                    c.execute("INSERT OR IGNORE INTO projects(slug, name, default_branch) VALUES (?1, ?2, 'main')", rusqlite::params![slug, slug.to_uppercase()])?;
                }
                Ok(())
            })
            .unwrap();
        let dev_token = create_user(&store, "dev1", Role::Dev).unwrap();
        let dev = user_by_token(&store, &dev_token).unwrap().unwrap();
        Hub {
            store,
            dir: tempfile::tempdir().unwrap(),
            dev,
            dev_token,
        }
    }

    pub fn data_dir(&self) -> &Path {
        self.dir.path()
    }

    pub fn user(&self, name: &str, role: Role) -> User {
        let token = create_user(&self.store, name, role).unwrap();
        user_by_token(&self.store, &token).unwrap().unwrap()
    }

    pub fn call_as(&self, user: &User, name: &str, args: Value) -> Out {
        let r = call_tool(&self.store, self.data_dir(), user, name, &args);
        let data = serde_json::from_str(&r.text).unwrap_or(Value::Null);
        Out {
            is_error: r.is_error,
            text: r.text,
            data,
        }
    }

    pub fn call(&self, name: &str, args: Value) -> Out {
        self.call_as(&self.dev, name, args)
    }

    /// Submits an index (as JSON) of project `project` as the dev user.
    pub fn submit(&self, project: &str, index: &Value) {
        let r = ctxhub_store::submit::ingest_code_index(
            &self.store,
            self.data_dir(),
            &ctxhub_store::submit::CodeIndexSubmission {
                user_id: self.dev.id,
                project,
                index_gz: &gz_json(index),
                summary: "s",
            },
        );
        r.unwrap();
    }

    pub fn submit_index(&self, project: &str, idx: &IndexJson) {
        self.submit(project, &serde_json::to_value(idx).unwrap());
    }

    pub fn count(&self, sql: &str) -> i64 {
        self.store
            .read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?))
            .unwrap()
    }

    pub fn exec(&self, sql: &str) {
        self.store.write(|c| Ok(c.execute_batch(sql)?)).unwrap();
    }
}

/// The arguments of the `hub` tool from JSON (an object without a project works on a hub with one project).
pub fn hub_args(v: Value) -> HubArgs {
    serde_json::from_value(v).unwrap()
}

/// Runs the `hub` tool directly (no logging, no usage): the `hubTool(db, dataDir, user, args)` of the TS tests.
pub fn try_run_hub(h: &Hub, args: Value) -> anyhow::Result<Value> {
    Ok(run(&h.store, h.data_dir(), &h.dev, &hub_args(args))?.reply)
}

pub fn run_hub(h: &Hub, args: Value) -> Value {
    try_run_hub(h, args).unwrap()
}

pub fn bytes(v: &Value) -> usize {
    v.to_string().len()
}

pub struct SessionOptions {
    pub sessions: usize,
    pub records_per_session: usize,
    pub text: Box<dyn Fn(usize, usize) -> String>,
}

pub struct HubOptions {
    pub features: usize,
    pub endpoints_per_feature: usize,
    pub repos: usize,
    pub branches_per_repo: usize,
    /// Keys that replace those of the synthetic index.
    pub index: Value,
    /// Session records posted by the dev user for repo "synthetic", branch "main".
    pub sessions: Option<SessionOptions>,
}

impl Default for HubOptions {
    fn default() -> Self {
        HubOptions {
            features: 3,
            endpoints_per_feature: 2,
            repos: 1,
            branches_per_repo: 1,
            index: json!({}),
            sessions: None,
        }
    }
}

fn code(i: usize) -> String {
    format!("M{:02}F{:05}", i / 100 + 1, i + 1)
}

/// The index of tests/hub-synthetic.ts (syntheticIndex): every list empty unless the caller gives it.
fn synthetic_index(over: &Value) -> Value {
    let mut base = json!({
        "engine_version": ctxhub_store::submit::SERVER_VERSION, "repo": "synthetic", "branch": "main", "commit": "c1", "ancestors": [],
        "indexed_at": "2026-10-27T00:00:00Z", "conventions": "his-server", "files": [],
        "features": [], "endpoints": [], "handlers": [], "services": [], "entities": [], "migrations": [], "reports": [], "tests": [],
        "symbols": [], "calls": [], "commits": [], "docs": [], "warnings": [],
    });
    for (k, v) in over.as_object().into_iter().flatten() {
        base[k] = v.clone();
    }
    base
}

/// A code graph with one target (`Target.Run`) that `callers` symbols call, and `flows` flows through the first callers. Every symbol mentions
/// "kê đơn thuốc" so a keyword query finds flows and symbols.
pub fn synthetic_graph(callers: usize, flows: usize) -> Value {
    let sym = |id: String, qualified: String, i: usize| {
        let name = qualified.rsplit('.').next().unwrap().to_string();
        json!({ "id": id, "kind": "method", "name": name, "qualified": qualified, "file": format!("G{i}.cs"), "line": 3, "end_line": 9,
                "summary": format!("kê đơn thuốc bước {i}"), "module": "M01" })
    };
    let mut symbols = vec![sym("g-target".into(), "Target.Run".into(), 0)];
    symbols.extend((0..callers).map(|i| sym(format!("g-c{i}"), format!("Svc{i}.Call"), i + 1)));
    json!({
        "files": [], "symbols": symbols,
        "edges": (0..callers).map(|i| json!({ "src": format!("g-c{i}"), "dst": "g-target", "kind": "calls", "confidence": "high", "reason": "declared" })).collect::<Vec<_>>(),
        "routes": [], "entities": [], "unresolved": [], "contracts": [],
        "flows": (0..flows).map(|i| json!({
            "id": format!("flow-{i}"), "label": format!("Luồng kê đơn thuốc {i}"), "entry": format!("g-c{i}"), "terminal": "g-target", "kind": "http",
            "steps": [format!("g-c{i}"), "g-target"],
        })).collect::<Vec<_>>(),
    })
}

/// A hub (project "syn") filled with hand-made indexes through ingest_code_index.
pub fn synthetic_hub(opts: HubOptions) -> Hub {
    let hub = Hub::new(&["syn"]);
    let HubOptions {
        features,
        endpoints_per_feature,
        repos,
        branches_per_repo,
        index,
        sessions,
    } = opts;
    for r in 0..repos {
        for b in 0..branches_per_repo {
            let mut over = json!({
                "repo": if r == 0 { "synthetic".to_string() } else { format!("synthetic-{}", r + 1) },
                "branch": if b == 0 { "main".to_string() } else { format!("branch-{}", b + 1) },
                "features": (0..features).map(|i| json!({ "code": code(i), "module": &code(i)[..3], "name": format!("Tính năng {}", i + 1), "files": [format!("F{}.cs", i + 1)] })).collect::<Vec<_>>(),
                "endpoints": (0..features).flat_map(|i| (0..endpoints_per_feature).map(move |e| json!({
                    "verb": "GET", "route": format!("api/{}/action{}", code(i), e + 1), "controller": format!("{}Controller", code(i)),
                    "method": format!("Action{}", e + 1), "feature": code(i), "loc": { "file": format!("F{}.cs", i + 1), "line": 1 },
                }))).collect::<Vec<_>>(),
            });
            for (k, v) in index.as_object().into_iter().flatten() {
                over[k] = v.clone();
            }
            hub.submit("syn", &synthetic_index(&over));
        }
    }
    if let Some(s) = sessions {
        let at = ctxhub_store::queries::history::iso_of(ctxhub_store::sessions::now_ms());
        for si in 0..s.sessions {
            let mut from = 0;
            while from < s.records_per_session {
                let n = 200.min(s.records_per_session - from);
                let records: Vec<Value> = (0..n).map(|k| json!({ "seq": from + k + 1, "kind": "user", "label": "human", "at": at, "text": (s.text)(si, from + k) })).collect();
                ctxhub_store::sessions::ingest_records(
                    &hub.store,
                    &hub.dev,
                    &json!({ "agent": "claude-code", "session": format!("syn-{si}"), "project": "syn", "repo": "synthetic", "branch": "main", "head": "c1", "records": records }),
                    ctxhub_store::sessions::now_ms(),
                )
                .unwrap();
                from += 200;
            }
        }
    }
    hub
}

/// Every page of a call, following `more` until there is none.
pub fn pages_of(hub: &Hub, name: &str, args: Value) -> Vec<Out> {
    let mut pages = Vec::new();
    let (mut name, mut args) = (name.to_string(), args);
    while pages.len() < 200 {
        let r = hub.call(&name, args);
        assert!(!r.is_error, "{name}: {}", r.text);
        let more = r.data.get("more").cloned();
        pages.push(r);
        match more {
            Some(m) => {
                name = m["tool"].as_str().unwrap().to_string();
                args = m["args"].clone();
            }
            None => break,
        }
    }
    pages
}

/// Debug builds get room where the TS bound is for an optimised build.
pub fn budget_ms(release_ms: u128) -> u128 {
    if cfg!(debug_assertions) {
        release_ms * 10
    } else {
        release_ms
    }
}

// ---- HTTP: the router called through tower's oneshot (no port) ----

pub struct Resp {
    pub status: u16,
    pub bytes: Vec<u8>,
}

impl Resp {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes)
            .unwrap_or_else(|e| panic!("not JSON ({e}): {}", self.text()))
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }

    /// The status and the JSON body, for one assert_eq.
    pub fn pair(&self) -> (u16, Value) {
        (self.status, self.json())
    }
}

/// A multipart form field: text, or a file (it has a filename).
pub enum Part<'a> {
    Text(&'a str),
    File(&'a [u8]),
}

pub const BOUNDARY: &str = "ctxhubTestBoundary";

pub fn multipart_body(fields: &[(&str, Part)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, part) in fields {
        out.extend(format!("--{BOUNDARY}\r\n").bytes());
        match part {
            Part::Text(t) => out.extend(
                format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n{t}\r\n").bytes(),
            ),
            Part::File(b) => {
                out.extend(format!("Content-Disposition: form-data; name=\"{name}\"; filename=\"{name}.json.gz\"\r\nContent-Type: application/octet-stream\r\n\r\n").bytes());
                out.extend(*b);
                out.extend(b"\r\n");
            }
        }
    }
    out.extend(format!("--{BOUNDARY}--\r\n").bytes());
    out
}

/// A hub behind the router: an in-memory store, a data dir and a ba, a dev and a revoked dev user.
pub struct Http {
    pub store: std::sync::Arc<Store>,
    pub app: axum::Router,
    pub dir: tempfile::TempDir,
    pub ba: String,
    pub dev: String,
    pub gone: String,
}

impl Http {
    /// A hub with project "his" (default branch main).
    pub fn new() -> Http {
        Http::with_projects(&[("his", "HIS")])
    }

    pub fn with_projects(projects: &[(&str, &str)]) -> Http {
        let store = std::sync::Arc::new(Store::open_memory().unwrap());
        store
            .write(|c| {
                for (slug, name) in projects {
                    c.execute(
                        "INSERT INTO projects(slug, name, default_branch) VALUES (?1, ?2, 'main')",
                        rusqlite::params![slug, name],
                    )?;
                }
                Ok(())
            })
            .unwrap();
        let ba = create_user(&store, "ba1", Role::Ba).unwrap();
        let dev = create_user(&store, "dev1", Role::Dev).unwrap();
        let gone = create_user(&store, "gone", Role::Dev).unwrap();
        ctxhub_store::auth::revoke_user(&store, "gone").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let app = ctxhub_server::router(ctxhub_server::AppState {
            store: store.clone(),
            data_dir: dir.path().to_path_buf(),
        });
        Http {
            store,
            app,
            dir,
            ba,
            dev,
            gone,
        }
    }

    pub fn dev_user(&self) -> User {
        user_by_token(&self.store, &self.dev).unwrap().unwrap()
    }

    /// One request with the given headers and raw body.
    pub async fn request(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        headers: &[(&str, String)],
        body: Vec<u8>,
    ) -> Resp {
        use tower::ServiceExt;
        let mut req = axum::http::Request::builder()
            .method(method)
            .uri(format!("http://hub{path}"));
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        let res = self
            .app
            .clone()
            .oneshot(req.body(axum::body::Body::from(body)).unwrap())
            .await
            .unwrap();
        let status = res.status().as_u16();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec();
        Resp { status, bytes }
    }

    pub async fn get(&self, path: &str, token: Option<&str>) -> Resp {
        self.request("GET", path, token, &[], Vec::new()).await
    }

    /// A request whose body is `body` as JSON (none: no body).
    pub async fn json(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<&Value>,
    ) -> Resp {
        match body {
            Some(b) => {
                self.request(
                    method,
                    path,
                    token,
                    &[("content-type", "application/json".into())],
                    serde_json::to_vec(b).unwrap(),
                )
                .await
            }
            None => self.request(method, path, token, &[], Vec::new()).await,
        }
    }

    /// A request whose body is the raw text `raw`, declared as JSON.
    pub async fn raw_json(&self, method: &str, path: &str, token: Option<&str>, raw: &str) -> Resp {
        self.request(
            method,
            path,
            token,
            &[("content-type", "application/json".into())],
            raw.as_bytes().to_vec(),
        )
        .await
    }

    pub async fn post(&self, path: &str, token: Option<&str>, body: &Value) -> Resp {
        self.json("POST", path, token, Some(body)).await
    }

    /// POST /api/submit with the given form fields.
    pub async fn submit(&self, token: Option<&str>, fields: &[(&str, Part<'_>)]) -> Resp {
        let ct = format!("multipart/form-data; boundary={BOUNDARY}");
        self.request(
            "POST",
            "/api/submit",
            token,
            &[("content-type", ct)],
            multipart_body(fields),
        )
        .await
    }

    pub fn count(&self, sql: &str) -> i64 {
        self.store
            .read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?))
            .unwrap()
    }

    pub fn exec(&self, sql: &str) {
        self.store.write(|c| Ok(c.execute_batch(sql)?)).unwrap();
    }

    /// One JSON-RPC request to /mcp, as a client of Streamable HTTP sends it.
    pub async fn mcp(&self, token: Option<&str>, method: &str, params: Value) -> Resp {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let headers = [
            ("content-type", "application/json".to_string()),
            ("accept", "application/json, text/event-stream".to_string()),
        ];
        self.request(
            "POST",
            "/mcp",
            token,
            &headers,
            serde_json::to_vec(&body).unwrap(),
        )
        .await
    }

    /// The `result` of a JSON-RPC request to /mcp that was answered 200.
    pub async fn mcp_result(&self, token: &str, method: &str, params: Value) -> Value {
        let res = self.mcp(Some(token), method, params).await;
        assert_eq!(res.status, 200, "{}", res.text());
        let mut body = res.json();
        assert!(body.get("error").is_none(), "{body}");
        body["result"].take()
    }

    /// The `tools/list` of /mcp.
    pub async fn mcp_tools(&self, token: &str) -> Vec<Value> {
        self.mcp_result(token, "tools/list", json!({})).await["tools"]
            .as_array()
            .unwrap()
            .clone()
    }

    /// A `tools/call` over /mcp: the answer as [Out], the text of the first content parsed as JSON when it is.
    pub async fn mcp_tool(&self, token: &str, name: &str, args: Value) -> Out {
        let result = self
            .mcp_result(
                token,
                "tools/call",
                json!({ "name": name, "arguments": args }),
            )
            .await;
        let text = result["content"][0]["text"].as_str().unwrap().to_string();
        let data = serde_json::from_str(&text).unwrap_or(Value::Null);
        Out {
            is_error: result["isError"].as_bool().unwrap_or(false),
            text,
            data,
        }
    }

    /// Runs a tool of the hub as a user without the transport (what `tools/call` of /mcp runs).
    pub fn tool_as(&self, user: &User, name: &str, args: Value) -> Out {
        let r = call_tool(&self.store, self.dir.path(), user, name, &args);
        let data = serde_json::from_str(&r.text).unwrap_or(Value::Null);
        Out {
            is_error: r.is_error,
            text: r.text,
            data,
        }
    }
}

/// The fixture as two git commits on one branch, as tests/server-http.test.ts builds them: `.0` the first commit, `.1` the next.
pub fn mini_his_v1_v2() -> (IndexJson, IndexJson) {
    use std::process::Command;
    static IDX: OnceLock<(IndexJson, IndexJson)> = OnceLock::new();
    IDX.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        copy_dir(&fixtures().join("mini-his"), dir.path());
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {}: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr)
            );
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.name", "Tester"]);
        git(&["config", "user.email", "t@example.com"]);
        git(&["config", "commit.gpgsign", "false"]);
        git(&[
            "remote",
            "add",
            "origin",
            "https://example.com/his-server.git",
        ]);
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "feat(M02F00720): kê đơn"]);
        let v1 = index_dir(dir.path());
        let service = dir
            .path()
            .join("HIS.Server/Service/M02/M02F00720Service.cs");
        let text = std::fs::read_to_string(&service).unwrap();
        std::fs::write(
            &service,
            text.replace("_db.Add(entity);", "_db.Add(entity); // v2"),
        )
        .unwrap();
        git(&["commit", "-q", "-am", "fix(M02F00720): v2"]);
        (v1, index_dir(dir.path()))
    })
    .clone()
}

// ---- the real binary: ctxhub admin … run as a child process ----

/// The ctxhub binary of the profile these tests were built with, built first when this package's tests ran alone (cargo only builds the
/// binary of the package under test).
pub fn ctxhub_bin() -> &'static Path {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let exe = std::env::current_exe().unwrap();
        let profile_dir = exe.parent().unwrap().parent().unwrap().to_path_buf();
        let mut build =
            std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
        build
            .args(["build", "-q", "-p", "ctxhub"])
            .current_dir(env!("CARGO_MANIFEST_DIR"));
        if profile_dir.file_name().is_some_and(|n| n == "release") {
            build.arg("--release");
        }
        assert!(build.status().unwrap().success(), "cargo build -p ctxhub");
        profile_dir.join("ctxhub")
    })
}

pub struct CliOut {
    pub code: i32,
    pub out: String,
    pub err: String,
}

impl CliOut {
    pub fn both(&self) -> String {
        format!("{}{}", self.out, self.err)
    }
}

/// A sandbox for the command line: HOME, the config dir and the Claude settings all live under one temp dir, so no run touches the real ones.
pub struct Cli {
    pub root: tempfile::TempDir,
}

impl Cli {
    pub fn new() -> Cli {
        Cli {
            root: tempfile::tempdir().unwrap(),
        }
    }

    pub fn config_dir(&self) -> PathBuf {
        self.root.path().join("cfg")
    }

    pub fn settings(&self) -> PathBuf {
        self.root.path().join("claude").join("settings.json")
    }

    /// `ctxhub admin <args>` with CTXHUB_DATA = `data` and the extra environment `env` on top of the sandbox.
    pub fn admin_env(&self, data: &Path, env: &[(&str, &str)], args: &[&str]) -> CliOut {
        let mut cmd = std::process::Command::new(ctxhub_bin());
        cmd.arg("admin")
            .args(args)
            .current_dir(self.root.path())
            .env_clear();
        for k in ["PATH", "TMPDIR"] {
            if let Some(v) = std::env::var_os(k) {
                cmd.env(k, v);
            }
        }
        cmd.env("HOME", self.root.path().join("home"))
            .env("CTXHUB_CONFIG_DIR", self.config_dir())
            .env("CLAUDE_SETTINGS_PATH", self.settings())
            .env("CTXHUB_DATA", data);
        for (k, v) in env {
            cmd.env(k, v);
        }
        let out = cmd.output().unwrap();
        CliOut {
            code: out.status.code().unwrap_or(-1),
            out: String::from_utf8_lossy(&out.stdout).into_owned(),
            err: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    pub fn admin(&self, data: &Path, args: &[&str]) -> CliOut {
        self.admin_env(data, &[], args)
    }
}
