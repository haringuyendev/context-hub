//! Which hub repo does a directory belong to (plugin/core/repo.ts): the repo context every hook works in, found without the hub when
//! its cache is fresh and without a process when the answer is on disk.
use crate::config::read_config;
use crate::hub_client::{encode_component, hub_call, Method};
use crate::types::RepoConfig;
use ctxhub_core::config::{default_exclude, default_feature_regex, Conventions};
use serde_json::{json, Map, Value};
use std::cell::Cell;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// `git` is false for a folder that is not a git repo: `branch` and `head` are empty and no hook may run git there.
#[derive(Debug, Clone, PartialEq)]
pub struct RepoContext {
    pub root: PathBuf,
    pub workdir: PathBuf,
    pub git: bool,
    pub branch: String,
    pub head: String,
    pub cfg: RepoConfig,
}

const FRESH_MS: i64 = 24 * 60 * 60 * 1000;

thread_local! {
    static SPAWNS: Cell<usize> = const { Cell::new(0) };
}

/// How many processes `git_quick` has started on this thread; a test of "starts no process" compares it before and after.
pub fn spawn_count() -> usize {
    SPAWNS.with(Cell::get)
}

/// Runs git in `root`; stdout without trailing whitespace, or None on failure, timeout or non-zero exit.
pub fn git_quick(root: &Path, args: &[&str], timeout_ms: u64) -> Option<String> {
    SPAWNS.with(|c| c.set(c.get() + 1));
    let mut child = Command::new("git")
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let end = Instant::now() + Duration::from_millis(timeout_ms);
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if Instant::now() >= end => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(1)),
            Err(_) => return None,
        }
    };
    let out = reader.join().ok()?;
    // Only the trailing whitespace goes: `status --porcelain` lines begin with a meaningful space.
    status
        .success()
        .then(|| String::from_utf8_lossy(&out).trim_end().to_string())
}

/// `git_quick` with the 1.5 s of the hooks.
pub fn git(root: &Path, args: &[&str]) -> Option<String> {
    git_quick(root, args, 1500)
}

fn nonempty(v: Option<&Value>) -> Option<&str> {
    v.and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn read_json(file: &Path) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Value>(&std::fs::read_to_string(file).ok()?).ok()? {
        Value::Object(o) => Some(o),
        _ => None,
    }
}

