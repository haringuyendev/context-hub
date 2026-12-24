//! The `ctxhub index` command line: flags and exit codes of engine/cli.ts, and `run` of engine/run.ts.

use crate::assemble::SecretFoundError;
use crate::build::{build_with_cache, BuildOptions, ENGINE_VERSION};
use crate::cache::ParseCache;
use crate::enroll::{enroll, EnrollOptions};
use crate::setup::{setup, SetupOptions};
use crate::submit::{submit, SubmitOptions};
use anyhow::Result;
use ctxhub_core::config::{make_workdir, workdir_of, Conventions};
use serde::Serialize;
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

const USAGE: &str = "usage: ctxhub index run [--full] [--out <path>] [--repo <path>] [--graph-json <path>]
       ctxhub index submit [--summary <file>] [--repo <path>]
       ctxhub index features [--code <code>] [--repo <path>] [--index <path>]
       ctxhub index graph export [--out <path>] [--force] [--repo <path>] [--index <path>]
       ctxhub index graph path --from <symbol> --to <symbol> [--undirected] [--repo <path>] [--index <path>]
       ctxhub index graph explain --symbol <symbol> [--repo <path>] [--index <path>]
       ctxhub index graph report [--repo <path>] [--index <path>]
       ctxhub index setup [--project <slug>] [--server <url>] [--token <token>] [--repo <path>]
       ctxhub index enroll --project <slug> (--repo <path> | --all <dir>) [--conventions his-server|generic] [--git-hooks]
                      [--name <tên>] [--move]   (--name, --move chỉ dùng với --repo)";

/// `n` and the word, plural unless `n` is 1.
fn count(n: usize, word: &str) -> String {
    if n == 1 {
        format!("1 {word}")
    } else {
        format!("{n} {word}s")
    }
}

/// The files the index parsed symbols from (the files a feature can hold).
fn code_files(index: &ctxhub_core::format::IndexJson) -> std::collections::BTreeSet<&str> {
    index
        .graph
        .as_ref()
        .map(|g| g.symbols.iter().map(|s| s.file.as_str()).collect())
        .unwrap_or_default()
}

/// What the features are, the first thing to look at in an index: count, cover, the largest by files.
fn features_line(index: &ctxhub_core::format::IndexJson) -> String {
    let code = code_files(index);
    if index.features.is_empty() {
        return format!(
            "0 features: a feature needs two code files that use each other or share a folder ({} found)",
            count(code.len(), "code file")
        );
    }
    let covered: usize = index.features.iter().map(|f| f.files.len()).sum();
    let mut by_size: Vec<(&str, usize)> = index
        .features
        .iter()
        .map(|f| (f.code.as_str(), f.files.len()))
        .collect();
    by_size.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let top: Vec<String> = by_size
        .iter()
        .take(10)
        .map(|(c, n)| format!("{c} {n}"))
        .collect();
    let more = by_size.len().saturating_sub(10);
    format!(
        "{} over {covered} of {}: {}{}",
        count(index.features.len(), "feature"),
        count(code.len().max(covered), "code file"),
        top.join(", "),
        if more > 0 {
            format!(", +{more} more (ctxhub index features lists all)")
        } else {
            String::new()
        }
    )
}

/// Write `out` to stdout; a reader that stops early (`| head`) ends the command quietly instead of a panic.
fn emit(out: &str) -> i32 {
    use std::io::Write;
    let mut stdout = std::io::stdout().lock();
    match stdout
        .write_all(out.as_bytes())
        .and_then(|_| stdout.flush())
    {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => {
            eprintln!("{e}");
            1
        }
        _ => 0,
    }
}

/// `ctxhub index features [--code <code>]`: every feature of the last index with its size and main folder, and the code
/// files in none; with a code, the files of that feature. Reads the index `run` wrote, so it needs no hub.
fn list_features(
    repo: &std::path::Path,
    index_path: Option<PathBuf>,
    code: Option<&str>,
) -> Result<i32> {
    let path = index_path.unwrap_or_else(|| {
        workdir_of(&std::path::absolute(repo).unwrap_or(repo.to_path_buf())).join("index.json.gz")
    });
    let Ok(bytes) = std::fs::read(&path) else {
        eprintln!("no index at {}: run ctxhub index run first", path.display());
        return Ok(1);
    };
    let mut json = Vec::new();
    std::io::Read::read_to_end(
        &mut flate2::read::GzDecoder::new(bytes.as_slice()),
        &mut json,
    )?;
    let index: ctxhub_core::format::IndexJson = serde_json::from_slice(&json)?;
    use std::fmt::Write as _;
    let mut out = String::new();
    if let Some(code) = code {
        let Some(f) = index
            .features
            .iter()
            .find(|f| f.code.eq_ignore_ascii_case(code))
        else {
            let near: Vec<&str> = index
                .features
                .iter()
                .map(|f| f.code.as_str())
                .filter(|c| c.to_lowercase().contains(&code.to_lowercase()))
                .collect();
            eprintln!(
                "no feature {code} in the index{}",
                if near.is_empty() {
                    String::new()
                } else {
                    format!("; did you mean {}", near.join(", "))
                }
            );
            return Ok(1);
        };
        let mut files = f.files.clone();
        files.sort_by_key(|x| ctxhub_core::features::is_test_path(x));
        let _ = writeln!(out, "{} ({})", f.code, count(files.len(), "file"));
        for x in files {
            let _ = writeln!(out, "  {x}");
        }
        return Ok(emit(&out));
    }
    let _ = writeln!(out, "{}", features_line(&index));
    let mut rows: Vec<&ctxhub_core::format::Feature> = index.features.iter().collect();
    rows.sort_by(|a, b| {
        b.files
            .len()
            .cmp(&a.files.len())
            .then_with(|| a.code.cmp(&b.code))
    });
    let width = rows.iter().map(|f| f.code.len()).max().unwrap_or(0);
    for f in rows {
        let mut dirs: HashMap<String, usize> = HashMap::new();
        for x in f
            .files
            .iter()
            .filter(|x| !ctxhub_core::features::is_test_path(x))
        {
            *dirs
                .entry(x.rsplit_once('/').map_or("", |(d, _)| d).to_string())
                .or_default() += 1;
        }
        let folder = dirs
            .into_iter()
            .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
            .map(|(d, _)| d)
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "  {:width$}  {:>4}  {}",
            f.code,
            f.files.len(),
            if folder.is_empty() {
                "."
            } else {
                folder.as_str()
            }
        );
    }
    let held: std::collections::HashSet<&str> = index
        .features
        .iter()
        .flat_map(|f| f.files.iter().map(String::as_str))
        .collect();
    let outside: Vec<&str> = code_files(&index)
        .into_iter()
        .filter(|f| !held.contains(f))
        .collect();
    if !outside.is_empty() {
        let tests = outside
            .iter()
            .filter(|f| ctxhub_core::features::is_test_path(f))
            .count();
        let _ = writeln!(
            out,
            "  no feature: {} ({tests} under test folders)",
            count(outside.len(), "code file")
        );
    }
    Ok(emit(&out))
}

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

