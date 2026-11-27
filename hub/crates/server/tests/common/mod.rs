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
    build_index(&BuildOptions { repo: dir.to_path_buf(), full: true, graph_json: None }).unwrap()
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
        Hub { store, dir: tempfile::tempdir().unwrap(), dev, dev_token }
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
        Out { is_error: r.is_error, text: r.text, data }
    }

    pub fn call(&self, name: &str, args: Value) -> Out {
        self.call_as(&self.dev, name, args)
    }

    /// Submits an index (as JSON) of project `project` as the dev user.
    pub fn submit(&self, project: &str, index: &Value) {
        let r = ctxhub_store::submit::ingest_code_index(
            &self.store,
            self.data_dir(),
            &ctxhub_store::submit::CodeIndexSubmission { user_id: self.dev.id, project, index_gz: &gz_json(index), summary: "s" },
        );
        r.unwrap();
    }

    pub fn submit_index(&self, project: &str, idx: &IndexJson) {
        self.submit(project, &serde_json::to_value(idx).unwrap());
    }

    pub fn count(&self, sql: &str) -> i64 {
        self.store.read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?)).unwrap()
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
        HubOptions { features: 3, endpoints_per_feature: 2, repos: 1, branches_per_repo: 1, index: json!({}), sessions: None }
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
/// Deviation from the TS fixture: the graph symbols carry the ids of the index symbols the tests give them (`Target.cs#Target.Run`,
/// `Svc<i>.cs#Svc<i>.Call`), where the TS one used `g-target` and `g-c<i>`. The Bun hub kept graph symbols in a table of their own; in the
/// unified graph a graph symbol and an index symbol are one node only when their ids are equal, as they are in every real index, and two
/// nodes named Target.Run would make the target ambiguous. For the same reason the graph lists one file with its source hash: a graph made
/// only of symbols the index lists leaves no trace of itself (see `has_graph`).
pub fn synthetic_graph(callers: usize, flows: usize) -> Value {
    let target = "Target.cs#Target.Run".to_string();
    let caller = |i: usize| format!("Svc{i}.cs#Svc{i}.Call");
    let sym = |id: String, qualified: String, file: String, line: usize, i: usize| {
        let name = qualified.rsplit('.').next().unwrap().to_string();
        json!({ "id": id, "kind": "method", "name": name, "qualified": qualified, "file": file, "line": line, "end_line": line + 6,
                "summary": format!("kê đơn thuốc bước {i}"), "module": "M01" })
    };
    let mut symbols = vec![sym(target.clone(), "Target.Run".into(), "Target.cs".into(), 7, 0)];
    symbols.extend((0..callers).map(|i| sym(caller(i), format!("Svc{i}.Call"), format!("Svc{i}.cs"), 3, i + 1)));
    json!({
        "files": [{ "path": "Target.cs", "language": "csharp", "hash": "h-target" }], "symbols": symbols,
        "edges": (0..callers).map(|i| json!({ "src": caller(i), "dst": target, "kind": "calls", "confidence": "high", "reason": "declared" })).collect::<Vec<_>>(),
        "routes": [], "entities": [], "unresolved": [], "contracts": [],
        "flows": (0..flows).map(|i| json!({
            "id": format!("flow-{i}"), "label": format!("Luồng kê đơn thuốc {i}"), "entry": caller(i), "terminal": target, "kind": "http",
            "steps": [caller(i), target],
        })).collect::<Vec<_>>(),
    })
}

/// A hub (project "syn") filled with hand-made indexes through ingest_code_index.
pub fn synthetic_hub(opts: HubOptions) -> Hub {
    let hub = Hub::new(&["syn"]);
    let HubOptions { features, endpoints_per_feature, repos, branches_per_repo, index, sessions } = opts;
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
    if cfg!(debug_assertions) { release_ms * 10 } else { release_ms }
}
