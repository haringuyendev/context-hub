//! plugin/core/tools/exec.ts: hub_exec. Runs a script, keeps the whole output in the local store when it does not fit the reply, and
//! answers with an excerpt (intent matches, head, errors, tail) plus a pointer for hub_find_output.
use super::{fail, ok, ToolCtx, ToolResult, REPLY_LIMIT};
use crate::bash_rules::{bash_rule_for, BashRule};
use crate::output_store::{FindOpts, OutputKind, Put};
use crate::sandbox_config::home_dir;
use crate::sandbox_policy::is_inside;
use crate::sandbox_run::build_excerpt;
use crate::script_run::{run, Language, ScriptOpts, SCRIPT_TIMEOUT_MS};
use crate::session_log::is_sensitive_command;
use crate::usage::report_usage;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const FIND_BYTES: usize = 256 * 1024;
/// The first line goes to the store whole (capped only to bound memory): it masks secrets, then cuts the label.
const LINE_CAP: usize = 4000;

/// Key order is the TS reply's: exit_code, bytes, stored, excerpt, then id and more when the output was stored.
#[derive(Debug, Clone, Serialize)]
struct Reply {
    exit_code: i32,
    bytes: usize,
    stored: bool,
    excerpt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    more: Option<String>,
}

/// The Vietnamese refusal for a shell snippet (Bash deny/ask rule, secret file), or None when it may run.
pub fn check_shell(code: &str, ctx: &ToolCtx) -> Option<String> {
    match bash_rule_for(code, &ctx.cwd, &home_dir(), Some(&ctx.project_dir)) {
        Some(BashRule::Deny) => {
            return Some("từ chối: lệnh bị cấm bởi luật Bash trong settings".into())
        }
        Some(BashRule::Ask) => {
            return Some("lệnh cần anh xác nhận: chạy bằng Bash để Claude Code hỏi anh".into())
        }
        None => {}
    }
    is_sensitive_command(code).then(|| "từ chối: file chứa secret".to_string())
}

/// The directory a tool runs in: the asked cwd (inside the project, must exist) or the start directory; or an error text.
pub fn resolve_cwd(asked: Option<&Value>, ctx: &ToolCtx) -> Result<PathBuf, String> {
    let asked = match asked {
        None => return Ok(ctx.cwd.clone()),
        Some(Value::String(s)) if s.is_empty() => return Ok(ctx.cwd.clone()),
        Some(Value::String(s)) => crate::repo::resolve(&ctx.cwd, Path::new(s)),
        Some(_) => PathBuf::new(),
    };
    if asked.as_os_str().is_empty() || !asked.is_dir() {
        return Err("cwd không tồn tại hoặc không phải thư mục".into());
    }
    if !is_inside(&asked, &ctx.project_dir) {
        return Err("cwd phải nằm trong thư mục dự án".into());
    }
    Ok(asked)
}

/// A short name for the stored output: language, a fingerprint of the code and its first line; never the whole script.
fn exec_label(language: &str, code: &str) -> String {
    let fp: String = Sha256::digest(code.as_bytes())
        .iter()
        .take(4)
        .map(|b| format!("{b:02x}"))
        .collect();
    let first = code.trim().split(['\n', '\r']).next().unwrap_or("");
    format!(
        "hub_exec {language} [{fp}] {}",
        first.chars().take(LINE_CAP).collect::<String>()
    )
}

fn size(r: &Reply) -> usize {
    serde_json::to_string(r).map_or(usize::MAX, |s| s.len())
}

/// Excerpt that makes the whole JSON reply fit the limit (escaping can inflate it, so the budget shrinks until it does).
fn fit_excerpt(
    base: &Reply,
    text: &str,
    intent: &str,
    limit: usize,
    pool: Option<&[String]>,
) -> String {
    let mut budget = limit as i64 - size(base) as i64;
    for _ in 0..12 {
        if budget <= 0 {
            break;
        }
        let excerpt = build_excerpt(text, intent, budget as usize, pool);
        let over = size(&Reply {
            excerpt: excerpt.clone(),
            ..base.clone()
        }) as i64
            - limit as i64;
        if over <= 0 {
            return excerpt;
        }
        budget -= over + 1;
    }
    String::new()
}