/// File -> feature code of the index at `path` when it is of the same repo and branch as `index`; empty when there is
/// none or it cannot be read.
fn previous_feature_map(
    path: &std::path::Path,
    index: &ctxhub_core::format::IndexJson,
) -> std::collections::BTreeMap<String, String> {
    let old: Option<ctxhub_core::format::IndexJson> =
        std::fs::File::open(path).ok().and_then(|f| {
            serde_json::from_reader(flate2::read::GzDecoder::new(std::io::BufReader::new(f))).ok()
        });
    old.filter(|o| o.repo == index.repo && o.branch == index.branch)
        .map(|o| {
            o.features
                .into_iter()
                .flat_map(|f| f.files.into_iter().map(move |file| (file, f.code.clone())))
                .collect()
        })
        .unwrap_or_default()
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
    let (mut index, stats) = match build_with_cache(&build, &cache) {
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
    // the last index of this repo and branch keeps its feature names, as on the hub
    let previous = previous_feature_map(&out, &index);
    ctxhub_core::features::carry_forward(&mut index, &previous);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&serde_json::to_vec(&index)?)?;
    let gz = gz.finish()?;
    if let Some(dir) = out.parent() {
        std::fs::create_dir_all(dir)?;
    }
    make_workdir(&workdir)?;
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
        "indexed {} in {ms}ms, {kb}KB, {}",
        count(stats.files, "file"),
        count(meta.warnings, "warning")
    );
    println!("{}", features_line(&index));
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

fn graph_command(args: &[String]) -> Result<i32> {
    use crate::graph_view::{Snapshot, View};

    let Some((action, rest)) = args.split_first() else {
        return usage();
    };
    let (bools, values): (&[&str], &[&str]) = match action.as_str() {
        "export" => (&["force"], &["repo", "index", "out"]),
        "path" => (&["undirected"], &["repo", "index", "from", "to"]),
        "explain" => (&[], &["repo", "index", "symbol"]),
        "report" => (&[], &["repo", "index"]),
        _ => return usage(),
    };
    let Some(flags) = parse_flags(rest, bools, values) else {
        return usage();
    };
    let value = |k: &str| flags.get(k).and_then(|v| v.as_deref());
    let render: View<'_> = match action.as_str() {
        "export" => View::Export {
            out: value("out").map(PathBuf::from),
            force: flags.contains_key("force"),
        },
        "path" => {
            let (Some(from), Some(to)) = (value("from"), value("to")) else {
                return usage();
            };
            View::Path {
                from,
                to,
                undirected: flags.contains_key("undirected"),
            }
        }
        "explain" => {
            let Some(symbol) = value("symbol") else {
                return usage();
            };
            View::Explain(symbol)
        }
        _ => View::Report,
    };
    let index = match value("index") {
        Some(path) => PathBuf::from(path),
        None => {
            let repo = value("repo").map_or_else(std::env::current_dir, std::path::absolute)?;
            workdir_of(&repo).join("index.json.gz")
        }
    };
    let snapshot = Snapshot::read(&index)?;
    Ok(emit(&snapshot.render(render, &index)?))
}

fn dispatch(argv: &[String]) -> Result<i32> {
    let Some((cmd, rest)) = argv.split_first() else {
        return usage();
    };
    if cmd == "graph" {
        return graph_command(rest);
    }
    let (bools, values): (&[&str], &[&str]) = match cmd.as_str() {
        "run" => (&["full"], &["out", "repo", "graph-json"]),
        "submit" => (&[], &["summary", "repo"]),
        "features" => (&[], &["code", "repo", "index"]),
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
        "features" => list_features(&repo, path("index"), value("code").as_deref()),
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
