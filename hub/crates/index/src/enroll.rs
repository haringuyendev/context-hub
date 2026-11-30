//! `ctxhub index enroll`: registers repos (and plain folders) with the hub and writes the plugin's cache. Port of engine/enroll.ts.

use crate::assemble::iso_now;
use crate::git::{git, repo_name};
use crate::http;
use crate::setup::{
    default_branch, exclude_workdir, git_path, hook_text, upgrade_bun_hooks, write_hook, HOOKS,
};
use crate::submit::{hub_url, read_token};
use anyhow::{anyhow, bail, Result};
use ctxhub_core::config::{
    config_dir, declared_conventions, declared_exclude, declared_feature_regex, default_exclude,
    default_feature_regex, workdir_of, Conventions,
};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(30);
const SCAN_LEVELS: usize = 3;
const SKIPPED_DIRS: [&str; 2] = [".git", "node_modules"];

pub struct EnrollOptions {
    pub project: String,
    pub repo: Option<PathBuf>,
    pub all: Option<PathBuf>,
    pub conventions: Option<Conventions>,
    pub git_hooks: bool,
    pub name: Option<String>,
    pub move_: bool,
}

struct Hub {
    url: String,
    token: String,
}

#[derive(Serialize)]
struct EnrolBody {
    project: String,
    repo: String,
    origin: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    local_path: Option<String>,
    conventions: Conventions,
    default_branch: String,
    exclude: Vec<String>,
    /// Only what ctxhub.json or repo.json declares (`""` is "off"); none leaves the hub's stored regex alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    feature_regex: Option<String>,
}

/// What the plugin reads from `<workdir>/repo.json`: the body without the origin, plus where the hub is and when it was asked.
#[derive(Serialize)]
struct Cached<'a> {
    project: &'a str,
    repo: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    local_path: &'a Option<String>,
    conventions: Conventions,
    default_branch: &'a str,
    exclude: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    feature_regex: Option<String>,
    server_url: &'a str,
    fetched_at: String,
}

/// `dir` itself when it is a git repo, then the repos below it, at most `SCAN_LEVELS` folders deep; a `.git` file (worktree) counts like a `.git` folder.
pub fn find_repos(dir: &Path) -> Vec<PathBuf> {
    fn walk(folder: &Path, level: usize, found: &mut Vec<PathBuf>) {
        let Ok(read) = std::fs::read_dir(folder) else {
            return;
        }; // unreadable folder: nothing to enrol there
        let mut names: Vec<String> = read
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !SKIPPED_DIRS.contains(&n.as_str()))
            .collect();
        names.sort();
        for name in names {
            let path = folder.join(&name);
            if path.join(".git").exists() {
                found.push(path);
            } else if level < SCAN_LEVELS {
                walk(&path, level + 1, found);
            }
        }
    }
    let mut found = if dir.join(".git").exists() {
        vec![dir.to_path_buf()]
    } else {
        vec![]
    };
    walk(dir, 1, &mut found);
    found
}

/// `url` without the user, password or token of a `scheme://userinfo@host/…` remote; other forms are returned as they are.
pub fn without_userinfo(url: &str) -> String {
    let re = regex::Regex::new(r"(?i)^([a-z][a-z0-9+.-]*://)[^/]*@").unwrap();
    re.replace(url, "${1}").into_owned()
}

/// The real path with the case the disk has, so two spellings of one folder are one repo.
fn identity_path(path: &Path) -> Result<PathBuf> {
    Ok(std::fs::canonicalize(path)?)
}

/// The top of the git work tree holding `path`; None when it is in none.
fn git_top(path: &Path) -> Option<PathBuf> {
    git(path, &["rev-parse", "--show-toplevel"])
        .ok()
        .map(|s| PathBuf::from(s.trim()))
}

