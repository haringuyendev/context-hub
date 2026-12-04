//! Shared by the ingest tests: a store with a project, submissions, the fixture repos indexed by the real indexer.
#![allow(dead_code)]

use ctxhub_core::format::{
    Call, Commit, DocChunk, Endpoint, Entity, Feature, Handler, IndexJson, Loc, Migration, Prop,
    Report, Service, Symbol, TestFile, Warning,
};
use ctxhub_index::build::{build_index, BuildOptions};
use ctxhub_store::Store;
use std::path::{Path, PathBuf};
use std::process::Command;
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

pub fn git(dir: &Path, args: &[&str]) {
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
}

/// A git repo on branch main with an origin named after the repo; the untracked path stays out of the file list.
pub fn init_repo(dir: &Path, repo: &str, message: &str, untracked: Option<&str>) {
    git(dir, &["init", "-q", "-b", "main"]);
    if let Some(u) = untracked {
        let exclude = dir.join(".git/info/exclude");
        let old = std::fs::read_to_string(&exclude).unwrap_or_default();
        std::fs::write(exclude, format!("{old}{u}\n")).unwrap();
    }
    git(dir, &["config", "user.name", "Tester"]);
    git(dir, &["config", "user.email", "t@example.com"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
    git(
        dir,
        &[
            "remote",
            "add",
            "origin",
            &format!("https://example.com/{repo}.git"),
        ],
    );
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// Like init_repo, on the given branch.
pub fn init_repo_on(dir: &Path, repo: &str, branch: &str, message: &str) {
    git(dir, &["init", "-q", "-b", branch]);
    git(dir, &["config", "user.name", "Tester"]);
    git(dir, &["config", "user.email", "t@example.com"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
    git(
        dir,
        &[
            "remote",
            "add",
            "origin",
            &format!("https://example.com/{repo}.git"),
        ],
    );
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// The index of tests/server-queries.test.ts (syntheticIndex): every list empty.
pub fn synthetic_index() -> IndexJson {
    let mut idx = make_index("c1");
    idx.engine_version = ctxhub_store::submit::SERVER_VERSION.into();
    idx.repo = "synthetic".into();
    idx.branch = "main".into();
    idx.conventions = "his-server".into();
    idx.features.clear();
    idx.endpoints.clear();
    idx.handlers.clear();
    idx.services.clear();
    idx.entities.clear();
    idx.migrations.clear();
    idx.reports.clear();
    idx.tests.clear();
    idx.symbols.clear();
    idx.calls.clear();
    idx.commits.clear();
    idx.docs.clear();
    idx.warnings.clear();
    idx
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

pub fn mini_ts() -> IndexJson {
    static IDX: OnceLock<IndexJson> = OnceLock::new();
    IDX.get_or_init(|| index_fixture("mini-ts")).clone()
}

/// A store with the given projects (id, slug).
pub fn store_with_projects(projects: &[(i64, &str)]) -> Store {
    let s = Store::open_memory().unwrap();
    s.write(|c| {
        for (id, slug) in projects {
            c.execute(
                "INSERT INTO projects(id, slug, name, default_branch) VALUES (?1, ?2, ?2, 'main')",
                rusqlite::params![id, slug],
            )?;
        }
        Ok(())
    })
    .unwrap();
    s
}

/// Inserts a code-index submission of the project for the index and returns its id.
pub fn submission(s: &Store, project_id: i64, idx: &IndexJson) -> i64 {
    s.write(|c| {
        c.execute(
            "INSERT INTO submissions(project_id, kind, repo, branch, \"commit\") VALUES (?1, 'code-index', ?2, ?3, ?4)",
            rusqlite::params![project_id, idx.repo, idx.branch, idx.commit],
        )?;
        Ok(c.last_insert_rowid())
    })
    .unwrap()
}

/// Points repo_state at the submission (the caller of ingest_index does this in the server).
pub fn set_repo_state(s: &Store, project_id: i64, idx: &IndexJson, submission_id: i64) {
    s.write(|c| {
        c.execute(
            "INSERT INTO repo_state(project_id, repo, branch, submission_id, \"commit\") VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(project_id, repo, branch) DO UPDATE SET submission_id = excluded.submission_id, \"commit\" = excluded.\"commit\"",
            rusqlite::params![project_id, idx.repo, idx.branch, submission_id, idx.commit],
        )?;
        Ok(())
    })
    .unwrap();
}

/// Records the submission, ingests the index and points repo_state at it.
pub fn ingest(
    s: &Store,
    project_id: i64,
    idx: &IndexJson,
) -> (i64, ctxhub_store::ingest::IngestReport) {
    let id = submission(s, project_id, idx);
    let report = ctxhub_store::ingest::ingest_index(s, project_id, id, idx).unwrap();
    set_repo_state(s, project_id, idx, id);
    (id, report)
}

pub fn count(s: &Store, sql: &str) -> i64 {
    s.read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?)).unwrap()
}

pub fn strings(s: &Store, sql: &str) -> Vec<String> {
    s.read(|c| {
        let mut q = c.prepare(sql)?;
        let rows = q.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
    .unwrap()
}

fn loc(file: &str, line: u32, end: Option<u32>) -> Loc {
    Loc {
        file: file.into(),
        line,
        end_line: end,
    }
}

/// The index of tests/server-ingest.test.ts (makeIndex): one row of every list, routes and call targets named after the commit.
pub fn make_index(commit: &str) -> IndexJson {
    let sym_id = format!("a.cs#Kham.Get_{commit}");
    IndexJson {
        engine_version: concat!("rust-", env!("CARGO_PKG_VERSION")).into(),
        repo: "his-server".into(),
        branch: "main".into(),
        commit: commit.into(),
        ancestors: vec![],
        indexed_at: "2026-10-27T00:00:00Z".into(),
        conventions: "Dùng MediatR".into(),
        files: vec![],
        features: vec![Feature {
            code: "KB01".into(),
            module: "KB".into(),
            name: Some("Khám bệnh".into()),
            files: vec!["a.cs".into()],
        }],
        endpoints: vec![Endpoint {
            verb: "GET".into(),
            route: format!("/api/{commit}"),
            controller: "KhamController".into(),
            method: "Get".into(),
            sends: None,
            feature: "KB01".into(),
            loc: loc("a.cs", 3, None),
        }],
        handlers: vec![Handler {
            request: "GetKham".into(),
            handler: "GetKhamHandler".into(),
            kind: "query".into(),
            feature: "KB01".into(),
            loc: loc("h.cs", 1, Some(9)),
            body: Some("return 1;".into()),
        }],
        services: vec![Service {
            interface: None,
            class: "KhamService".into(),
            deps: vec!["IRepo".into()],
            methods: vec!["Get".into()],
            module: "KB".into(),
            feature: None,
            loc: loc("s.cs", 1, None),
        }],
        entities: vec![Entity {
            table: "kham".into(),
            module: "KB".into(),
            props: vec![Prop {
                name: "Id".into(),
                ty: "int".into(),
            }],
            loc: loc("e.cs", 1, None),
        }],
        migrations: vec![Migration {
            date: "2026-01-01".into(),
            feature: None,
            module: None,
            name: "init".into(),
            statements: vec!["CREATE TABLE kham(id int)".into()],
            loc: loc("m.sql", 1, None),
        }],
        reports: vec![Report {
            code: "R01".into(),
            file: "r.frx".into(),
        }],
        tests: vec![TestFile {
            file: "t.cs".into(),
            module: "KB".into(),
            feature: None,
        }],
        symbols: vec![Symbol {
            id: sym_id.clone(),
            kind: "method".into(),
            name: format!("Get_{commit}"),
            container: Some("Kham".into()),
            signature: "int Get()".into(),
            body: Some("{ return 1; }".into()),
            attributes: vec![],
            attr_args: None,
            feature: None,
            module: None,
            loc: loc("a.cs", 3, Some(5)),
        }],
        calls: vec![Call {
            from: sym_id,
            to: "s.cs#KhamService.Get".into(),
            resolution: "by-name".into(),
        }],
        commits: vec![Commit {
            hash: commit.into(),
            date: "2026-10-27".into(),
            author: "dev".into(),
            message: format!("commit {commit}"),
            features: vec!["KB01".into()],
            jira: vec![],
            files: vec!["a.cs".into()],
        }],
        docs: vec![DocChunk {
            file: "docs/kham.md".into(),
            heading: "Khám".into(),
            text: format!("tài liệu {commit}"),
            features: vec!["KB01".into()],
            loc: loc("docs/kham.md", 1, None),
        }],
        warnings: vec![Warning {
            file: "x.cs".into(),
            reason: "parse_error".into(),
        }],
        graph: None,
        discovery_graph: None,
    }
}

/// The index as the engine submits it: JSON, gzipped.
pub fn gz(idx: &IndexJson) -> Vec<u8> {
    gz_bytes(&serde_json::to_vec(idx).unwrap())
}

pub fn gz_bytes(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(bytes).unwrap();
    e.finish().unwrap()
}

pub fn new_user(s: &Store, name: &str, role: ctxhub_store::auth::Role) -> ctxhub_store::auth::User {
    let token = ctxhub_store::auth::create_user(s, name, role).unwrap();
    ctxhub_store::auth::user_by_token(s, &token)
        .unwrap()
        .unwrap()
}

/// Calls ingest_code_index for the index with the summary.
pub fn submit(
    s: &Store,
    dir: &Path,
    user: &ctxhub_store::auth::User,
    project: &str,
    idx: &IndexJson,
    summary: &str,
) -> anyhow::Result<ctxhub_store::submit::IngestResult> {
    ctxhub_store::submit::ingest_code_index(
        s,
        dir,
        &ctxhub_store::submit::CodeIndexSubmission {
            user_id: user.id,
            project,
            index_gz: &gz(idx),
            summary,
        },
    )
}

pub fn http_error(e: &anyhow::Error) -> (u16, String) {
    let h = e
        .downcast_ref::<ctxhub_store::auth::HttpError>()
        .unwrap_or_else(|| panic!("not an HttpError: {e:?}"));
    (h.status, h.message.clone())
}
/// Enrols `repo` of `project` (origin git@example.com:org/<repo>.git, conventions generic).
pub fn enroll(s: &Store, user: &ctxhub_store::auth::User, project: &str, repo: &str) {
    ctxhub_store::repos::enroll_repo(
        s,
        user,
        &ctxhub_store::repos::RepoConfig {
            project: project.into(),
            repo: repo.into(),
            origin: format!("git@example.com:org/{repo}.git"),
            local_path: None,
            conventions: ctxhub_core::config::Conventions::Generic,
            default_branch: "main".into(),
            exclude: vec![],
        },
        false,
    )
    .unwrap();
}

/// Enrols `repo` of `project` as a his-server repo.
pub fn enroll_his(s: &Store, user: &ctxhub_store::auth::User, project: &str, repo: &str) {
    ctxhub_store::repos::enroll_repo(
        s,
        user,
        &ctxhub_store::repos::RepoConfig {
            project: project.into(),
            repo: repo.into(),
            origin: format!("git@example.com:org/{repo}.git"),
            local_path: None,
            conventions: ctxhub_core::config::Conventions::HisServer,
            default_branch: "main".into(),
            exclude: vec![],
        },
        false,
    )
    .unwrap();
}

/// The names under <data_dir>/submissions (the payload directories), sorted.
pub fn payload_dirs(data_dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(data_dir.join("submissions"))
        .map(|d| {
            d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// `base` with the keys of `over` set; a key whose value in `over` is null is removed (the TS tests pass `undefined`).
pub fn merge(mut base: serde_json::Value, over: serde_json::Value) -> serde_json::Value {
    if let (Some(b), Some(o)) = (base.as_object_mut(), over.as_object()) {
        for (k, v) in o {
            if v.is_null() {
                b.remove(k);
            } else {
                b.insert(k.clone(), v.clone());
            }
        }
    }
    base
}

/// Makes `code` a feature the hub knows for `repo` of `project`, as an ingested index would (a feature node and the
/// project's feature search row): text that names the code is then tagged with it.
pub fn know_feature(s: &Store, project: &str, repo: &str, code: &str) {
    s.write(|c| {
        let pid: i64 = c.query_row("SELECT id FROM projects WHERE slug = ?1", [project], |r| {
            r.get(0)
        })?;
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
