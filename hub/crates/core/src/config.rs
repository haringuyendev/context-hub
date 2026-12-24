//! Repo config (`ctxhub.json`, mirrors engine/config.ts) and client config (`<CTXHUB_CONFIG_DIR>/config.json` + `token`).
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// A repo that declares nothing is `Generic`; `HisServer` is only a preset a repo declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Conventions {
    HisServer,
    #[default]
    Generic,
    Folder,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CtxhubConfig {
    pub project: String,
    pub repo: String,
    pub conventions: Conventions,
    pub default_branch: String,
    pub exclude: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_url: Option<String>,
}

const DEFAULT_EXCLUDE: [&str; 10] = [
    ".env*",
    "*.pem",
    "*.key",
    "appsettings.*.json",
    "Deploy/Data/**",
    "bin/**",
    "obj/**",
    ".gitnexus/**",
    ".git/**",
    "node_modules/**",
];
const GENERIC_EXTRA: [&str; 4] = ["dist/**", "build/**", ".next/**", "coverage/**"];

/// A folder has no .gitignore to lean on, so this list is its only filter; `.ctxhub/` is the workdir of earlier versions.
pub fn default_exclude(conventions: Conventions) -> Vec<String> {
    let mut v: Vec<String> = DEFAULT_EXCLUDE.iter().map(|s| s.to_string()).collect();
    if conventions != Conventions::HisServer {
        v.extend(GENERIC_EXTRA.iter().map(|s| s.to_string()));
    }
    if conventions == Conventions::Folder {
        v.push(".ctxhub/**".into());
    }
    v
}

#[derive(Default)]
struct Fields {
    project: Option<String>,
    repo: Option<String>,
    conventions: Option<Conventions>,
    default_branch: Option<String>,
    exclude: Option<Vec<String>>,
    server_url: Option<String>,
}

fn string_field(
    obj: &Map<String, Value>,
    key: &str,
    label: &str,
    strict: bool,
) -> Result<Option<String>> {
    match obj.get(key) {
        None => Ok(None),
        Some(Value::String(s)) if !s.is_empty() => Ok(Some(s.clone())),
        Some(_) if strict => bail!("{label}: \"{key}\" must be a non-empty string"),
        Some(_) => Ok(None),
    }
}

/// Fields of one config file. `ctxhub.json` (strict) fails on any problem; `<workdir>/repo.json` is a
/// cache, so it is lenient: unreadable or malformed content is ignored.
fn read_fields(file: &Path, label: &str, strict: bool) -> Result<Fields> {
    if !file.exists() {
        return Ok(Fields::default());
    }
    let parsed = std::fs::read_to_string(file)
        .map_err(|e| anyhow!(e))
        .and_then(|t| serde_json::from_str::<Value>(&t).map_err(|e| anyhow!(e)));
    let raw = match parsed {
        Ok(v) => v,
        Err(e) if strict => bail!("{label}: invalid JSON ({e})"),
        Err(_) => return Ok(Fields::default()),
    };
    let Value::Object(obj) = raw else {
        if strict {
            bail!("{label}: expected a JSON object");
        }
        return Ok(Fields::default());
    };
    let mut f = Fields {
        project: string_field(&obj, "project", label, strict)?,
        repo: string_field(&obj, "repo", label, strict)?,
        default_branch: string_field(&obj, "default_branch", label, strict)?,
        server_url: string_field(&obj, "server_url", label, strict)?,
        ..Fields::default()
    };
    if let Some(c) = obj.get("conventions") {
        match c.as_str() {
            Some("his-server") => f.conventions = Some(Conventions::HisServer),
            Some("generic") => f.conventions = Some(Conventions::Generic),
            Some("folder") => f.conventions = Some(Conventions::Folder),
            _ if strict => bail!("{label}: unsupported conventions {c}"),
            _ => {}
        }
    }
    if let Some(e) = obj.get("exclude") {
        let list: Option<Vec<String>> = e
            .as_array()
            .and_then(|a| a.iter().map(|x| x.as_str().map(String::from)).collect());
        match list {
            Some(l) => f.exclude = Some(l),
            None if strict => bail!("{label}: \"exclude\" must be an array of strings"),
            None => {}
        }
    }
    Ok(f)
}

