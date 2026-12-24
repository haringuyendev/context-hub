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

/// The branch the hub reads when none is asked for: origin's HEAD; without one (no remote yet, or a remote added after cloning), a local
/// `main` or `master`, else the branch checked out now, else "main".
pub fn default_branch(root: &Path) -> String {
    if let Ok(s) = git(
        root,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    ) {
        return s
            .trim()
            .strip_prefix("origin/")
            .unwrap_or(s.trim())
            .to_string();
    }
    for b in ["main", "master"] {
        if git(
            root,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("refs/heads/{b}"),
            ],
        )
        .is_ok()
        {
            return b.into();
        }
    }
    match git(root, &["symbolic-ref", "--short", "HEAD"]) {
        Ok(s) if !s.trim().is_empty() => s.trim().to_string(),
        _ => "main".into(),
    }
}

/// The binary a hook runs (shared with `install codex`): see [ctxhub_core::config::installed_binary].
fn hook_binary() -> Result<PathBuf> {
    ctxhub_core::config::installed_binary()
}

/// The hook for `root`: the template with this binary as `CTXHUB`, so it runs `ctxhub index run`, then `ctxhub index submit`.
pub fn hook_text(root: &Path) -> Result<String> {
    let exe = hook_binary()?;
    let log = git(root, &["rev-parse", "--absolute-git-dir"])?;
    let log = Path::new(log.trim()).join("ctxhub.log");
    let value = |key: &str| match key {
        "@CTXHUB@" => exe.to_string_lossy().into_owned(),
        "@REPO@" => root.to_string_lossy().into_owned(),
        _ => log.to_string_lossy().into_owned(),
    };
    let re = regex::Regex::new("@(CTXHUB|REPO|LOG)@")?;
    Ok(re
        .replace_all(HOOK_TEMPLATE, |c: &regex::Captures| shq(&value(&c[0])))
        .into_owned())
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
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&file)?;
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

/// The hook text of the Bun version (plugin/bin/post-commit of v0.6.0-bun), 9 lines: lines 1 to 3 and 8 and 9 are fixed text, lines 4 to 7 set
/// BUN, CLI, REPO and LOG to one single-quoted value each.
const BUN_HOOK_FIXED: [(usize, &str); 5] = [
    (0, "#!/bin/sh"),
    (1, "# context-hub: sau mỗi commit, index repo rồi nộp lên hub, chạy nền nên commit không phải chờ."),
    (2, "# Do \"ctxhub-index setup\" sinh ra từ plugin/bin/post-commit; kết quả ghi vào file LOG."),
    (7, "nohup sh -c '\"$0\" \"$1\" run --repo \"$2\" && \"$0\" \"$1\" submit --repo \"$2\"' \"$BUN\" \"$CLI\" \"$REPO\" >>\"$LOG\" 2>&1 </dev/null &"),
    (8, "exit 0"),
];
const BUN_HOOK_VARS: [&str; 4] = ["BUN", "CLI", "REPO", "LOG"];

/// Whether the file is exactly the hook the Bun version wrote (its template with the four values filled in) and nothing else: one line more or
/// less, or any line changed, and it is somebody's hook and is left alone.
fn is_bun_hook(file: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(file) else {
        return false;
    };
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() != 9 || !BUN_HOOK_FIXED.iter().all(|(i, want)| lines[*i] == *want) {
        return false;
    }
    let value = regex::Regex::new(r"^[A-Z]+='(?:[^']|'\\'')*'$").expect("static pattern");
    BUN_HOOK_VARS.iter().enumerate().all(|(n, name)| {
        lines[3 + n].starts_with(&format!("{name}=")) && value.is_match(lines[3 + n])
    })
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
        cfg.insert(
            "project".into(),
            opts.project.clone().unwrap_or_default().into(),
        );
        cfg.insert("repo".into(), repo_name(&root).into());
        // the convention the repo already resolves to (its enrolment cache, else the default), so this file never
        // replaces a stored his-server with generic
        cfg.insert(
            "conventions".into(),
            serde_json::to_value(ctxhub_core::config::load_repo_config(&root)?.conventions)?,
        );
        cfg.insert("default_branch".into(), default_branch(&root).into());
        if let Some(server) = &opts.server {
            cfg.insert("server_url".into(), server.clone().into());
        }
        std::fs::write(&cfg_file, serde_json::to_string_pretty(&cfg)? + "\n")?;
        println!(
            "đã tạo ctxhub.json (chưa commit; team có thể commit file này để dùng chung cấu hình)"
        );
    }

    let upgraded = upgrade_bun_hooks(&root)?;
    if !upgraded.is_empty() {
        println!(
            "đã chuyển hook của bản Bun sang bản Rust: {}",
            upgraded.join(", ")
        );
    }
    let hook = git_path(&root, "hooks/post-commit")?;
    let text = hook_text(&root)?;
    if upgraded.contains(&"post-commit") {
        // rewritten just now
    } else if hook.exists() {
        println!("đã có {}, không ghi đè. Muốn index sau mỗi commit thì thêm dòng nohup sau vào hook đó:", hook.display());
        let keep = regex::Regex::new(r"^(CTXHUB|REPO|LOG)=|^nohup ")?;
        println!(
            "{}",
            text.lines()
                .filter(|l| keep.is_match(l))
                .collect::<Vec<_>>()
                .join("\n")
        );
    } else {
        write_hook(&hook, &text)?;
        println!("đã cài hook {}", hook.display());
    }

    exclude_workdir(&root)?;
    Ok(0)
}

/// Puts `.ctxhub/` into the repo's private exclude file (worktree-safe), once: a repo may still hold that folder from an earlier version.
pub fn exclude_workdir(root: &Path) -> Result<()> {
    let exclude = git_path(root, "info/exclude")?;
    let current = std::fs::read_to_string(&exclude).unwrap_or_default();
    if !current.lines().any(|l| l.trim() == EXCLUDE_LINE) {
        if let Some(dir) = exclude.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let sep = if !current.is_empty() && !current.ends_with('\n') {
            "\n"
        } else {
            ""
        };
        std::fs::write(&exclude, format!("{current}{sep}{EXCLUDE_LINE}\n"))?;
    }
    Ok(())
}
