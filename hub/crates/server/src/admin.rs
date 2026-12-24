//! `ctxhub admin`: every subcommand of src/admin.ts (`hub-admin`) plus `migrate`. Messages, tab/space layout, exit codes (0 or 1) and which
//! stream they go to (`fail` writes stderr) are those of the Bun command.
use crate::allow_run_tool::{allow_run_tool, claude_settings_path, Allowed};
use crate::local::{self, AlreadyInitialized, InitOptions, RestoreOptions};
use anyhow::Result;
use ctxhub_core::config::config_dir;
use ctxhub_store::auth::{create_user, revoke_user, Role, User};
use ctxhub_store::backup::{self, resolve};
use ctxhub_store::candidates::{accept_candidate, list_candidates, reject_candidate, AcceptExtra};
use ctxhub_store::knowledge::KNOWLEDGE_KINDS;
use ctxhub_store::migrate::{migrate_from_bun, IngestReingest};
use ctxhub_store::repos::list_repos;
use ctxhub_store::submissions::delete_submission;
use ctxhub_store::toollog::scrub_tool_log;
use ctxhub_store::usage::usage_stats;
use ctxhub_store::Store;
use rusqlite::OptionalExtension;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "hub-admin
  user add <name> --role ba|dev|admin
  user revoke <name>
  user list
  submission list <project-slug>
  submission delete <id>
  project add <slug> <name> --default-branch <b>
  repo list
  candidate list <project-slug> [--state pending|accepted|rejected]
  candidate accept <id> --project <slug> --as <user> --kind decision|convention|fact|guide --title <t>
  candidate reject <id> --project <slug> --as <user>
  log scrub [--dry-run]
  stats [--days N]
  init [--owner <name>] [--port <n>]
  backup <file>
  restore <file> [--owner <name>] [--port <n>]
  migrate";

/// The words after `ctxhub admin`, as typed.
pub struct AdminArgs {
    pub args: Vec<String>,
}

/// A command that stops with this message on stderr and exit code 1.
type Fail = String;
type Done = std::result::Result<(), Fail>;

fn fail<T>(msg: impl Into<String>) -> std::result::Result<T, Fail> {
    Err(msg.into())
}

fn failure(e: anyhow::Error) -> Fail {
    format!("{e:#}")
}

const STRING_OPTIONS: [&str; 10] = [
    "days",
    "role",
    "default-branch",
    "owner",
    "port",
    "kind",
    "project",
    "as",
    "title",
    "state",
];

/// The command line as Node's `parseArgs` reads it with these options: `--name value`, `--name=value`, the flag `--dry-run`, positionals anywhere.
struct Parsed {
    positionals: Vec<String>,
    values: HashMap<String, String>,
    dry_run: bool,
}

fn parse(args: &[String]) -> std::result::Result<Parsed, Fail> {
    let mut out = Parsed {
        positionals: Vec::new(),
        values: HashMap::new(),
        dry_run: false,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if arg == "--" {
            out.positionals.extend(it.by_ref().cloned());
            break;
        }
        let Some(long) = arg.strip_prefix("--") else {
            if arg.len() > 1 && arg.starts_with('-') {
                return fail(format!("Unknown option '{arg}'"));
            }
            out.positionals.push(arg.clone());
            continue;
        };
        let (name, inline) = match long.split_once('=') {
            Some((n, v)) => (n, Some(v.to_string())),
            None => (long, None),
        };
        if name == "dry-run" {
            if inline.is_some() {
                return fail("Option '--dry-run' does not take an argument");
            }
            out.dry_run = true;
        } else if STRING_OPTIONS.contains(&name) {
            let value = match inline {
                Some(v) => v,
                None => match it.next() {
                    Some(v) if !v.starts_with('-') => v.clone(),
                    _ => return fail(format!("Option '--{name} <value>' argument missing")),
                },
            };
            out.values.insert(name.to_string(), value);
        } else {
            return fail(format!("Unknown option '--{name}'"));
        }
    }
    Ok(out)
}

fn port_option(p: &Parsed) -> std::result::Result<Option<u16>, Fail> {
    let Some(raw) = p.values.get("port") else {
        return Ok(None);
    };
    match raw.trim().parse::<u32>() {
        Ok(n) if (1..=65535).contains(&n) => Ok(Some(n as u16)),
        _ => fail("--port phải là số nguyên từ 1 đến 65535"),
    }
}

