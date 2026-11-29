//! plugin/core/tools/ops.ts: hub_stats, hub_doctor, hub_purge: what the tools saved, whether the setup works, and a confirmed way to
//! empty the store.
use super::{fail, ok, ToolCtx, ToolResult};
use crate::config::{read_config, read_token, Mode};
use crate::output_store::{Purge, UsageRow};
use crate::repo::root_of_dir;
use crate::sandbox_config::{context_mode_on, home_dir};
use ctxhub_core::config::config_dir;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

const DAY_MS: i64 = 86_400_000;
const PREFIX: &str = "mcp__plugin_context-hub_context-hub__";
const HUB_PLUGIN: &str = "context-hub@";

/// The 5 tools settings.json allows without asking (their full names).
pub fn doctor_allow() -> Vec<String> {
    [
        "hub_find_output",
        "hub_resume",
        "hub_stats",
        "hub_doctor",
        "hub_index",
    ]
    .iter()
    .map(|n| format!("{PREFIX}{n}"))
    .collect()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

// ---------------------------------------------------------------- stats

/// Share of the source bytes that stayed out of the agent's context.
fn kept(served: i64, source: i64) -> String {
    if source > 0 {
        format!(
            "{}%",
            (((1.0 - served as f64 / source as f64) * 100.0).round() as i64).max(0)
        )
    } else {
        "-".to_string()
    }
}

fn usage_lines(title: &str, rows: &[UsageRow]) -> Vec<String> {
    if rows.is_empty() {
        return vec![format!("{title}: chưa có lượt gọi")];
    }
    let mut lines = vec![format!("{title}:")];
    for r in rows {
        lines.push(format!(
            "  {}: {} lượt, gốc {} B, agent nhận {} B, giữ lại {}",
            r.tool,
            r.calls,
            r.source,
            r.served,
            kept(r.served, r.source)
        ));
    }
    let (calls, served, source) = rows.iter().fold((0, 0, 0), |a, r| {
        (a.0 + r.calls, a.1 + r.served, a.2 + r.source)
    });
    lines.push(format!(
        "  tổng: {calls} lượt, gốc {source} B, agent nhận {served} B, giữ lại {}",
        kept(served, source)
    ));
    lines
}

/// Local numbers only. The hub has no per-user usage mode, so the server line says so instead of guessing or merging.
pub fn stats_tool(ctx: &ToolCtx) -> ToolResult {
    let Some(s) = (ctx.store)() else {
        return fail("không mở được kho output cục bộ");
    };
    let read = || -> anyhow::Result<Vec<String>> {
        let mut lines = vec![format!(
            "id phiên này: {} (hub_purge session: \"current\" xóa output của phiên này)",
            ctx.session
        )];
        lines.extend(usage_lines(
            "phiên này",
            &s.usage_since(0, Some(&ctx.session))?,
        ));
        lines.extend(usage_lines(
            "7 ngày",
            &s.usage_since(now_ms() - 7 * DAY_MS, None)?,
        ));
        let st = s.stats()?;
        let kinds = st
            .by_kind
            .iter()
            .map(|(k, n)| format!("{k} {n}"))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!(
            "kho: {} mục, {} B{}",
            st.outputs,
            st.bytes,
            if kinds.is_empty() {
                String::new()
            } else {
                format!(" ({kinds})")
            }
        ));
        lines.push("server: không có (hub chưa có thống kê theo người dùng; số trên là của máy này, không cộng với server)".to_string());
        Ok(lines)
    };
    match read() {
        Ok(lines) => ok(lines.join("\n")),
        Err(_) => fail("đọc thống kê lỗi"),
    }
}

// ---------------------------------------------------------------- doctor

fn read_json(file: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()
}

fn reachable(server_url: &str) -> bool {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(2)))
        .build()
        .into();
    agent
        .get(format!("{}/health", server_url.trim_end_matches('/')))
        .call()
        .is_ok_and(|r| r.status().is_success())
}

fn fts5_works() -> bool {
    rusqlite::Connection::open_in_memory()
        .and_then(|c| c.execute_batch("CREATE VIRTUAL TABLE t USING fts5(x)"))
        .is_ok()
}

/// The folder the fix commands name: the config's install_dir, else the folder of the running binary.
fn install_dir() -> String {
    read_config()
        .map(|c| c.install_dir)
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.to_string_lossy().into_owned()))
                .unwrap_or_default()
        })
}

/// hub_doctor. The fix commands name the `ctxhub` binary's subcommands (`<install>/ctxhub admin init`, `<install>/ctxhub serve`).
pub fn doctor_tool_in(ctx: &ToolCtx, home: &Path) -> ToolResult {
    doctor_tool_in_env(ctx, home, &|k| std::env::var(k).ok())
}

