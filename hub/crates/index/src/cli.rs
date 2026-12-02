//! The `ctxhub index` command line: flags and exit codes of engine/cli.ts, and `run` of engine/run.ts.

use crate::assemble::SecretFoundError;
use crate::build::{build_with_cache, BuildOptions, ENGINE_VERSION};
use crate::cache::ParseCache;
use crate::enroll::{enroll, EnrollOptions};
use crate::setup::{setup, SetupOptions};
use crate::submit::{submit, SubmitOptions};
use anyhow::Result;
use ctxhub_core::config::{workdir_of, Conventions};
use serde::Serialize;
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

const USAGE: &str = "usage: ctxhub index run [--full] [--out <path>] [--repo <path>] [--graph-json <path>]
       ctxhub index submit [--summary <file>] [--repo <path>]
       ctxhub index setup [--project <slug>] [--server <url>] [--token <token>] [--repo <path>]
       ctxhub index enroll --project <slug> (--repo <path> | --all <dir>) [--conventions his-server|generic] [--git-hooks]
                      [--name <tên>] [--move]   (--name, --move chỉ dùng với --repo)";

/// The words after `ctxhub index`.
pub struct IndexArgs {
    pub args: Vec<String>,
}

pub struct RunOptions {
    pub full: bool,
    pub out: Option<PathBuf>,
    pub repo: PathBuf,
    pub graph_json: Option<PathBuf>,
}

/// `--flag` (when listed in `bools`) or `--name <value>` pairs; None on anything else. A boolean flag maps to None, a value flag to its value.
fn parse_flags(
    argv: &[String],
    bools: &[&str],
    values: &[&str],
) -> Option<HashMap<String, Option<String>>> {
    let mut flags = HashMap::new();
    let mut i = 0;
    while i < argv.len() {
        let name = argv[i].strip_prefix("--")?;
        if bools.contains(&name) {
            flags.insert(name.to_string(), None);
        } else if values.contains(&name)
            && argv
                .get(i + 1)
                .is_some_and(|v| !v.is_empty() && !v.starts_with("--"))
        {
            i += 1;
            flags.insert(name.to_string(), Some(argv[i].clone()));
        } else {
            return None;
        }
        i += 1;
    }
    Some(flags)
}

#[derive(Serialize)]
struct Meta<'a> {
    commit: &'a str,
    branch: &'a str,
    size_bytes: usize,
    ms: u128,
    warnings: usize,
}

/// `ctxhub index run`: writes `index.json.gz` and `index.meta.json`. Exit code 2 when secrets survive redaction.
pub fn run_index(opts: &RunOptions) -> Result<i32> {
    let started = Instant::now();
    let repo = std::path::absolute(&opts.repo)?;
    let workdir = workdir_of(&repo);
    let build = BuildOptions {
        repo: repo.clone(),
        full: opts.full,
        graph_json: opts
            .graph_json
            .as_deref()
            .map(std::path::absolute)
            .transpose()?,
    };
    let cache = ParseCache::open(&workdir, ENGINE_VERSION, opts.full)?;
    let (index, stats) = match build_with_cache(&build, &cache) {
        Ok(built) => built,
        Err(e) => {
            let Some(found) = e.downcast_ref::<SecretFoundError>() else {
                return Err(e);
            };
            eprintln!("secrets found, index not written ({}):", found.hits.len());
            for h in &found.hits {
                eprintln!("{}:{} {}", h.file, h.line, h.rule);
            }
            return Ok(2);
        }
    };
    let out = opts
        .out
        .as_deref()
        .map(std::path::absolute)
        .transpose()?
        .unwrap_or_else(|| workdir.join("index.json.gz"));
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&serde_json::to_vec(&index)?)?;
    let gz = gz.finish()?;
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::create_dir_all(&workdir)?;
    std::fs::write(&out, &gz)?;
    let ms = started.elapsed().as_millis();
    let meta = Meta {
        commit: &index.commit,
        branch: &index.branch,
        size_bytes: gz.len(),
        ms,
        warnings: index.warnings.len(),
    };
    std::fs::write(
        workdir.join("index.meta.json"),
        serde_json::to_string_pretty(&meta)? + "\n",
    )?;
    let kb = (gz.len() as f64 / 1024.0 + 0.5).floor();
    println!(
        "indexed {} files in {ms}ms, {kb}KB, {} warnings",
        stats.files, meta.warnings
    );
    // what the features are, the first thing to look at in an index: count, cover, the largest by files
    if !index.features.is_empty() {
        let code_files: std::collections::BTreeSet<&str> = index
            .graph
            .as_ref()
            .map(|g| g.symbols.iter().map(|s| s.file.as_str()).collect())
            .unwrap_or_default();
        let covered: usize = index.features.iter().map(|f| f.files.len()).sum();
        let mut by_size: Vec<(&str, usize)> = index.features.iter().map(|f| (f.code.as_str(), f.files.len())).collect();
        by_size.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        let top: Vec<String> = by_size.iter().take(10).map(|(c, n)| format!("{c} {n}")).collect();
        let more = by_size.len().saturating_sub(10);
        println!(
            "{} features over {covered} of {} code files: {}{}",
            index.features.len(),
            code_files.len().max(covered),
            top.join(", "),
            if more > 0 { format!(", +{more} more") } else { String::new() }
        );
    }
    let redacted = index
        .warnings
        .iter()
        .filter(|w| w.reason.starts_with("redacted:"))
        .count();
    if redacted > 0 {
        println!("redacted {redacted} secret line(s)");
    }
    Ok(0)
}

