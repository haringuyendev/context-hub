//! `ctxhub index setup`: ctxhub.json, the post-commit hook, info/exclude and the token. Port of engine/setup.ts.

use crate::git::{git, repo_name};
use anyhow::Result;
use ctxhub_core::config::config_dir;
use std::path::{Path, PathBuf};

/// The hook text of the Rust indexer (plugin/bin/post-commit of the Bun plugin is gone): `@CTXHUB@`, `@REPO@`, `@LOG@` are filled in at setup time.
const HOOK_TEMPLATE: &str = include_str!("../assets/post-commit");
const EXCLUDE_LINE: &str = ".ctxhub/";

pub struct SetupOptions {
    pub repo: PathBuf,
    pub project: Option<String>,
    pub server: Option<String>,
    pub token: Option<String>,
}

/// Single-quotes a value for sh (paths may contain spaces or quotes).
fn shq(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub fn token_file() -> PathBuf {
    config_dir().join("token")
}

fn absolute(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

/// A path git names relative to `root` (`--git-path`), as an absolute path.
pub fn git_path(root: &Path, path: &str) -> Result<PathBuf> {
    Ok(root.join(git(root, &["rev-parse", "--git-path", path])?.trim()))
}

pub fn default_branch(root: &Path) -> String {
    match git(root, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]) {
        Ok(s) => s.trim().strip_prefix("origin/").unwrap_or(s.trim()).to_string(),
        Err(_) => "main".into(),
    }
}

/// The hook for `root`: the template with this binary as `CTXHUB`, so it runs `ctxhub index run`, then `ctxhub index submit`.
pub fn hook_text(root: &Path) -> Result<String> {
    let exe = std::env::current_exe()?;
    let log = git(root, &["rev-parse", "--absolute-git-dir"])?;
    let log = Path::new(log.trim()).join("ctxhub.log");
    let value = |key: &str| match key {
        "@CTXHUB@" => exe.to_string_lossy().into_owned(),
        "@REPO@" => root.to_string_lossy().into_owned(),
        _ => log.to_string_lossy().into_owned(),
    };
    let re = regex::Regex::new("@(CTXHUB|REPO|LOG)@")?;
    Ok(re.replace_all(HOOK_TEMPLATE, |c: &regex::Captures| shq(&value(&c[0]))).into_owned())
}

fn save_token(token: &str) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let dir = config_dir();
    std::fs::create_dir_all(&dir)?;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    let file = token_file();
    // 0600 before any byte is written: an existing file is tightened first, a new one is created private.
    if file.exists() {
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))?;
    }
    let mut out = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&file)?;
    out.write_all(format!("{token}\n").as_bytes())?;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))?;
    println!("đã lưu token vào {}", file.display());
    Ok(())
}

/// Writes an executable hook file, creating its folder.
pub fn write_hook(file: &Path, text: &str) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(file, text)?;
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

/// The three git hooks Context Hub installs.
pub const HOOKS: [&str; 3] = ["post-commit", "post-merge", "post-rewrite"];
/// The line of the hook the Bun version wrote (plugin/bin/post-commit): it calls `bun <checkout>/engine/cli.ts`, which is gone.
const BUN_HOOK_MARK: &str = "\"ctxhub-index setup\" sinh ra từ plugin/bin/post-commit";

/// Whether the file is the hook text the Bun version wrote and nothing else: its mark line, a short script that starts with `#!/bin/sh`.
/// A hook of the user's, or one with their lines added, does not qualify and is left alone.
fn is_bun_hook(file: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(file) else { return false };
    text.starts_with("#!/bin/sh") && text.contains(BUN_HOOK_MARK) && text.lines().count() <= 12
}

/// Rewrites the hooks of `root` that the Bun version installed with the Rust template; returns their names. A hook of anyone else is untouched.
pub fn upgrade_bun_hooks(root: &Path) -> Result<Vec<&'static str>> {
    let text = hook_text(root)?;
    let mut upgraded = vec![];
    for name in HOOKS {
        let file = git_path(root, &format!("hooks/{name}"))?;
        if is_bun_hook(&file) {
            write_hook(&file, &text)?;
            upgraded.push(name);
        }
    }
    Ok(upgraded)
}

/// `ctxhub index setup`. Safe to run again.
pub fn setup(opts: SetupOptions) -> Result<i32> {
    let repo = absolute(&opts.repo);
    let root = match git(&repo, &["rev-parse", "--show-toplevel"]) {
        Ok(top) => PathBuf::from(top.trim()),
        Err(_) => {
            eprintln!("{} không phải repo git", repo.display());
            return Ok(1);
        }
    };
    let cfg_file = root.join("ctxhub.json");
    let has_config = cfg_file.exists();
    if !has_config && opts.project.is_none() {
        eprintln!("chưa có ctxhub.json: cần --project <slug> (và --server <url> nếu muốn)");
        return Ok(1);
    }

    if let Some(token) = &opts.token {
        save_token(token)?;
    }

    if has_config {
        println!("ctxhub.json đã có, giữ nguyên");
    } else {
        let mut cfg = serde_json::Map::new();
        cfg.insert("project".into(), opts.project.clone().unwrap_or_default().into());
        cfg.insert("repo".into(), repo_name(&root).into());
        cfg.insert("conventions".into(), "his-server".into());
        cfg.insert("default_branch".into(), default_branch(&root).into());
        if let Some(server) = &opts.server {
            cfg.insert("server_url".into(), server.clone().into());
        }
        std::fs::write(&cfg_file, serde_json::to_string_pretty(&cfg)? + "\n")?;
        println!("đã tạo ctxhub.json (chưa commit; team có thể commit file này để dùng chung cấu hình)");
    }

    let upgraded = upgrade_bun_hooks(&root)?;
    if !upgraded.is_empty() {
        println!("đã chuyển hook của bản Bun sang bản Rust: {}", upgraded.join(", "));
    }
    let hook = git_path(&root, "hooks/post-commit")?;
    let text = hook_text(&root)?;
    if upgraded.contains(&"post-commit") {
        // rewritten just now
    } else if hook.exists() {
        println!("đã có {}, không ghi đè. Muốn index sau mỗi commit thì thêm dòng nohup sau vào hook đó:", hook.display());
        let keep = regex::Regex::new(r"^(CTXHUB|REPO|LOG)=|^nohup ")?;
        println!("{}", text.lines().filter(|l| keep.is_match(l)).collect::<Vec<_>>().join("\n"));
    } else {
        write_hook(&hook, &text)?;
        println!("đã cài hook {}", hook.display());
    }

    exclude_workdir(&root)?;
    Ok(0)
}

/// Puts `.ctxhub/` into the repo's private exclude file (worktree-safe), once.
pub fn exclude_workdir(root: &Path) -> Result<()> {
    let exclude = git_path(root, "info/exclude")?;
    let current = std::fs::read_to_string(&exclude).unwrap_or_default();
    if !current.lines().any(|l| l.trim() == EXCLUDE_LINE) {
        if let Some(dir) = exclude.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let sep = if !current.is_empty() && !current.ends_with('\n') { "\n" } else { "" };
        std::fs::write(&exclude, format!("{current}{sep}{EXCLUDE_LINE}\n"))?;
    }
    Ok(())
}