/// [doctor_tool_in] with the environment given: the user settings files are those the Bash rules read
/// ([ctxhub_core::config::claude_user_settings_files]) plus `~/.claude/settings.local.json`.
pub fn doctor_tool_in_env(
    ctx: &ToolCtx,
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
) -> ToolResult {
    let cfg = read_config();
    let install = install_dir();
    let init = format!("{install}/ctxhub admin init");
    let root = root_of_dir(&ctx.project_dir).unwrap_or_else(|| ctx.project_dir.clone());
    let mut files: Vec<PathBuf> = ctxhub_core::config::claude_user_settings_files(env, home);
    for f in [
        home.join(".claude").join("settings.local.json"),
        root.join(".claude").join("settings.json"),
        root.join(".claude").join("settings.local.json"),
    ] {
        if !files.contains(&f) {
            files.push(f);
        }
    }
    let settings: Vec<Value> = files
        .iter()
        .filter_map(|f| read_json(f))
        .filter(Value::is_object)
        .collect();
    let mut lines: Vec<String> = vec![];
    let dir = config_dir();

    let token = read_token();
    match (&cfg, &token) {
        (None, _) => lines.push(format!(
            "LỖI cấu hình + token: không đọc được {}: {init}",
            dir.join("config.json").display()
        )),
        (_, None) => lines.push(format!(
            "LỖI cấu hình + token: thiếu token trong {}: {init}",
            dir.join("token").display()
        )),
        _ => lines.push("ĐẠT cấu hình + token".to_string()),
    }

    match &cfg {
        None => lines.push(format!("LỖI hub tới được: chưa có server_url: {init}")),
        Some(c) if reachable(&c.server_url) => lines.push("ĐẠT hub tới được".to_string()),
        Some(c) if c.mode == Mode::Local => lines.push(format!("LỖI hub tới được: {} không trả lời: mở phiên Claude Code mới (plugin tự bật server local) hoặc chạy {install}/ctxhub serve", c.server_url)),
        Some(c) => lines.push(format!(
            "LỖI hub tới được: {url} không trả lời: kiểm tra: gọi hub_fetch với url {url}/health; nếu sai thì sửa server_url trong {file}",
            url = c.server_url,
            file = dir.join("config.json").display()
        )),
    }

    if (ctx.store)().is_none() {
        lines.push(format!(
            "LỖI kho mở được + FTS5: không mở được {}: chạy `rm -rf {}` rồi gọi lại hub_doctor",
            dir.join("sandbox").join("outputs.db").display(),
            dir.join("sandbox").display()
        ));
    } else if !fts5_works() {
        lines.push(
            "LỖI kho mở được + FTS5: bản SQLite không có FTS5: dựng lại ctxhub với SQLite có FTS5"
                .to_string(),
        );
    } else {
        lines.push("ĐẠT kho mở được + FTS5".to_string());
    }

    let hook_on = settings.iter().any(|j| {
        j.get("enabledPlugins")
            .and_then(Value::as_object)
            .is_some_and(|p| {
                p.iter()
                    .any(|(k, v)| k.starts_with(HUB_PLUGIN) && *v == Value::Bool(true))
            })
    });
    lines.push(if hook_on { "ĐẠT hook hub đã bật".to_string() } else { "LỖI hook hub: plugin chưa bật trong enabledPlugins: claude plugin enable context-hub@context-hub".to_string() });

    let allow: HashSet<&str> = settings
        .iter()
        .filter_map(|j| j.get("permissions")?.get("allow")?.as_array())
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let missing: Vec<String> = doctor_allow()
        .into_iter()
        .filter(|n| !allow.contains(n.as_str()))
        .collect();
    if missing.is_empty() {
        lines.push("ĐẠT 5 tool được cho phép sẵn".to_string());
    } else {
        lines.push(format!(
            "LỖI 5 tool được cho phép sẵn: thiếu {}: thêm {} vào permissions.allow trong {}",
            missing
                .iter()
                .map(|n| &n[PREFIX.len()..])
                .collect::<Vec<_>>()
                .join(", "),
            missing
                .iter()
                .map(|n| format!("\"{n}\""))
                .collect::<Vec<_>>()
                .join(", "),
            files[0].display()
        ));
    }

    if files.iter().any(|f| context_mode_on(f)) {
        lines.push("CHÚ Ý context-mode đang bật: hộp cách ly của hub đứng ngoài (hub_exec vẫn dùng được, hook không chặn lệnh); muốn dùng hộp của hub đặt CTXHUB_SANDBOX=force".to_string());
    }
    ok(lines.join("\n"))
}

pub fn doctor_tool(ctx: &ToolCtx) -> ToolResult {
    doctor_tool_in(ctx, &home_dir())
}

// ---------------------------------------------------------------- purge

pub fn purge_tool(args: &Value, ctx: &ToolCtx) -> ToolResult {
    if args.get("confirm") != Some(&Value::Bool(true)) {
        return fail("cần confirm: true để xóa");
    }
    let mut scopes: Vec<Purge> = vec![];
    if let Some(s) = args
        .get("session")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        scopes.push(Purge::Session(if s == "current" {
            ctx.session.clone()
        } else {
            s.to_string()
        }));
    }
    if let Some(l) = args
        .get("label")
        .and_then(Value::as_str)
        .filter(|l| !l.is_empty())
    {
        scopes.push(Purge::Label(l.to_string()));
    }
    if args.get("all") == Some(&Value::Bool(true)) {
        scopes.push(Purge::All);
    }
    if scopes.len() != 1 {
        return fail("truyền đúng một phạm vi: session, label hoặc all");
    }
    let Some(s) = (ctx.store)() else {
        return fail("không mở được kho output cục bộ");
    };
    match s.purge(scopes.remove(0)) {
        Ok(removed) => ok(json!({"removed": removed}).to_string()),
        Err(_) => fail("xóa output lỗi"),
    }
}
