//! `ctxhub index submit`: builds the index when it is missing or older than HEAD, then posts it to the hub. Port of engine/submit.ts.

use crate::cli::{run_index, RunOptions};
use crate::git::git;
use crate::http;
use crate::setup::token_file;
use anyhow::Result;
use ctxhub_core::config::{config_dir, load_repo_config, workdir_of, Conventions, CtxhubConfig};
use ctxhub_core::secrets::scan_secrets;
use std::path::{Path, PathBuf};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(120);

/// `CTXHUB_TOKEN`, else the token `setup --token` or `admin init` saved.
pub fn read_token() -> Option<String> {
    let from_env = std::env::var("CTXHUB_TOKEN").ok().filter(|t| !t.is_empty());
    from_env.or_else(|| {
        std::fs::read_to_string(token_file())
            .ok()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
    })
}

fn config_server_url() -> Option<String> {
    let raw = std::fs::read_to_string(config_dir().join("config.json")).ok()?;
    let url = serde_json::from_str::<serde_json::Value>(&raw)
        .ok()?
        .get("server_url")?
        .as_str()?
        .to_string();
    Some(url).filter(|u| !u.is_empty())
}

/// The hub address of the user: `CTXHUB_URL`, else `server_url` of the config dir; no trailing slash.
pub fn hub_url() -> Option<String> {
    let url = std::env::var("CTXHUB_URL")
        .ok()
        .filter(|u| !u.is_empty())
        .or_else(config_server_url)?;
    Some(url.trim_end_matches('/').to_string())
}

/// True when the workdir holds an index built from `head`.
fn is_fresh(workdir: &Path, head: &str) -> bool {
    if !workdir.join("index.json.gz").exists() {
        return false;
    }
    std::fs::read_to_string(workdir.join("index.meta.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .is_some_and(|m| m.get("commit").and_then(|c| c.as_str()) == Some(head))
}

fn default_summary(repo: &Path, cfg: &CtxhubConfig) -> Result<String> {
    if cfg.conventions == Conventions::Folder {
        return Ok(format!("Thư mục {}", cfg.repo)); // no git, no commit subject
    }
    // the features of the commit are in the index (from the files it changed), not in its subject
    Ok(git(repo, &["log", "-1", "--format=%s"])?.trim().to_string())
}

pub struct SubmitOptions {
    pub repo: PathBuf,
    pub summary: Option<PathBuf>,
}

fn status_text(status: u16) -> &'static str {
    ureq::http::StatusCode::from_u16(status)
        .ok()
        .and_then(|s| s.canonical_reason())
        .unwrap_or("")
}

pub fn submit(opts: SubmitOptions) -> Result<i32> {
    let repo = std::path::absolute(&opts.repo)?;
    let cfg = load_repo_config(&repo)?;
    let Some(token) = read_token() else {
        eprintln!("thiếu token: đặt CTXHUB_TOKEN hoặc chạy \"ctxhub index setup --token <token>\" (lưu ở {})", token_file().display());
        return Ok(1);
    };
    // The token goes where the user configured; a repository picks the hub only when the user named none.
    let Some(url) = hub_url().or_else(|| {
        cfg.server_url
            .as_ref()
            .map(|u| u.trim_end_matches('/').to_string())
    }) else {
        eprintln!("thiếu địa chỉ server: đặt CTXHUB_URL hoặc \"server_url\" trong ctxhub.json");
        return Ok(1);
    };

    let summary = match &opts.summary {
        Some(file) => std::fs::read_to_string(std::path::absolute(file)?)?,
        None => default_summary(&repo, &cfg)?,
    };
    let hits = scan_secrets(&summary);
    if !hits.is_empty() {
        eprintln!("secrets found in summary, not submitted ({}):", hits.len());
        for h in hits {
            eprintln!("{}:{}", h.rule, h.line);
        }
        return Ok(2);
    }

    let workdir = workdir_of(&repo);
    // A folder has no commit to compare: it is indexed again at every submit (the plugin decides how often that is).
    let fresh = cfg.conventions != Conventions::Folder
        && is_fresh(&workdir, git(&repo, &["rev-parse", "HEAD"])?.trim());
    if !fresh {
        let code = run_index(&RunOptions {
            full: false,
            out: None,
            repo: repo.clone(),
            graph_json: None,
        })?;
        if code != 0 {
            return Ok(code);
        }
    }

    let index = std::fs::read(workdir.join("index.json.gz"))?;
    let fields = [
        ("kind", "code-index"),
        ("project", cfg.project.as_str()),
        ("summary", summary.as_str()),
    ];
    let res = match http::post_form(
        &format!("{url}/api/submit"),
        &fields,
        ("index", "index.json.gz", &index),
        &token,
        TIMEOUT,
    ) {
        Ok(res) => res,
        Err(e) => {
            eprintln!("không kết nối được server {url}: {e}");
            return Ok(1);
        }
    };
    match res.status {
        200 => {
            match res
                .body
                .as_ref()
                .and_then(|b| b.get("id"))
                .and_then(|i| i.as_i64())
            {
                Some(id) => {
                    println!(
                        "submitted #{id} ({})",
                        res.text("status").unwrap_or("undefined")
                    );
                    // the hub keeps the codes it already held: say which names differ from what `index run` printed
                    if let Some(kept) = res
                        .body
                        .as_ref()
                        .and_then(|b| b.get("kept_codes"))
                        .and_then(|k| k.as_object())
                    {
                        let pairs: Vec<String> = kept
                            .iter()
                            .map(|(new, old)| {
                                format!("{new} is {} on the hub", old.as_str().unwrap_or(""))
                            })
                            .collect();
                        println!("the hub keeps the names it had: {}", pairs.join(", "));
                    }
                }
                None => println!("submitted (phản hồi không đọc được)"),
            }
            Ok(0)
        }
        409 => {
            println!("stale, bỏ qua");
            Ok(0)
        }
        status => {
            eprintln!(
                "submit thất bại: {status} {}",
                res.text("reason").unwrap_or(status_text(status))
            );
            Ok(1)
        }
    }
}