/// The root of the main worktree of the repo at `root` (real path): `root` itself unless it is a linked worktree, then the folder
/// holding the shared `.git`, or the shared git directory for a bare repo. Same rule as `mainWorktreeRoot` in plugin/core/repo.ts.
fn main_worktree_root(root: &Path) -> Result<PathBuf> {
    let found = git(root, &["rev-parse", "--git-dir", "--git-common-dir"])
        .ok()
        .and_then(|out| {
            let mut dirs = out.trim().split('\n').map(|p| identity_path(&root.join(p)));
            Some((dirs.next()?.ok()?, dirs.next()?.ok()?))
        });
    match found {
        Some((git_dir, common)) if git_dir != common => {
            Ok(if common.file_name().is_some_and(|n| n == ".git") {
                common.parent().map(Path::to_path_buf).unwrap_or(common)
            } else {
                common
            })
        }
        _ => identity_path(root),
    }
}

/// The name the hub already has for the repo at `path`; None when it has none or cannot be asked.
fn enrolled_name(path: &str, hub: &Hub) -> Option<String> {
    let res = http::get(
        &format!("{}/api/repo", hub.url),
        &[("path", path)],
        &hub.token,
        TIMEOUT,
    )
    .ok()?;
    res.ok()
        .then(|| res.text("repo").filter(|r| !r.is_empty()).map(String::from))
        .flatten()
}

/// What the hub stores for a repo, as `GET /api/repo` answers it.
#[derive(Default, serde::Deserialize)]
struct Stored {
    conventions: Option<Conventions>,
    exclude: Option<Vec<String>>,
    feature_regex: Option<String>,
}

/// The values the hub stores for the repo of this origin (or, without one, this path); None when the hub does not know it (404).
/// Any other failure stops the enrolment: a default sent in its place would overwrite a stored convention.
fn stored_repo(origin: &str, local_path: Option<&str>, hub: &Hub) -> Result<Option<Stored>> {
    let query = match local_path {
        Some(p) if origin.is_empty() => ("path", p),
        _ => ("origin", origin),
    };
    let res = http::get(&format!("{}/api/repo", hub.url), &[query], &hub.token, TIMEOUT)
        .map_err(|e| anyhow!("không hỏi được hub {} cấu hình đã lưu của repo: {e}", hub.url))?;
    if res.status == 404 {
        return Ok(None);
    }
    if !res.ok() {
        bail!(
            "không hỏi được hub cấu hình đã lưu của repo: {} {}",
            res.status,
            res.text("reason").unwrap_or("")
        );
    }
    Ok(Some(
        res.body
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default(),
    ))
}

/// Sends the config to the hub; true when the hub created the repo.
fn post_repo(body: &EnrolBody, opts: &EnrollOptions, hub: &Hub) -> Result<bool> {
    let mut json = serde_json::to_value(body)?;
    if opts.move_ {
        json["move"] = true.into();
    }
    let res = http::post_json(
        &format!("{}/api/repos", hub.url),
        &json,
        &hub.token,
        TIMEOUT,
    )
    .map_err(|e| anyhow!("không kết nối được hub {}: {e}", hub.url))?;
    if !res.ok() {
        let status = ureq::http::StatusCode::from_u16(res.status)
            .ok()
            .and_then(|s| s.canonical_reason())
            .unwrap_or("");
        bail!(
            "hub từ chối: {} {}",
            res.status,
            res.text("reason").unwrap_or(status)
        );
    }
    Ok(res.body.as_ref().and_then(|b| b.get("created")) == Some(&true.into()))
}

/// The hub holds the configuration; this file is only the cache the plugin reads, so no ctxhub.json is written. Returns the workdir.
/// The regex is the declared one, else the hub's stored one when it is not the preset of the convention: the preset is
/// left out, so the cache never turns it into a declared value.
fn write_cache(root: &Path, body: &EnrolBody, stored_regex: Option<&str>, hub: &Hub) -> Result<PathBuf> {
    let workdir = workdir_of(root);
    std::fs::create_dir_all(&workdir)?;
    let feature_regex = body.feature_regex.clone().or_else(|| {
        stored_regex
            .filter(|r| *r != default_feature_regex(body.conventions))
            .map(String::from)
    });
    let cached = Cached {
        project: &body.project,
        repo: &body.repo,
        local_path: &body.local_path,
        conventions: body.conventions,
        default_branch: &body.default_branch,
        exclude: &body.exclude,
        feature_regex,
        server_url: &hub.url,
        fetched_at: iso_now(),
    };
    let file = workdir.join("repo.json");
    let partial = workdir.join(format!("repo.json.{}.tmp", std::process::id()));
    std::fs::write(&partial, serde_json::to_string_pretty(&cached)?)?;
    std::fs::rename(&partial, file)?;
    Ok(workdir)
}