fn usage() -> Result<i32> {
    eprintln!("{USAGE}");
    Ok(1)
}

fn dispatch(argv: &[String]) -> Result<i32> {
    let Some((cmd, rest)) = argv.split_first() else {
        return usage();
    };
    let (bools, values): (&[&str], &[&str]) = match cmd.as_str() {
        "run" => (&["full"], &["out", "repo", "graph-json"]),
        "submit" => (&[], &["summary", "repo"]),
        "setup" => (&[], &["project", "server", "token", "repo"]),
        "enroll" => (
            &["git-hooks", "move"],
            &["project", "repo", "all", "conventions", "name"],
        ),
        _ => return usage(),
    };
    let Some(flags) = parse_flags(rest, bools, values) else {
        return usage();
    };
    let value = |k: &str| flags.get(k).cloned().flatten();
    let path = |k: &str| value(k).map(PathBuf::from);
    if cmd == "enroll" {
        let conventions = match value("conventions").as_deref() {
            None => None,
            Some("his-server") => Some(Conventions::HisServer),
            Some("generic") => Some(Conventions::Generic),
            Some(_) => return usage(),
        };
        let (repo, all) = (path("repo"), path("all"));
        let Some(project) = value("project") else {
            return usage();
        };
        if repo.is_some() == all.is_some()
            || (repo.is_none() && (flags.contains_key("name") || flags.contains_key("move")))
        {
            return usage();
        }
        return enroll(EnrollOptions {
            project,
            repo,
            all,
            conventions,
            git_hooks: flags.contains_key("git-hooks"),
            name: value("name"),
            move_: flags.contains_key("move"),
        });
    }
    let repo = match path("repo") {
        Some(r) => r,
        None => std::env::current_dir()?,
    };
    match cmd.as_str() {
        "run" => run_index(&RunOptions {
            full: flags.contains_key("full"),
            out: path("out"),
            repo,
            graph_json: path("graph-json"),
        }),
        "submit" => submit(SubmitOptions {
            repo,
            summary: path("summary"),
        }),
        _ => setup(SetupOptions {
            repo,
            project: value("project"),
            server: value("server"),
            token: value("token"),
        }),
    }
}

/// `ctxhub index …`. An error is printed and exits 1, as the Bun CLI did.
pub fn run(args: IndexArgs) -> Result<ExitCode> {
    match dispatch(&args.args) {
        Ok(code) => Ok(ExitCode::from(code as u8)),
        Err(e) => {
            eprintln!("ctxhub index: {e}");
            Ok(ExitCode::from(1))
        }
    }
}