fn env_var(k: &str) -> Option<String> {
    std::env::var(k).ok()
}

fn default_owner() -> String {
    ["USER", "LOGNAME", "USERNAME"]
        .iter()
        .find_map(|k| env_var(k).filter(|v| !v.is_empty()))
        .unwrap_or_else(|| "admin".into())
}

/// The folder the plugin finds the binary in (`install_dir` of `config.json`) and the binary itself.
fn install_paths() -> (PathBuf, PathBuf) {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("ctxhub"));
    (exe.parent().map(Path::to_path_buf).unwrap_or_default(), exe)
}

pub fn run(args: AdminArgs) -> Result<ExitCode> {
    let outcome = match parse(&args.args) {
        Ok(parsed) => dispatch(&parsed),
        Err(e) => Err(e),
    };
    Ok(match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("{msg}");
            ExitCode::from(1)
        }
    })
}

fn dispatch(p: &Parsed) -> Done {
    let group = p.positionals.first().map(String::as_str);
    let data_dir = PathBuf::from(env_var("CTXHUB_DATA").unwrap_or_else(|| "./data".into()));
    match group {
        // init, backup and restore manage the data directory themselves; migrate must see the file before anything opens it
        Some("init" | "backup" | "restore") => run_local(p, &data_dir),
        Some("migrate") if p.positionals.len() == 1 => run_migrate(&data_dir),
        _ => {
            let store = Store::open(&data_dir.join("hub.sqlite")).map_err(failure)?;
            run_db(p, &store, &data_dir)
        }
    }
}

fn run_migrate(data_dir: &Path) -> Done {
    let data = resolve(data_dir);
    println!(
        "sẽ chuyển {}/hub.sqlite từ schema của hub Bun sang schema mới:",
        data.display()
    );
    println!(
        "  1. sao lưu file vào {}/backup-<thời điểm>/hub.sqlite",
        data.display()
    );
    println!(
        "  2. chuyển đồ thị khám phá và các đoạn tri thức sang bảng mới, bỏ các bảng dẫn xuất cũ"
    );
    println!(
        "  3. nạp lại các submission hiện hành từ {}/submissions",
        data.display()
    );
    println!(
        "dừng server Bun trước khi chạy; hub.sqlite chưa có hoặc đã ở schema mới thì không làm gì"
    );
    // Held to the end: a session hook cannot start a server on the file while it is being moved.
    let _lock = hold_server_lock()?;
    if let Some(url) = answering_server() {
        return Err(format!(
            "server hub đang chạy ở {url}: dừng server (Bun hoặc `ctxhub serve`) rồi chạy lại `ctxhub admin migrate`"
        ));
    }
    let report = migrate_from_bun(&data, &IngestReingest).map_err(failure)?;
    if report.backup.as_os_str().is_empty() {
        println!("không có gì để chuyển: không có hub.sqlite hoặc file đã ở schema mới");
    } else {
        println!("đã sao lưu vào {}", report.backup.display());
        if !report.kept_tables.is_empty() {
            println!("giữ nguyên các bảng: {}", report.kept_tables.join(", "));
        }
        println!(
            "đã chuyển {} nút khám phá, nạp lại {} submission",
            report.discovery_nodes, report.reingested
        );
        if report.orphans_dropped > 0 {
            println!(
                "bỏ {} đoạn ghi chú/tài liệu/tri thức mà submission của chúng đã bị xóa",
                report.orphans_dropped
            );
        }
    }
    Ok(())
}

/// The exclusive lock on `<CTXHUB_CONFIG_DIR>/server.lock`, waited for up to 3 s (a hook starting the server holds it about that long).
fn hold_server_lock() -> Result<std::fs::File, String> {
    let file = ctxhub_core::config::open_server_lock(&config_dir()).map_err(failure)?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(50))
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(format!(
                    "một tiến trình khác đang giữ {}/server.lock (đang khởi động server hub): dừng server rồi chạy lại",
                    config_dir().display()
                ))
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(format!("lock server.lock: {e}")),
        }
    }
}