/// Enrols a folder that is in no git repo, by its path, with the `folder` convention. No git hook, no `.gitignore`.
fn enroll_folder(
    path: &Path,
    top: Option<PathBuf>,
    opts: &EnrollOptions,
    hub: &Hub,
) -> Result<String> {
    if let Some(top) = top {
        bail!(
            "thư mục nằm trong repo git {}",
            identity_path(&top)?.display()
        );
    }
    if opts.conventions.is_some_and(|c| c != Conventions::Folder) {
        bail!("thư mục không phải repo git chỉ dùng quy ước folder");
    }
    let real = identity_path(path)?;
    let name = opts.name.clone().unwrap_or_else(|| {
        real.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    let body = EnrolBody {
        project: opts.project.clone(),
        repo: name.clone(),
        origin: String::new(),
        local_path: Some(real.to_string_lossy().into_owned()),
        conventions: Conventions::Folder,
        default_branch: "main".into(),
        exclude: default_exclude(Conventions::Folder),
        feature_regex: declared_feature_regex(&real)?,
    };
    let created = post_repo(&body, opts, hub)?;
    write_cache(&real, &body, None, hub)?;
    Ok(format!(
        "đã ghi danh {} -> {}/{name} ({}, folder)",
        real.display(),
        opts.project,
        if created { "mới" } else { "cập nhật" }
    ))
}

fn enroll_one(path: &Path, opts: &EnrollOptions, hub: &Hub) -> Result<String> {
    if !path.is_dir() {
        bail!("không phải thư mục");
    }
    let top = git_top(path);
    // a git repo is enrolled at its top; a folder under a repo is refused; anywhere else it is a folder
    let root = match top {
        Some(t) if identity_path(&t)? == identity_path(path)? => t,
        top => return enroll_folder(path, top, opts, hub),
    };
    if git(&root, &["rev-parse", "--verify", "HEAD"]).is_err() {
        bail!("chưa có commit");
    }
    // a token in the remote URL never leaves this machine
    let origin = without_userinfo(
        git(&root, &["config", "--get", "remote.origin.url"])
            .unwrap_or_default()
            .trim(),
    );
    // No remote: the hub knows this repo by the real path of its main worktree, on this machine and at this location only.
    // A linked worktree is the same repo as its main worktree, so it takes the name already enrolled for it.
    let local_path = if origin.is_empty() {
        Some(main_worktree_root(&root)?)
    } else {
        None
    };
    let linked = match &local_path {
        Some(p) => *p != identity_path(&root)?,
        None => false,
    };
    let name = match (&opts.name, &local_path) {
        (Some(n), _) => n.clone(),
        (None, Some(p)) if linked => {
            enrolled_name(&p.to_string_lossy(), hub).unwrap_or_else(|| repo_name(p))
        }
        _ => repo_name(&root),
    };
    let local_path = local_path.map(|p| p.to_string_lossy().into_owned());
    // conventions: the flag, else ctxhub.json, else the cache, else what the hub stores, else the default;
    // exclude: ctxhub.json, else the cache, else what the hub stores, else the default of that convention.
    // The hub is asked only when something is not declared here, so a fresh clone never sends this machine's default
    // over a stored his-server; a hub that cannot answer stops the enrolment (see stored_repo).
    let declared = match opts.conventions {
        Some(c) => Some(c),
        None => declared_conventions(&root)?,
    };
    let declared_excl = declared_exclude(&root)?;
    let stored = if declared.is_none() || declared_excl.is_none() {
        stored_repo(&origin, local_path.as_deref(), hub)?.unwrap_or_default()
    } else {
        Stored::default()
    };
    let conventions = declared.or(stored.conventions).unwrap_or_default();
    let exclude = declared_excl
        .or(stored.exclude)
        .unwrap_or_else(|| default_exclude(conventions));
    let stored_regex = stored.feature_regex;
    let feature_regex = declared_feature_regex(&root)?;
    let body = EnrolBody {
        project: opts.project.clone(),
        repo: name.clone(),
        origin,
        local_path,
        conventions,
        default_branch: default_branch(&root),
        exclude,
        feature_regex,
    };
    let created = post_repo(&body, opts, hub)?;
    let workdir = write_cache(&root, &body, stored_regex.as_deref(), hub)?;
    if workdir.strip_prefix(&root).is_ok() {
        exclude_workdir(&root)?; // a workdir outside the repo needs no exclude
    }

    let conv = serde_json::to_value(conventions)?;
    let mut parts = vec![format!(
        "đã ghi danh {} -> {}/{name} ({}, {})",
        root.display(),
        opts.project,
        if created { "mới" } else { "cập nhật" },
        conv.as_str().unwrap_or_default()
    )];
    if opts.git_hooks {
        // the hooks the Bun version installed call a program that is gone: with --git-hooks they are rewritten, without it nothing in .git changes
        let upgraded = upgrade_bun_hooks(&root)?;
        if !upgraded.is_empty() {
            parts.push(format!(
                "hook của bản Bun chuyển sang bản Rust: {}",
                upgraded.join(", ")
            ));
        }
        parts.push(install_hooks(&root)?);
    }
    Ok(parts.join("; "))
}

/// Installs the three git hooks; a hook that already exists is left as it is.
fn install_hooks(root: &Path) -> Result<String> {
    let text = hook_text(root)?;
    let (mut installed, mut kept) = (vec![], vec![]);
    for name in HOOKS {
        let file = git_path(root, &format!("hooks/{name}"))?;
        if file.exists() {
            kept.push(name);
            continue;
        }
        write_hook(&file, &text)?;
        installed.push(name);
    }
    let installed = if installed.is_empty() {
        "không".to_string()
    } else {
        installed.join(", ")
    };
    Ok(format!(
        "hook cài: {installed}{}",
        if kept.is_empty() {
            String::new()
        } else {
            format!("; giữ nguyên: {}", kept.join(", "))
        }
    ))
}

/// `ctxhub index enroll`: one line per repo; 0 when every repo was enrolled, 1 when any failed or none was found.
pub fn enroll(opts: EnrollOptions) -> Result<i32> {
    let (Some(token), Some(url)) = (read_token(), hub_url()) else {
        eprintln!(
            "thiếu token hoặc địa chỉ hub: chạy \"ctxhub admin init\" hoặc đặt CTXHUB_URL và CTXHUB_TOKEN (cấu hình ở {})",
            config_dir().display()
        );
        return Ok(1);
    };
    let hub = Hub { url, token };
    let paths = match (&opts.all, &opts.repo) {
        (Some(all), _) => {
            let all = std::path::absolute(all)?;
            let found = find_repos(&all);
            if found.is_empty() {
                eprintln!(
                    "không có repo git nào dưới {} (quét tới {SCAN_LEVELS} cấp)",
                    all.display()
                );
                return Ok(1);
            }
            found
        }
        (None, Some(repo)) => vec![std::path::absolute(repo)?],
        (None, None) => bail!("enroll needs --repo or --all"),
    };

    let mut failed = 0;
    for path in paths {
        match enroll_one(&path, &opts, &hub) {
            Ok(line) => println!("{line}"),
            Err(e) => {
                failed += 1;
                eprintln!("lỗi {}: {e}", path.display());
            }
        }
    }
    Ok(if failed == 0 { 0 } else { 1 })
}
