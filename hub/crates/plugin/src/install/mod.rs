//! `ctxhub install codex|antigravity|plugin`: the installers of codex/install.ts and antigravity/install.ts (the commands they write now launch the ctxhub binary instead of
//! `bun ...`) and the copy of the binary into the plugin folder (plugin/bin/ctxhub) and `$HOME/.local/bin`.
//! Nothing here runs at hook time; it is a one-shot command line, so it may print and block.
pub mod antigravity;
pub mod codex;
pub mod plugin;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Writes `bytes` to `path` through a temp file in the same directory and a rename, so a reader never sees half a file; an existing file keeps its mode.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.tmp-{}", std::process::id()));
    let result = (|| {
        std::fs::write(&tmp, bytes)?;
        if let Ok(meta) = std::fs::metadata(path) {
            std::fs::set_permissions(&tmp, meta.permissions())?;
        }
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

const USAGE: &str = "cách dùng: ctxhub install codex install|uninstall --codex-home <thư mục>   (hoặc đặt CODEX_HOME)\n            ctxhub install antigravity build <thư mục tuyệt đối> | install | uninstall\n            ctxhub install plugin [--repo-root <thư mục có plugin/>]";

/// The path `p` made absolute against the current directory (the TS `resolve`).
fn absolute(p: &str) -> anyhow::Result<PathBuf> {
    let p = Path::new(p);
    Ok(if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()?.join(p)
    })
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

/// `ctxhub install <target> ...`: exit 0 done, 1 failed, 2 wrong usage.
pub fn cli(args: &[String]) -> ExitCode {
    match run(args) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("{e:#}");
            ExitCode::from(1)
        }
    }
}

fn usage() -> anyhow::Result<u8> {
    eprintln!("{USAGE}");
    Ok(2)
}

fn run(args: &[String]) -> anyhow::Result<u8> {
    let bin = std::env::current_exe()?;
    let rest = args.get(1..).unwrap_or(&[]);
    match args.first().map(String::as_str) {
        Some("codex") => {
            let action = rest.first().map(String::as_str);
            let given = flag(rest, "--codex-home")
                .or_else(|| std::env::var("CODEX_HOME").ok().filter(|v| !v.is_empty()));
            let (Some(action @ ("install" | "uninstall")), Some(given)) = (action, given) else {
                return usage();
            };
            let home = absolute(&given)?;
            if !home.exists() {
                eprintln!(
                    "{} không tồn tại; chạy codex một lần hoặc tạo thư mục trước.",
                    home.display()
                );
                return Ok(2);
            }
            if action == "install" {
                codex::install_from(&home, &codex::install_binary()?)?;
            } else {
                codex::uninstall(&home)?;
                println!("Đã gỡ Context Hub khỏi {}.", home.display());
            }
            Ok(0)
        }
        Some("antigravity") => match (rest.first().map(String::as_str), rest.get(1)) {
            (Some("build"), Some(dir)) => {
                let dest = absolute(dir)?;
                antigravity::build_plugin(&dest, &antigravity::install_binary()?)?;
                println!(
                    "Đã dựng plugin Context Hub cho Antigravity vào {} (chưa chạy agy).",
                    dest.display()
                );
                Ok(0)
            }
            (Some("install"), _) => {
                println!(
                    "{}",
                    antigravity::install_via_agy(&antigravity::install_binary()?)?
                );
                Ok(0)
            }
            (Some("uninstall"), _) => {
                println!("{}", antigravity::uninstall_via_agy()?);
                Ok(0)
            }
            _ => usage(),
        },
        Some("plugin") => {
            let repo_root = match flag(rest, "--repo-root") {
                Some(r) => absolute(&r)?,
                None => std::env::current_dir()?,
            };
            plugin::install(&repo_root, &bin)?;
            Ok(0)
        }
        _ => usage(),
    }
}