/// The `server_url` of `<CTXHUB_CONFIG_DIR>/config.json` when a hub answers its `/health` there; None without a config or an answer.
fn answering_server() -> Option<String> {
    let text = std::fs::read_to_string(config_dir().join("config.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let url = v
        .get("server_url")?
        .as_str()?
        .trim_end_matches('/')
        .to_string();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_millis(800)))
        .http_status_as_error(false)
        .max_idle_connections(0)
        .proxy(None)
        .build()
        .into();
    let mut res = agent.get(format!("{url}/health")).call().ok()?;
    let body = res.body_mut().read_to_string().ok()?;
    let ok = res.status().is_success()
        && serde_json::from_str::<serde_json::Value>(&body).is_ok_and(|b| b["ok"] == true);
    ok.then_some(url)
}

/// `init`, `backup` and `restore`.
fn run_local(p: &Parsed, data_dir: &Path) -> Done {
    let group = p.positionals[0].as_str();
    let cfg = config_dir();
    let (install_dir, exe) = install_paths();
    let shown_data = resolve(data_dir);
    match (group, p.positionals.len()) {
        ("init", 1) => {
            let owner = p.values.get("owner").cloned().unwrap_or_else(default_owner);
            let port = port_option(p)?;
            let mut fresh = true;
            match local::init(&InitOptions {
                data_dir,
                config_dir: &cfg,
                owner: &owner,
                port,
                install_dir: &install_dir,
            }) {
                Ok(_) => {
                    println!(
                        "đã khởi tạo hub trong {}, admin {owner}",
                        shown_data.display()
                    );
                    println!(
                        "token của {owner} ghi vào {} (quyền 0600); cấu hình ở {}",
                        local::token_file(&cfg).display(),
                        cfg.join("config.json").display()
                    );
                }
                Err(e) => match e.downcast_ref::<AlreadyInitialized>() {
                    Some(already) => {
                        fresh = false; // a re-run still brings the tool permissions up to date (e.g. after the plugin was renamed)
                        println!("{already}: giữ nguyên hub và token, chỉ cập nhật quyền cho các tool hub");
                    }
                    None => return fail(failure(e)),
                },
            }
            let home = PathBuf::from(env_var("HOME").unwrap_or_default());
            let settings = claude_settings_path(&env_var, &home);
            let shown = settings.display();
            match allow_run_tool(&settings).map_err(failure)? {
                Allowed::Added => println!("đã cho phép 5 tool (hub_find_output, hub_resume, hub_stats, hub_doctor, hub_index) trong {shown} (bản cũ: {shown}.bak-ctxhub)"),
                Allowed::Present => println!("5 tool đã được cho phép từ trước trong {shown}"),
                Allowed::Skipped => println!("chưa cho phép 5 tool: {shown} không đọc được hoặc sai kiểu, đã giữ nguyên; tự thêm 5 tool này vào permissions.allow"),
            }
            println!("hub_exec, hub_batch, hub_fetch, hub_purge không được cho phép sẵn: Claude Code sẽ hỏi xác nhận mỗi lần chạy, như các tool chạy lệnh khác");
            if fresh {
                println!(
                    "chạy server: HOST=127.0.0.1 PORT={} CTXHUB_DATA={} {} serve",
                    port.unwrap_or(7777),
                    shown_data.display(),
                    exe.display()
                );
            }
            Ok(())
        }
        ("backup", 2) => {
            let file = Path::new(&p.positionals[1]);
            backup::backup(data_dir, file).map_err(failure)?;
            println!(
                "đã sao lưu {} vào {} (quyền 0600)",
                shown_data.display(),
                resolve(file).display()
            );
            Ok(())
        }
        ("restore", 2) => {
            let port = port_option(p)?;
            let owner = p.values.get("owner").map(String::as_str);
            let restored = local::restore(
                Path::new(&p.positionals[1]),
                &RestoreOptions {
                    data_dir,
                    config_dir: &cfg,
                    owner,
                    port,
                    install_dir: &install_dir,
                },
            )
            .map_err(failure)?;
            println!(
                "đã khôi phục vào {}; token mới của {} ghi vào {} (quyền 0600)",
                shown_data.display(),
                restored.owner,
                local::token_file(&cfg).display()
            );
            println!("token cũ không còn dùng được; token, ~/.ctxhub/projects/ của từng repo và hook git không nằm trong file sao lưu");
            Ok(())
        }
        _ => fail(USAGE),
    }
}

fn project_id(store: &Store, slug: &str) -> std::result::Result<i64, Fail> {
    let id = store
        .read(|c| {
            Ok(
                c.query_row("SELECT id FROM projects WHERE slug = ?1", [slug], |r| {
                    r.get::<_, i64>(0)
                })
                .optional()?,
            )
        })
        .map_err(failure)?;
    id.ok_or_else(|| format!("project {slug} không tồn tại"))
}

