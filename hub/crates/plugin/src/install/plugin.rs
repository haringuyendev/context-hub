//! `ctxhub install plugin`: puts the binary where the plugin launches it (`<repo>/plugin/bin/ctxhub`) and on the user's PATH
//! (`$HOME/.local/bin/ctxhub`). The copies are written beside the target and renamed over it, so a copy that is running is not cut in half.
use anyhow::{bail, Context, Result};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const NAME: &str = "ctxhub";

/// Copies `bin` into `<repo_root>/plugin/bin/ctxhub` and `$HOME/.local/bin/ctxhub`.
pub fn install(repo_root: &Path, bin: &Path) -> Result<()> {
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .context("HOME chưa đặt; không biết chép vào .local/bin ở đâu")?;
    install_to(repo_root, bin, Path::new(&home))
}

/// Like `install` with the home directory given. Nothing is written when `<repo_root>/plugin` is missing.
pub fn install_to(repo_root: &Path, bin: &Path, home: &Path) -> Result<()> {
    let plugin = repo_root.join("plugin");
    if !plugin.is_dir() {
        bail!(
            "{} không có thư mục plugin/; chạy từ gốc repo hoặc dùng --repo-root.",
            repo_root.display()
        );
    }
    for dest in [
        plugin.join("bin").join(NAME),
        home.join(".local").join("bin").join(NAME),
    ] {
        place(bin, &dest)?;
        println!("Đã chép {} vào {}.", NAME, dest.display());
    }
    Ok(())
}

fn place(src: &Path, dest: &Path) -> Result<()> {
    let dir = dest.parent().context("đích không có thư mục cha")?;
    std::fs::create_dir_all(dir).with_context(|| format!("không tạo được {}", dir.display()))?;
    if let (Ok(a), Ok(b)) = (std::fs::canonicalize(src), std::fs::canonicalize(dest)) {
        if a == b {
            return Ok(()); // already running from there
        }
    }
    let tmp = dir.join(format!(".{NAME}.tmp-{}", std::process::id()));
    let result = std::fs::copy(src, &tmp)
        .and_then(|_| std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)))
        .and_then(|_| std::fs::rename(&tmp, dest));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result.with_context(|| format!("không chép được {} vào {}", src.display(), dest.display()))
}