fn workdir_override() -> Option<PathBuf> {
    std::env::var_os("CTXHUB_WORKDIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// `CTXHUB_WORKDIR` is set: every root shares that one directory.
pub fn workdir_overridden() -> bool {
    workdir_override().is_some()
}

/// `CTXHUB_HOME`, default `~/.ctxhub`: the user's folder for the state of every project.
pub fn state_home() -> PathBuf {
    match std::env::var_os("CTXHUB_HOME") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join(".ctxhub"),
    }
}

/// `<state_home>/projects/<16 hex digits>` for a root given by its real path; touches no disk.
pub fn project_dir_of(real_root: &Path) -> PathBuf {
    use sha2::{Digest, Sha256};
    use std::os::unix::ffi::OsStrExt;
    let hash = Sha256::digest(real_root.as_os_str().as_bytes());
    let name: String = hash.iter().take(8).map(|b| format!("{b:02x}")).collect();
    state_home().join("projects").join(name)
}

/// All state of one root lives here: `CTXHUB_WORKDIR`, default `project_dir_of` its real path, so each worktree has its own. A root that
/// still has the `.ctxhub/` of an earlier version, and no directory here yet, has its data copied first (`adopt_legacy`).
pub fn workdir_of(repo_root: &Path) -> PathBuf {
    if let Some(dir) = workdir_override() {
        return dir;
    }
    let abs = std::path::absolute(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let real = abs.canonicalize().unwrap_or(abs);
    let dir = project_dir_of(&real);
    let legacy = real.join(".ctxhub");
    if dir.exists() || !has_legacy_data(&legacy) || adopt_legacy(&legacy, &dir).is_ok() {
        return dir;
    }
    // another process may have finished the same copy; otherwise nothing could be copied and the old place still holds the data
    if dir.exists() {
        dir
    } else {
        legacy
    }
}

/// Creates a workdir; `projects/` is private to the user, as it holds what was asked in any folder.
pub fn make_workdir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    if let Some(parent) = dir
        .parent()
        .filter(|p| **p == state_home().join("projects"))
    {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
    }
    std::fs::create_dir_all(dir)
}

/// What an in-repo `.ctxhub/` held that cannot be made again. The parse cache is left out: the next index run rebuilds it.
const LEGACY_FILES: [&str; 8] = [
    "repo.json",
    "index.json.gz",
    "index.meta.json",
    "last-index.json",
    "last-note",
    "session-outbox.jsonl",
    "summary.md",
    "ctxhub.log",
];
const LEGACY_DIRS: [&str; 3] = ["sessions", "outbox", "notes"];

/// `~/.ctxhub` is the state home, not the old workdir of the home folder.
fn has_legacy_data(legacy: &Path) -> bool {
    let is_home = || match (legacy.canonicalize(), state_home().canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    std::fs::symlink_metadata(legacy).is_ok_and(|m| m.is_dir())
        && LEGACY_FILES
            .iter()
            .chain(&LEGACY_DIRS)
            .any(|n| legacy.join(n).exists())
        && !is_home()
}

/// A regular file with its modification time (the newest journal is picked by it); anything else, a symlink too, is skipped.
fn copy_file(from: &Path, to: &Path) -> std::io::Result<()> {
    let meta = match std::fs::symlink_metadata(from) {
        Ok(m) if m.is_file() => m,
        Ok(_) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    std::fs::copy(from, to)?;
    if let Ok(at) = meta.modified() {
        let _ = std::fs::File::options()
            .append(true)
            .open(to)
            .and_then(|f| f.set_modified(at));
    }
    Ok(())
}

/// Copies the data of `legacy` to `dir`: into a directory beside it, then renamed, so a reader never sees half a copy and of two
/// processes one wins. The old directory is only read.
fn adopt_legacy(legacy: &Path, dir: &Path) -> std::io::Result<()> {
    static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let partial = dir.with_extension(format!("{}-{n}.tmp", std::process::id()));
    make_workdir(&partial)?;
    let copied = (|| {
        for name in LEGACY_FILES {
            copy_file(&legacy.join(name), &partial.join(name))?;
        }
        for name in LEGACY_DIRS {
            let from = legacy.join(name);
            if !std::fs::symlink_metadata(&from).is_ok_and(|m| m.is_dir()) {
                continue;
            }
            std::fs::create_dir(partial.join(name))?;
            for entry in std::fs::read_dir(&from)? {
                let file = entry?.file_name();
                let text = file.to_string_lossy();
                if !text.ends_with(".lock") && !text.ends_with(".tmp") {
                    copy_file(&from.join(&file), &partial.join(name).join(&file))?;
                }
            }
        }
        std::fs::rename(&partial, dir)
    })();
    if copied.is_err() {
        let _ = std::fs::remove_dir_all(&partial);
    }
    copied
}

/// The enrolment cache of a directory given by its real path, when it has one: in its workdir, else in the `.ctxhub/` of an earlier version.
pub fn repo_cache_of(real_dir: &Path) -> Option<PathBuf> {
    [project_dir_of(real_dir), real_dir.join(".ctxhub")]
        .into_iter()
        .map(|d| d.join("repo.json"))
        .find(|f| f.exists())
}

/// The repo name the user or the enrollment chose: `ctxhub.json` first, then `<workdir>/repo.json`.
pub fn configured_repo_name(root: &Path) -> Result<Option<String>> {
    let user = read_fields(&root.join("ctxhub.json"), "ctxhub.json", true)?;
    if user.repo.is_some() {
        return Ok(user.repo);
    }
    Ok(read_fields(&workdir_of(root).join("repo.json"), "repo.json", false)?.repo)
}

/// The conventions a repo declares, `ctxhub.json` first, then `<workdir>/repo.json`; None when neither says.
pub fn declared_conventions(root: &Path) -> Result<Option<Conventions>> {
    let user = read_fields(&root.join("ctxhub.json"), "ctxhub.json", true)?;
    if user.conventions.is_some() {
        return Ok(user.conventions);
    }
    Ok(read_fields(&workdir_of(root).join("repo.json"), "repo.json", false)?.conventions)
}

/// The `exclude` a repo declares, `ctxhub.json` first, then `<workdir>/repo.json`; None when neither says.
pub fn declared_exclude(root: &Path) -> Result<Option<Vec<String>>> {
    let user = read_fields(&root.join("ctxhub.json"), "ctxhub.json", true)?;
    if user.exclude.is_some() {
        return Ok(user.exclude);
    }
    Ok(read_fields(&workdir_of(root).join("repo.json"), "repo.json", false)?.exclude)
}

/// Layers `ctxhub.json` in `root` over `<workdir>/repo.json` over the defaults.
/// Without either file the conventions are `Conventions::default()` (`generic`).
pub fn load_repo_config(root: &Path) -> Result<CtxhubConfig> {
    let abs = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
    let name = abs
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let user = read_fields(&root.join("ctxhub.json"), "ctxhub.json", true)?;
    let cached = read_fields(&workdir_of(root).join("repo.json"), "repo.json", false)?;
    let conventions = user.conventions.or(cached.conventions).unwrap_or_default();
    Ok(CtxhubConfig {
        project: user
            .project
            .or(cached.project)
            .unwrap_or_else(|| name.clone()),
        repo: user.repo.or(cached.repo).unwrap_or(name),
        conventions,
        default_branch: user
            .default_branch
            .or(cached.default_branch)
            .unwrap_or_else(|| "main".into()),
        exclude: user
            .exclude
            .or(cached.exclude)
            .unwrap_or_else(|| default_exclude(conventions)),
        server_url: user.server_url.or(cached.server_url),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientConfig {
    pub server: String,
    pub token: String,
    pub fetch_allow: Vec<String>,
    pub sandbox: Option<bool>,
}

/// Bare host names only: lower-case, trailing dot removed; entries with a scheme, port, path or non-string are dropped.
pub fn normalize_fetch_allow(list: &[Value]) -> Vec<String> {
    let valid = |h: &str| {
        let b = h.as_bytes();
        let edge = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
        !b.is_empty()
            && edge(b[0])
            && edge(b[b.len() - 1])
            && b.iter()
                .all(|&c| edge(c) || c == b'.' || c == b'_' || c == b'-')
    };
    list.iter()
        .filter_map(Value::as_str)
        .map(|h| h.trim().to_lowercase().trim_end_matches('.').to_string())
        .filter(|h| valid(h))
        .collect()
}

/// Reads `<dir>/config.json` (`server_url`, optional `fetch_allow`), the token and `CTXHUB_SANDBOX`.
pub fn load_client_config(dir: &Path) -> Result<ClientConfig> {
    load_client_config_with(dir, &|k| std::env::var(k).ok())
}

/// `env` lookup is injected so tests need not touch the process environment.
/// Token precedence as plugin/core/config.ts: `CTXHUB_TOKEN` (trimmed, non-empty), else the `token` file.
pub fn load_client_config_with(
    dir: &Path,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<ClientConfig> {
    let file = dir.join("config.json");
    let raw: Value = serde_json::from_str(
        &std::fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?,
    )
    .with_context(|| format!("parsing {}", file.display()))?;
    let server = raw
        .get("server_url")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("{}: missing server_url", file.display()))?;
    let token = match env("CTXHUB_TOKEN")
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
    {
        Some(t) => t,
        None => std::fs::read_to_string(dir.join("token"))
            .map(|t| t.trim().to_string())
            .unwrap_or_default(),
    };
    Ok(ClientConfig {
        server: server.to_string(),
        token,
        fetch_allow: raw
            .get("fetch_allow")
            .and_then(Value::as_array)
            .map(|a| normalize_fetch_allow(a))
            .unwrap_or_default(),
        // an explicit `CTXHUB_SANDBOX` setting; the full decision, with the repo's files, is `sandbox_on`
        sandbox: match env("CTXHUB_SANDBOX").as_deref() {
            Some("0") => Some(false),
            Some("force") => Some(true),
            _ => None,
        },
    })
}

/// `CTXHUB_CONFIG_DIR`, default `~/.config/ctxhub`.
pub fn config_dir() -> PathBuf {
    match std::env::var_os("CTXHUB_CONFIG_DIR") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join(".config")
            .join("ctxhub"),
    }
}

/// Opens `<dir>/server.lock` (the directory made 0700 when missing, the file 0600), the lock held by whoever starts the local server
/// (plugin `ensure_server`) and by `ctxhub admin migrate` for its whole run, so neither runs while the other does. Not locked yet.
pub fn open_server_lock(dir: &Path) -> Result<std::fs::File> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| format!("create {}", dir.display()))?;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(dir.join("server.lock"))
        .context("open server.lock")
}

/// The Claude Code user settings file `admin init` edits: CLAUDE_SETTINGS_PATH, else settings.json in CLAUDE_CONFIG_DIR (the folder Claude
/// Code itself uses when set), else ~/.claude/settings.json. An empty variable counts as unset.
pub fn claude_settings_path(env: &dyn Fn(&str) -> Option<String>, home: &Path) -> PathBuf {
    let set = |k: &str| env(k).filter(|v| !v.is_empty());
    if let Some(p) = set("CLAUDE_SETTINGS_PATH") {
        return PathBuf::from(p);
    }
    if let Some(d) = set("CLAUDE_CONFIG_DIR") {
        return Path::new(&d).join("settings.json");
    }
    home.join(".claude").join("settings.json")
}

/// Every user-level settings file whose permission rules count: CLAUDE_SETTINGS_PATH, $CLAUDE_CONFIG_DIR/settings.json and
/// ~/.claude/settings.json, the ones whose variable is set, in that order, without repeats. Missing files are the caller's to skip.
pub fn claude_user_settings_files(
    env: &dyn Fn(&str) -> Option<String>,
    home: &Path,
) -> Vec<PathBuf> {
    let set = |k: &str| env(k).filter(|v| !v.is_empty());
    let mut files: Vec<PathBuf> = Vec::new();
    let candidates = [
        set("CLAUDE_SETTINGS_PATH").map(PathBuf::from),
        set("CLAUDE_CONFIG_DIR").map(|d| Path::new(&d).join("settings.json")),
        Some(home.join(".claude").join("settings.json")),
    ];
    for f in candidates.into_iter().flatten() {
        if !files.contains(&f) {
            files.push(f);
        }
    }
    files
}

/// The ctxhub binary that hooks and agent configs should launch: `$HOME/.local/bin/ctxhub` when that file exists and is executable (a path
/// that outlives a checkout or a build folder; `ctxhub install plugin` puts the binary there), else the binary running now.
pub fn installed_binary() -> Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        let pinned = Path::new(&home).join(".local").join("bin").join("ctxhub");
        if std::fs::metadata(&pinned)
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        {
            return Ok(pinned);
        }
    }
    Ok(std::env::current_exe()?)
}

fn read_json(file: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

/// True when `file` (a Claude settings.json) enables a plugin whose key starts with `context-mode@`.
fn context_mode_on(file: &Path) -> bool {
    read_json(file)
        .and_then(|v| v.get("enabledPlugins").and_then(Value::as_object).cloned())
        .is_some_and(|p| {
            p.iter()
                .any(|(k, v)| k.starts_with("context-mode@") && v == &Value::Bool(true))
        })
}

/// The nearest directory at or above `dir` with a `.git` entry or an enrolment cache (`repo_cache_of`).
pub fn root_of_dir(dir: &Path) -> Option<PathBuf> {
    let start = std::path::absolute(dir).ok()?;
    let mut d = start.canonicalize().unwrap_or(start);
    loop {
        if d.join(".git").exists() || repo_cache_of(&d).is_some() {
            return Some(d);
        }
        if !d.pop() {
            return None;
        }
    }
}

/// Whether the output sandbox is on; same order as plugin/core/sandbox-config.ts: env `CTXHUB_SANDBOX=0` off,
/// `force` on, repo `ctxhub.json` `"sandbox": false` off, context-mode enabled in a settings file off, else on.
pub fn sandbox_on(cwd: &Path, env: &dyn Fn(&str) -> Option<String>, home: &Path) -> bool {
    match env("CTXHUB_SANDBOX").as_deref() {
        Some("0") => return false,
        Some("force") => return true,
        _ => {}
    }
    let root = root_of_dir(cwd);
    if let Some(r) = &root {
        if read_json(&r.join("ctxhub.json")).and_then(|v| v.get("sandbox").cloned())
            == Some(Value::Bool(false))
        {
            return false;
        }
    }
    let mut files = vec![home.join(".claude").join("settings.json")];
    if let Some(r) = &root {
        files.push(r.join(".claude").join("settings.json"));
        files.push(r.join(".claude").join("settings.local.json"));
    }
    !files.iter().any(|f| context_mode_on(f))
}
