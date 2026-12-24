//! Backup and restore of a hub's data directory (backup and restore of src/local.ts). The archive is one 0600 `.tar.gz` holding
//! `hub.sqlite` and the `submissions/` folder; `tar` does the packing, as in the Bun hub.
use crate::auth::rotate_token;
use crate::Store;
use anyhow::{anyhow, bail, Context, Result};
use rusqlite::{Connection, OpenFlags};
use std::ffi::OsStr;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

const DB_FILE: &str = "hub.sqlite";
const PAYLOADS: &str = "submissions";

/// `path.resolve`: absolute (against the working directory) with `.` and `..` folded, symlinks left alone.
pub fn resolve(path: &Path) -> PathBuf {
    let full = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut out = PathBuf::new();
    for part in full.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Runs `tar`; Ok((stdout, stderr)) on exit 0, otherwise the trimmed stderr as the error.
fn tar(args: &[&OsStr]) -> Result<String, String> {
    let out = Command::new("tar")
        .args(args)
        .env("COPYFILE_DISABLE", "1")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("không chạy được tar: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let to = dst.join(entry.file_name());
        if std::fs::metadata(entry.path())?.is_dir() {
            copy_tree(&entry.path(), &to)?;
        } else {
            std::fs::copy(entry.path(), &to)?;
        }
    }
    Ok(())
}

/// One 0600 `.tar.gz` holding a consistent snapshot of `hub.sqlite` and the `submissions/` folder. Safe while the server runs: the db is read
/// through `VACUUM INTO` (a single read transaction), then the payload folder is copied, so every row in the snapshot has its files in the copy.
pub fn backup(data_dir: &Path, out_file: &Path) -> Result<()> {
    let data = resolve(data_dir);
    let out = resolve(out_file);
    if out.starts_with(&data) {
        bail!(
            "file sao lưu không được nằm trong thư mục dữ liệu {}",
            data.display()
        );
    }
    if !data.join(DB_FILE).exists() {
        bail!("không có {DB_FILE} trong {}", data.display());
    }
    let stage = tempfile::Builder::new()
        .prefix("ctxhub-backup-")
        .tempdir()?;
    let partial = PathBuf::from(format!("{}.tmp-{}", out.display(), std::process::id()));
    let made = pack(&data, &out, stage.path(), &partial);
    let _ = std::fs::remove_file(&partial);
    made
}

fn pack(data: &Path, out: &Path, stage: &Path, partial: &Path) -> Result<()> {
    {
        let source =
            Connection::open_with_flags(data.join(DB_FILE), OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        source.busy_timeout(std::time::Duration::from_millis(10_000))?;
        source.execute(
            "VACUUM INTO ?1",
            [stage.join(DB_FILE).to_string_lossy().as_ref()],
        )?;
    }
    if data.join(PAYLOADS).exists() {
        copy_tree(&data.join(PAYLOADS), &stage.join(PAYLOADS))?;
    } else {
        std::fs::create_dir(stage.join(PAYLOADS))?;
    }
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // private from the first byte
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(partial)?;
    tar(&[
        OsStr::new("-czf"),
        partial.as_os_str(),
        OsStr::new("-C"),
        stage.as_os_str(),
        OsStr::new(DB_FILE),
        OsStr::new(PAYLOADS),
    ])
    .map_err(|e| anyhow!("tar không tạo được file sao lưu: {e}"))?;
    std::fs::set_permissions(partial, std::fs::Permissions::from_mode(0o600))?;
    std::fs::rename(partial, out)?;
    Ok(())
}

fn corrupt(why: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("file sao lưu hỏng hoặc không đọc được: {why}")
}

/// Only regular files (not hard-linked elsewhere) and folders may come out of an archive: no symlinks, devices or fifos.
fn require_plain_tree(dir: &Path) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let meta = std::fs::symlink_metadata(entry.path())?;
        if meta.is_dir() {
            require_plain_tree(&entry.path())?;
        } else if !meta.is_file() || meta.nlink() > 1 {
            return Err(corrupt(format!(
                "thành viên không phải file thường: {}",
                entry.file_name().to_string_lossy()
            )));
        }
    }
    Ok(())
}