fn basename(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A config from `ctxhub.json`-style fields; defaults as in engine/config.ts.
fn to_config(o: &Map<String, Value>, root: &Path, origin: &str) -> RepoConfig {
    let name = basename(root);
    let conventions = match o.get("conventions").and_then(Value::as_str) {
        Some("his-server") => Conventions::HisServer,
        Some("generic") => Conventions::Generic,
        Some("folder") => Conventions::Folder,
        _ => Conventions::default(),
    };
    let exclude = match o.get("exclude").and_then(Value::as_array) {
        Some(a) if a.iter().all(Value::is_string) => a
            .iter()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect(),
        _ => default_exclude(conventions),
    };
    RepoConfig {
        project: nonempty(o.get("project"))
            .map(String::from)
            .unwrap_or_else(|| name.clone()),
        repo: nonempty(o.get("repo")).map(String::from).unwrap_or(name),
        origin: origin.to_string(),
        local_path: nonempty(o.get("local_path")).map(String::from),
        conventions: match conventions {
            Conventions::HisServer => "his-server",
            Conventions::Generic => "generic",
            Conventions::Folder => "folder",
        }
        .into(),
        default_branch: nonempty(o.get("default_branch"))
            .unwrap_or("main")
            .to_string(),
        exclude,
        // `""` is a value here: feature codes off
        feature_regex: o
            .get("feature_regex")
            .and_then(Value::as_str)
            .unwrap_or(default_feature_regex(conventions))
            .to_string(),
    }
}

fn unique_suffix() -> String {
    let mut b = [0u8; 4];
    let _ = getrandom::fill(&mut b);
    format!("{}.{}", std::process::id(), u32::from_le_bytes(b))
}

/// Writes `content` to `file` through a temp file and a rename, creating the directories.
pub fn write_atomic(file: &Path, content: &str) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = PathBuf::from(format!("{}.{}.tmp", file.display(), unique_suffix()));
    std::fs::write(&tmp, content)?;
    std::fs::rename(&tmp, file).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// `path` made absolute and lexically normalised (`.` and `..` resolved), like Node's `path.resolve`.
pub fn resolve(base: &Path, p: &Path) -> PathBuf {
    let joined = if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    };
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// `path.relative(from, to)` for absolute paths.
pub fn relative(from: &Path, to: &Path) -> String {
    let (f, t): (Vec<_>, Vec<_>) = (from.components().collect(), to.components().collect());
    let common = f.iter().zip(&t).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = vec!["..".into(); f.len() - common];
    parts.extend(
        t[common..]
            .iter()
            .map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    parts.join("/")
}

/// The git directory shared by the repo at `root` and its linked worktrees, found from its `.git` without running git (this runs in
/// every hook): a `.git` folder, or a `.git` file naming the gitdir, whose `commondir` leads a worktree to the main repo.
/// `linked` is true for a linked worktree. None when unsure.
fn common_git_dir(root: &Path) -> Option<(PathBuf, bool)> {
    let dot_git = root.join(".git");
    if std::fs::metadata(&dot_git).ok()?.is_dir() {
        return Some((dot_git, false));
    }
    let text = std::fs::read_to_string(&dot_git).ok()?;
    let gitdir = text
        .lines()
        .find_map(|l| l.strip_prefix("gitdir:"))
        .map(str::trim)
        .filter(|g| !g.is_empty())?;
    let dir = resolve(root, Path::new(gitdir));
    match std::fs::read_to_string(dir.join("commondir")) {
        Ok(c) => Some((resolve(&dir, Path::new(c.trim())), true)),
        Err(_) => Some((dir, false)), // no commondir: a submodule, not a worktree
    }
}

/// The root of the main worktree of the repo at `root` (its real path), which is every worktree's identity when the repo has no
/// remote: the folder holding the shared `.git`, or the shared git directory itself for a bare repo. `root` itself when it is not a
/// linked worktree. No process is started.
pub fn main_worktree_root(root: &Path) -> PathBuf {
    let main = match common_git_dir(root) {
        Some((dir, true)) if basename(&dir) == ".git" => {
            dir.parent().map(Path::to_path_buf).unwrap_or(dir)
        }
        Some((dir, true)) => dir,
        _ => root.to_path_buf(),
    };
    std::fs::canonicalize(main).unwrap_or_else(|_| root.to_path_buf()) // the main repo moved away: this folder stands alone
}

/// Puts `.ctxhub/` into the repo's private exclude file (worktree-safe); skipped for a workdir outside the repo.
fn ensure_git_excluded(root: &Path, workdir: &Path) {
    let rel = relative(root, workdir);
    if rel.starts_with("..") || Path::new(&rel).is_absolute() {
        return;
    }
    let path = match common_git_dir(root) {
        Some((dir, _)) => Some(dir.join("info").join("exclude")),
        None => git(root, &["rev-parse", "--git-path", "info/exclude"]).map(PathBuf::from),
    };
    let Some(path) = path else { return };
    let file = resolve(root, &path);
    let current = std::fs::read_to_string(&file).unwrap_or_default();
    let line = ".ctxhub/";
    if current
        .split('\n')
        .any(|l| l.trim_end_matches('\r') == line)
    {
        return;
    }
    let _ = (|| -> std::io::Result<()> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let sep = if current.is_empty() || current.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        std::fs::write(&file, format!("{current}{sep}{line}\n"))
    })();
}

fn workdir_of(root: &Path) -> PathBuf {
    match std::env::var_os("CTXHUB_WORKDIR") {
        Some(w) if !w.is_empty() => PathBuf::from(w),
        _ => root.join(".ctxhub"),
    }
}

/// The real path with the case the disk has: two spellings of one folder must give one identity.
fn identity_path(p: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(p)
}

/// The enrolled folder (not a git repo) holding `cwd`, found without running git: walk up to the first directory that has a `.git` entry
/// (a git repo, which wins) or a cache `repo.json` with the `folder` convention whose `local_path` is that directory's own real path.
pub fn folder_root(cwd: &Path) -> Option<PathBuf> {
    let mut dir = resolve(&std::env::current_dir().unwrap_or_default(), cwd);
    loop {
        if dir.join(".git").exists() {
            return None;
        }
        let cache_dir = match std::env::var_os("CTXHUB_WORKDIR") {
            Some(w) if !w.is_empty() => PathBuf::from(w),
            _ => dir.join(".ctxhub"),
        };
        if let Some(cache) = read_json(&cache_dir.join("repo.json")) {
            if cache.get("conventions").and_then(Value::as_str) == Some("folder") {
                if let Some(lp) = nonempty(cache.get("local_path")) {
                    if let Ok(real) = identity_path(&dir) {
                        if Path::new(lp) == real {
                            return Some(real);
                        }
                    }
                }
            }
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// The real path of `p`; for a file or directories that are gone, the real path of the nearest existing parent plus the rest.
pub fn real_path(p: &Path) -> PathBuf {
    if let Ok(r) = std::fs::canonicalize(p) {
        return r;
    }
    match p.parent() {
        Some(parent) if parent != p => real_path(parent).join(p.file_name().unwrap_or_default()),
        _ => p.to_path_buf(),
    }
}

/// The nearest directory at or above `dir` with a `.git` entry or a `.ctxhub/repo.json`; None at the top of the disk. No process.
pub fn root_of_dir(dir: &Path) -> Option<PathBuf> {
    let mut d = real_path(&resolve(&std::env::current_dir().unwrap_or_default(), dir));
    loop {
        if d.join(".git").exists() || d.join(".ctxhub").join("repo.json").exists() {
            return Some(d);
        }
        if !d.pop() {
            return None;
        }
    }
}

/// The root of the repo or enrolled folder that holds `file` (symlinks resolved): the nearest root wins, so a nested repo owns its files.
pub fn repo_root_of(file: &Path) -> Option<PathBuf> {
    let real = real_path(&resolve(&std::env::current_dir().unwrap_or_default(), file));
    root_of_dir(real.parent().unwrap_or(&real))
}

/// Which hub repo does `cwd` belong to? None when unknown; then nothing is written.
pub fn resolve_repo(cwd: &Path) -> Option<RepoContext> {
    resolve_in(cwd, &mut false)
}

/// As `resolve_repo`; `unknown` is true only when the hub answered that it does not know the repo (not when it was down).
pub fn resolve_repo_answer(cwd: &Path) -> (Option<RepoContext>, bool) {
    let mut unknown = false;
    let ctx = resolve_in(cwd, &mut unknown);
    let unknown = ctx.is_none() && unknown;
    (ctx, unknown)
}

fn strip_credentials(origin: &str) -> String {
    // a user, password or token in the remote URL is dropped here, before anything sends, writes or prints it
    static CRED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^([a-z][a-z0-9+.-]*://)[^/]*@").unwrap()
    });
    CRED.replace(origin, "${1}").into_owned()
}

fn resolve_in(cwd: &Path, unknown: &mut bool) -> Option<RepoContext> {
    let folder = folder_root(cwd);
    let root = match &folder {
        Some(f) => f.clone(),
        None => PathBuf::from(
            git_quick(cwd, &["rev-parse", "--show-toplevel"], 1500).filter(|s| !s.is_empty())?,
        ),
    };
    let is_git = folder.is_none();
    let workdir = workdir_of(&root);
    let (branch, head, origin_out) = if is_git {
        std::thread::scope(|s| {
            let b = s.spawn(|| git(&root, &["rev-parse", "--abbrev-ref", "HEAD"]));
            let h = s.spawn(|| git(&root, &["rev-parse", "HEAD"]));
            let o = s.spawn(|| git(&root, &["config", "--get", "remote.origin.url"]));
            (
                b.join().ok().flatten(),
                h.join().ok().flatten(),
                o.join().ok().flatten(),
            )
        })
    } else {
        (None, None, None) // a folder has no git: no process is started
    };
    let origin = strip_credentials(&origin_out.unwrap_or_default());
    // a repo without a remote is known to the hub by the path of its main worktree (symlinks resolved), never by anything the hub could send back
    let real = identity_path(&root)
        .map(|r| main_worktree_root(&r))
        .unwrap_or_else(|_| root.clone());
    let make = |cfg: RepoConfig| RepoContext {
        root: root.clone(),
        workdir: workdir.clone(),
        git: is_git,
        branch: branch.clone().unwrap_or_default(),
        head: head.clone().unwrap_or_default(),
        cfg,
    };
    // a folder is identified by the hub and its cache alone; a ctxhub.json inside it names nobody
    let ensure_excluded = |root: &Path, workdir: &Path| {
        if is_git {
            ensure_git_excluded(root, workdir);
        }
    };

    if let Some(own) = if is_git {
        read_json(&root.join("ctxhub.json"))
    } else {
        None
    } {
        ensure_excluded(&root, &workdir);
        return Some(make(to_config(&own, &root, &origin)));
    }

    let cache_file = workdir.join("repo.json");
    let cached = read_json(&cache_file);
    // a cache that names another folder was copied or moved here: the hub must say who this folder is
    let usable = cached.as_ref().is_some_and(|c| {
        nonempty(c.get("project")).is_some()
            && nonempty(c.get("repo")).is_some()
            && (!c.contains_key("local_path")
                || c.get("local_path").and_then(Value::as_str) == real.to_str())
    });
    let cached_at = cached
        .as_ref()
        .and_then(|c| c.get("fetched_at")?.as_str())
        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
        .map(|t| t.timestamp_millis());
    if usable && cached_at.is_some_and(|at| chrono::Utc::now().timestamp_millis() - at < FRESH_MS) {
        ensure_excluded(&root, &workdir); // enrol wrote this cache; the first session start makes sure git ignores it
        return Some(make(to_config(cached.as_ref()?, &root, &origin)));
    }

    let mut answered = true; // every hub question got an answer (a 404 is an answer); false after a refusal or timeout
    let mut ask = |query: &str| {
        let r = hub_call(Method::Get, &format!("/api/repo?{query}"), None, 2000);
        if r.status.is_none_or(|s| s >= 500) {
            answered = false;
        }
        r.body
    };
    let by_path = |ask: &mut dyn FnMut(&str) -> Option<Value>| {
        ask(&format!(
            "path={}",
            encode_component(&real.to_string_lossy())
        ))
    };
    let mut found = if origin.is_empty() {
        by_path(&mut ask)
    } else {
        ask(&format!("origin={}", encode_component(&origin)))
    };
    // a repo enrolled by path that has since gained a remote: the cache remembers it, so ask by path too
    if found.is_none()
        && !origin.is_empty()
        && usable
        && nonempty(cached.as_ref()?.get("local_path")).is_some()
    {
        found = by_path(&mut ask);
    }
    if let Some(Value::Object(f)) = found
        .as_ref()
        .filter(|f| nonempty(f.get("project")).is_some() && nonempty(f.get("repo")).is_some())
    {
        let cfg = to_config(f, &root, &origin);
        let mut c = Map::new();
        c.insert("project".into(), json!(cfg.project));
        c.insert("repo".into(), json!(cfg.repo));
        if let Some(lp) = &cfg.local_path {
            c.insert("local_path".into(), json!(lp));
        }
        c.insert("conventions".into(), json!(cfg.conventions));
        c.insert("default_branch".into(), json!(cfg.default_branch));
        c.insert("exclude".into(), json!(cfg.exclude));
        c.insert("feature_regex".into(), json!(cfg.feature_regex));
        if let Some(c0) = read_config() {
            c.insert("server_url".into(), json!(c0.server_url));
        }
        c.insert(
            "fetched_at".into(),
            json!(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
        );
        let _ = write_atomic(
            &cache_file,
            &serde_json::to_string_pretty(&Value::Object(c)).ok()?,
        );
        ensure_excluded(&root, &workdir);
        return Some(make(cfg));
    }
    if !usable {
        *unknown = answered;
        return None;
    }
    ensure_excluded(&root, &workdir);
    Some(make(to_config(cached.as_ref()?, &root, &origin)))
}

/// The repo context from the cache file alone, at any age: no process, no hub call. For a root the session already resolved, when only
/// its name, workdir and kind are needed. None without a usable cache.
pub fn cached_context(root: &Path) -> Option<RepoContext> {
    let workdir = workdir_of(root);
    let cached = read_json(&workdir.join("repo.json"))?;
    nonempty(cached.get("project"))?;
    nonempty(cached.get("repo"))?;
    Some(RepoContext {
        root: root.to_path_buf(),
        workdir,
        git: root.join(".git").exists(),
        branch: String::new(),
        head: String::new(),
        cfg: to_config(&cached, root, ""),
    })
}