fn id_arg(raw: &str) -> std::result::Result<i64, Fail> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return fail("id phải là số nguyên");
    }
    raw.parse().map_err(|_| "id phải là số nguyên".to_string())
}

fn run_db(p: &Parsed, store: &Store, data_dir: &Path) -> Done {
    let words: Vec<&str> = p.positionals.iter().map(String::as_str).collect();
    let v = |k: &str| p.values.get(k).map(String::as_str);
    match words.as_slice() {
        ["user", "add", name] => {
            let role = match v("role") {
                Some(r @ ("ba" | "dev" | "admin")) => r.parse::<Role>().map_err(failure)?,
                _ => return fail("--role phải là ba, dev hoặc admin"),
            };
            let token = create_user(store, name, role).map_err(failure)?;
            println!("user {name} ({role}) đã tạo. Token chỉ hiện một lần:");
            println!("token: {token}");
        }
        ["user", "revoke", name] => {
            if !revoke_user(store, name).map_err(failure)? {
                return fail(format!("không có user {name} đang hoạt động"));
            }
            println!("user {name} đã bị thu hồi");
        }
        ["user", "list"] => {
            let rows: Vec<(String, String, String, Option<String>)> = store
                .read(|c| {
                    let mut st = c.prepare(
                        "SELECT name, role, created_at, revoked_at FROM users ORDER BY id",
                    )?;
                    let rows = st
                        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                        .collect::<rusqlite::Result<_>>()?;
                    Ok(rows)
                })
                .map_err(failure)?;
            for (name, role, created, revoked) in rows {
                let line = [
                    name,
                    role,
                    created,
                    if revoked.is_some() {
                        "revoked".into()
                    } else {
                        String::new()
                    },
                ]
                .join("\t");
                println!("{}", line.trim_end());
            }
        }
        ["submission", "list", slug] => {
            let project = project_id(store, slug)?;
            type Row = (i64, String, String, Option<String>, String, String, String);
            let rows: Vec<Row> = store
                .read(|c| {
                    let mut st = c.prepare(
                        "SELECT s.id, s.kind, s.created_at, u.name, s.repo, s.branch, s.\"commit\"
                         FROM submissions s LEFT JOIN users u ON u.id = s.submitter_id WHERE s.project_id = ?1 ORDER BY s.id DESC",
                    )?;
                    let rows = st.query_map([project], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?.collect::<rusqlite::Result<_>>()?;
                    Ok(rows)
                })
                .map_err(failure)?;
            for (id, kind, created, submitter, repo, branch, commit) in rows {
                let repo = if repo.is_empty() {
                    String::new()
                } else {
                    format!("{repo}@{branch}")
                };
                let short: String = commit.chars().take(7).collect();
                let line = [
                    id.to_string(),
                    kind,
                    created,
                    submitter.unwrap_or_default(),
                    repo,
                    short,
                ]
                .join("  ");
                println!("{}", line.trim_end());
            }
        }
        ["submission", "delete", raw] => {
            let id = id_arg(raw)?;
            let row: Option<(String, String)> = store
                .read(|c| {
                    Ok(c.query_row(
                        "SELECT repo, branch FROM submissions WHERE id = ?1",
                        [id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?)
                })
                .map_err(failure)?;
            let r = delete_submission(store, data_dir, id).map_err(failure)?;
            println!(
                "deleted submission {id} ({}, project {})",
                r.kind, r.project
            );
            if let (true, Some((repo, branch))) = (r.cleared_repo_state, row) {
                println!("repo state cleared for {repo}@{branch}; the next submission is treated as first");
            }
        }
        ["candidate", "list", slug] => {
            let project = project_id(store, slug)?;
            let state = match v("state") {
                None => None,
                Some(s @ ("pending" | "accepted" | "rejected")) => Some(s),
                Some(_) => return fail("--state phải là pending, accepted hoặc rejected"),
            };
            let items = store
                .read(|c| list_candidates(c, project, state))
                .map_err(failure)?;
            for c in items {
                let text: String = c
                    .text
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(120)
                    .collect();
                println!(
                    "{}",
                    [
                        c.id.to_string(),
                        c.state,
                        c.repo,
                        c.session_id.to_string(),
                        text
                    ]
                    .join("\t")
                );
            }
        }
        ["candidate", action @ ("accept" | "reject"), raw] => {
            let id = id_arg(raw)?;
            let Some(slug) = v("project").filter(|s| !s.is_empty()) else {
                return fail("thiếu --project <slug>");
            };
            project_id(store, slug)?;
            let Some(as_name) = v("as").filter(|s| !s.is_empty()) else {
                return fail("thiếu --as <user> (admin hoặc dev đang duyệt)");
            };
            let actor: Option<User> = store
                .read(|c| {
                    Ok(c.query_row(
                        "SELECT id, name, role FROM users WHERE name = ?1 AND role IN ('admin', 'dev') AND revoked_at IS NULL",
                        [as_name],
                        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
                    )
                    .optional()?)
                })
                .map_err(failure)?
                .map(|(id, name, role)| User { id, name, role: role.parse().unwrap_or(Role::Dev) });
            let Some(actor) = actor else {
                return fail(format!(
                    "--as {as_name}: không phải admin hoặc dev còn hiệu lực"
                ));
            };
            if *action == "reject" {
                reject_candidate(store, &actor, slug, id).map_err(failure)?;
                println!("ứng viên {raw} đã bị từ chối bởi {}", actor.name);
            } else {
                let Some(kind) = v("kind").filter(|k| KNOWLEDGE_KINDS.contains(k)) else {
                    return fail("--kind phải là decision, convention, fact hoặc guide");
                };
                let Some(title) = v("title").filter(|t| !t.is_empty()) else {
                    return fail("thiếu --title <t>");
                };
                let extra = AcceptExtra {
                    agent: Some("admin-cli".into()),
                    ..AcceptExtra::default()
                };
                let key = accept_candidate(store, data_dir, &actor, slug, id, kind, title, &extra)
                    .map_err(failure)?;
                println!(
                    "ứng viên {raw} thành mục tri thức {key} (duyệt bởi {})",
                    actor.name
                );
            }
        }
        ["repo", "list"] => {
            for r in list_repos(store, None).map_err(failure)? {
                let conventions = serde_json::to_value(r.conventions)
                    .ok()
                    .and_then(|c| c.as_str().map(String::from))
                    .unwrap_or_default();
                println!(
                    "{}",
                    [r.project, r.repo, r.origin, conventions, r.default_branch].join("\t")
                );
            }
        }
        ["log", "scrub"] => {
            let r = scrub_tool_log(store, p.dry_run).map_err(failure)?;
            println!("đã xem {} dòng tool_log", r.examined);
            if p.dry_run {
                println!("sẽ viết lại {} dòng (--dry-run: chưa ghi gì)", r.rewritten);
            } else {
                println!("đã viết lại {} dòng", r.rewritten);
            }
        }
        ["stats"] => {
            let days = match v("days") {
                None => 30,
                Some(d) => match d.trim().parse::<i64>() {
                    Ok(n) if n >= 1 => n,
                    _ => return fail("--days phải là số nguyên dương"),
                },
            };
            let s = usage_stats(store, days as f64).map_err(failure)?;
            println!("{days} ngày gần nhất");
            println!("calls\t{}", s.calls);
            println!("served\t{} byte", s.served);
            println!("source\t{} byte", s.source);
            println!("saved_ratio\t{:.1}%", s.saved_ratio * 100.0);
            println!("reuse\t{}", s.reuse);
            for (tool, n) in &s.by_tool {
                println!("tool {tool}\t{n}");
            }
        }
        ["project", "add", slug, name] => {
            let Some(branch) = v("default-branch").filter(|b| !b.is_empty()) else {
                return fail("thiếu --default-branch <b>");
            };
            let exists = store
                .read(|c| {
                    Ok(
                        c.query_row("SELECT 1 FROM projects WHERE slug = ?1", [slug], |_| Ok(()))
                            .optional()?
                            .is_some(),
                    )
                })
                .map_err(failure)?;
            if exists {
                return fail(format!("project {slug} đã tồn tại"));
            }
            store
                .write(|c| {
                    Ok(c.execute(
                        "INSERT INTO projects(slug, name, default_branch) VALUES (?1, ?2, ?3)",
                        [slug, name, branch],
                    )?)
                })
                .map_err(failure)?;
            println!("project {slug} đã tạo");
        }
        _ => return fail(USAGE),
    }
    Ok(())
}