/// The timeout asked for, in ms: the default when it is not a number.
pub fn timeout_of(v: Option<&Value>) -> u64 {
    match v.and_then(Value::as_f64) {
        Some(n) if n.is_finite() => n.max(1.0).ceil() as u64,
        _ => SCRIPT_TIMEOUT_MS,
    }
}

pub fn exec_tool(args: &Value, ctx: &ToolCtx) -> ToolResult {
    let language = args.get("language").and_then(Value::as_str).unwrap_or("");
    let code = args.get("code").and_then(Value::as_str).unwrap_or("");
    let Some(lang) = Language::parse(language) else {
        return fail("language phải là shell, javascript hoặc typescript");
    };
    if code.trim().is_empty() {
        return fail("thiếu code");
    }
    let cwd = match resolve_cwd(args.get("cwd"), ctx) {
        Ok(d) => d,
        Err(e) => return fail(e),
    };
    if lang == Language::Shell {
        if let Some(refusal) = check_shell(code, ctx) {
            return fail(refusal);
        }
    }
    let Some(s) = (ctx.store)() else {
        return fail("không mở được kho output cục bộ");
    };

    let r = match run(ScriptOpts::new(
        lang,
        code,
        cwd,
        timeout_of(args.get("timeout_ms")),
        ctx.project_dir.clone(),
    )) {
        Ok(r) => r,
        Err(e) => return fail(e.to_string()),
    };
    let bytes = r.stdout.len();
    let limit = ctx.reply_limit.unwrap_or(REPLY_LIMIT).min(REPLY_LIMIT);
    let exit_code = r.exit.unwrap_or(-1);
    let small = Reply {
        exit_code,
        bytes,
        stored: false,
        excerpt: r.stdout.clone(),
        id: None,
        more: None,
    };
    let mut reply = small.clone();
    if bytes > limit || size(&small) > limit {
        let label = exec_label(language, code);
        let put = s
            .put(&Put::new(&ctx.session, &label, &r.stdout).kind(OutputKind::Exec))
            .ok();
        let intent = args
            .get("intent")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let mut base = Reply {
            exit_code,
            bytes,
            stored: put.is_some(),
            excerpt: String::new(),
            id: None,
            more: None,
        };
        if let Some(p) = &put {
            base.id = Some(p.id.clone());
            let q = if intent.is_empty() { "error" } else { &intent };
            base.more = Some(format!(
                "hub_find_output({})",
                serde_json::json!({"q": q, "id": p.id})
            ));
        }
        let mut pool: Option<Vec<String>> = None;
        let mut wanted = intent.clone();
        if let (Some(p), false) = (&put, intent.is_empty()) {
            let opts = FindOpts {
                id: Some(p.id.clone()),
                max_bytes: Some(FIND_BYTES),
                ..Default::default()
            };
            match s.search(&intent, &opts) {
                Ok(found) => {
                    pool = Some(
                        found
                            .hits
                            .iter()
                            .flat_map(|h| h.text.split('\n').map(String::from).collect::<Vec<_>>())
                            .collect(),
                    )
                }
                Err(_) => wanted.clear(), // find failed: head, errors, tail
            }
        }
        let excerpt = fit_excerpt(&base, &r.stdout, &wanted, limit, pool.as_deref());
        reply = Reply { excerpt, ..base };
    }
    let text = serde_json::to_string(&reply).unwrap_or_default();
    if text.len() > limit {
        return fail(match &reply.id {
            Some(id) => format!("kết quả vượt giới hạn trả lời; output đã cất, id: {id}. Tìm bằng hub_find_output({{\"q\":\"…\",\"id\":\"{id}\"}})"),
            None => "kết quả vượt giới hạn trả lời".to_string(),
        });
    }
    report_usage("hub_exec", text.len() as u64, bytes as u64);
    let _ = s.record_usage(&ctx.session, "hub_exec", text.len() as i64, bytes as i64); // best effort
    ok(text)
}