/// Unpacks into `into`, refusing entries that would land outside it.
fn unpack(file: &Path, into: &Path) -> Result<()> {
    let listing = tar(&[OsStr::new("-tzf"), file.as_os_str()]).map_err(corrupt)?;
    if listing
        .lines()
        .filter(|n| !n.is_empty())
        .any(|n| Path::new(n).is_absolute() || n.split('/').any(|s| s == ".."))
    {
        return Err(corrupt("đường dẫn không an toàn"));
    }
    tar(&[
        OsStr::new("-xzf"),
        file.as_os_str(),
        OsStr::new("-C"),
        into.as_os_str(),
    ])
    .map_err(corrupt)?;
    require_plain_tree(into)?;
    if !into.join(DB_FILE).exists() {
        return Err(corrupt(format!("thiếu {DB_FILE}")));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    pub owner: String,
    pub token: String,
}

/// Where the plugin keeps the state of this machine's repos when CTXHUB_DATA is its home (`~/.ctxhub`); no part of the hub's data.
const PLUGIN_STATE: &str = "projects";

/// Moves the restored hub into `data`, which holds at most PLUGIN_STATE; the database goes last, so a hub is there only when it is whole.
/// On an error what was moved is removed again.
fn move_in(staged: &Path, data: &Path) -> Result<()> {
    std::fs::create_dir_all(data)?;
    std::fs::set_permissions(data, std::fs::Permissions::from_mode(0o700))?;
    let mut names: Vec<_> = std::fs::read_dir(staged)?
        .map(|e| e.map(|e| e.file_name()))
        .collect::<std::io::Result<_>>()?;
    names.sort_by_key(|n| n == DB_FILE);
    for (i, name) in names.iter().enumerate() {
        if let Err(e) = std::fs::rename(staged.join(name), data.join(name)) {
            for moved in &names[..i] {
                let _ = std::fs::rename(data.join(moved), staged.join(moved));
            }
            return Err(e.into());
        }
    }
    Ok(())
}

/// Brings a hub back from a backup file into an empty (or missing) directory; the plugin's `projects/` may be there and is
/// kept. Nothing is written unless the whole backup checks out.
/// The backup holds only token hashes, so the owner (the first active admin unless named) gets a new token.
pub fn restore(file: &Path, data_dir: &Path, owner: Option<&str>) -> Result<Restored> {
    let data = resolve(data_dir);
    let taken = |dir: &Path| -> Result<bool> {
        for e in std::fs::read_dir(dir)? {
            if e?.file_name() != PLUGIN_STATE {
                return Ok(true);
            }
        }
        Ok(false)
    };
    if data.exists() && (!data.is_dir() || taken(&data)?) {
        bail!(
            "thư mục dữ liệu {} không trống; không ghi gì",
            data.display()
        );
    }
    if !file.exists() {
        bail!("không thấy file sao lưu {}", file.display());
    }
    let parent = data
        .parent()
        .context("thư mục dữ liệu không có thư mục cha")?;
    std::fs::create_dir_all(parent)?;
    // same filesystem as the target, so the final rename is atomic; dropped (and removed) on any early return
    let stage = tempfile::Builder::new()
        .prefix(".ctxhub-restore-")
        .tempdir_in(parent)?;
    unpack(file, stage.path())?;
    let result = {
        let store =
            Store::open(&stage.path().join(DB_FILE)).map_err(|e| corrupt(format!("{e:#}")))?;
        let check: String =
            store.read(|c| Ok(c.query_row("PRAGMA integrity_check", [], |r| r.get(0))?))?;
        if check != "ok" {
            return Err(corrupt("db không toàn vẹn"));
        }
        let owner = match owner {
            Some(o) => o.to_string(),
            None => store
                .read(|c| {
                    Ok(c.query_row("SELECT name FROM users WHERE role = 'admin' AND revoked_at IS NULL ORDER BY id LIMIT 1", [], |r| r.get::<_, String>(0))
                        .ok())
                })?
                .ok_or_else(|| anyhow!("file sao lưu không có admin nào đang hoạt động; chỉ rõ --owner"))?,
        };
        let token = rotate_token(&store, &owner)?;
        Restored { owner, token }
    };
    std::fs::create_dir_all(stage.path().join(PAYLOADS))?;
    move_in(stage.path(), &data)?;
    Ok(result)
}
