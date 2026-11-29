//! plugin/core/tools/index.ts: reading a file of the project (which the script SDK shares) and the hub_index tool that stores a file or a
//! text in the output store.
use super::{fail, ok, ToolCtx, ToolResult};
use crate::output_store::{OutputKind, Put};
use crate::sandbox_policy::is_inside;
use crate::session_log::is_sensitive_path;
use crate::usage::report_usage;
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;

pub const INDEX_MAX_BYTES: u64 = 50 * 1024 * 1024;
const BINARY_SNIFF: usize = 8192;
const LABEL_SHOWN: usize = 200;

/// The first bytes of a file hold a NUL: treat as binary.
fn looks_binary(file: &Path) -> std::io::Result<bool> {
    let mut buf = vec![0u8; BINARY_SNIFF];
    let n = std::fs::File::open(file)?.read(&mut buf)?;
    Ok(buf[..n].contains(&0))
}

/// The file text, or a Vietnamese refusal. Checks the real path (symlinks followed) for location, secret name, kind, size and binary content.
pub fn read_project_file(asked: &str, cwd: &Path, project_dir: &Path) -> Result<String, String> {
    let joined = crate::repo::resolve(cwd, Path::new(asked));
    if is_sensitive_path(&joined.to_string_lossy()) {
        return Err("từ chối: file chứa secret".into());
    }
    if !is_inside(&joined, project_dir) {
        return Err("path phải nằm trong thư mục dự án".into());
    }
    let real = std::fs::canonicalize(&joined).map_err(|_| "không tìm thấy file".to_string())?;
    if !is_inside(&real, project_dir) {
        return Err("path phải nằm trong thư mục dự án".into());
    }
    if is_sensitive_path(&real.to_string_lossy()) {
        return Err("từ chối: file chứa secret".into());
    }
    let unreadable = || "không đọc được file".to_string();
    let meta = std::fs::metadata(&real).map_err(|_| unreadable())?;
    if !meta.is_file() {
        return Err("path không phải file".into());
    }
    if meta.len() > INDEX_MAX_BYTES {
        return Err("file lớn hơn 50 MB".into());
    }
    if looks_binary(&real).map_err(|_| unreadable())? {
        return Err("file nhị phân, không cất được".into());
    }
    let buf = std::fs::read(&real).map_err(|_| unreadable())?;
    if buf.len() as u64 > INDEX_MAX_BYTES {
        return Err("file lớn hơn 50 MB".into());
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

pub fn index_tool(args: &Value, ctx: &ToolCtx) -> ToolResult {
    let label = args
        .get("label")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if label.is_empty() {
        return fail("thiếu label");
    }
    let path = args.get("path").and_then(Value::as_str);
    let text = args.get("text").and_then(Value::as_str);
    if path.is_some() == text.is_some() {
        return fail("truyền đúng một trong path hoặc text");
    }
    if path.is_some_and(|p| p.trim().is_empty()) {
        return fail("path rỗng");
    }
    let content = match (path, text) {
        (Some(p), _) => match read_project_file(p, &ctx.cwd, &ctx.project_dir) {
            Ok(t) => t,
            Err(e) => return fail(e),
        },
        (None, Some(t)) => {
            if t.len() as u64 > INDEX_MAX_BYTES {
                return fail("text lớn hơn 50 MB");
            }
            t.to_string()
        }
        (None, None) => unreachable!("exactly one of path and text"),
    };
    if content.is_empty() {
        return fail("không có nội dung để cất");
    }
    let Some(s) = (ctx.store)() else {
        return fail("không mở được kho output cục bộ");
    };
    let bytes = content.len();
    let kind = if path.is_some() {
        OutputKind::File
    } else {
        OutputKind::Text
    };
    let put = match s.put(&Put::new(&ctx.session, label, &content).kind(kind)) {
        Ok(p) => p,
        Err(e) => return fail(e.to_string()),
    };
    let reply = json!({"id": put.id, "label": label.chars().take(LABEL_SHOWN).collect::<String>(), "chunks": put.chunks, "bytes": bytes}).to_string();
    report_usage("hub_index", reply.len() as u64, bytes as u64);
    let _ = s.record_usage(&ctx.session, "hub_index", reply.len() as i64, bytes as i64); // best effort
    ok(reply)
}
