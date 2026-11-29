//! plugin/core/tools/resume.ts: hub_resume. Reads the session journal back after the context was compacted: a state block of at most
//! 2048 bytes (what is being done, files edited, latest commands, open errors, saved results), or one whole record (paged by cursor).
use super::{fail, ok, ToolCtx, ToolResult};
use crate::journal::{load_journal, update_journal, Journal};
use crate::output_store::NamedRow;
use crate::repo::{cached_context, root_of_dir, RepoContext};
use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::LazyLock;

const LIMIT: usize = 2048;
const LINE_CHARS: usize = 160;
const SAVED_MAX: usize = 10;

/// Progressively tighter shapes of the state block; the first one that fits in LIMIT bytes is used.
struct Shape {
    files: usize,
    cmds: usize,
    errs: usize,
    line: usize,
}

const SHAPES: [Shape; 5] = [
    Shape {
        files: 8,
        cmds: 5,
        errs: 3,
        line: LINE_CHARS,
    },
    Shape {
        files: 5,
        cmds: 4,
        errs: 3,
        line: LINE_CHARS,
    },
    Shape {
        files: 4,
        cmds: 3,
        errs: 2,
        line: 100,
    },
    Shape {
        files: 3,
        cmds: 2,
        errs: 1,
        line: 60,
    },
    Shape {
        files: 2,
        cmds: 1,
        errs: 1,
        line: 40,
    },
];

/// A journal record as far as hub_resume reads it; a malformed one reads as an empty record.
#[derive(Debug, Clone, Default, Deserialize)]
struct Rec {
    #[serde(default)]
    kind: String,
    text: Option<String>,
    file: Option<String>,
    line: Option<i64>,
    end_line: Option<i64>,
    exit_code: Option<i64>,
    #[serde(default)]
    at: String,
}

struct Numbered {
    seq: i64,
    rec: Rec,
}

/// The record at index i of `records` has seq next_seq - records.length + i + 1 (journal.rs); a journal without next_seq counts from 1.
fn numbered(j: &Journal) -> Vec<Numbered> {
    let recs = j.records.as_deref().unwrap_or(&[]);
    let base = j.next_seq.map_or(recs.len() as i64, |n| n as i64) - recs.len() as i64;
    recs.iter()
        .enumerate()
        .map(|(i, v)| Numbered {
            seq: base + i as i64 + 1,
            rec: serde_json::from_value(v.clone()).unwrap_or_default(),
        })
        .collect()
}

fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

fn one_line(s: &str) -> String {
    static WS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\s\u{feff}]+").unwrap());
    js_trim(&WS.replace_all(s, " ")).to_string()
}

fn first_line(s: &str) -> &str {
    js_trim(s.split('\n').next().unwrap_or(""))
}

/// The key a later command must share to close an open error: the command or label itself, without a stored-output id.
fn key_of(r: &Rec) -> String {
    static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" #\S+$").unwrap());
    ID.replace(first_line(r.text.as_deref().unwrap_or("")), "")
        .into_owned()
}

/// Cuts to at most `bytes` bytes without splitting a character.
fn cut_bytes(s: &str, bytes: usize) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        if out.len() + ch.len_utf8() > bytes {
            break;
        }
        out.push(ch);
    }
    out
}

fn with_seq(text: &str, seq: Option<i64>, max: usize) -> String {
    let n = text.chars().count();
    if n <= max {
        return text.to_string();
    }
    match seq {
        Some(seq) => format!("… (seq {seq})"),
        None => format!("{}…", text.chars().take(max - 1).collect::<String>()),
    }
}

fn saved_lines(saved: &[NamedRow], now: i64) -> Vec<String> {
    let age = |ms: i64| {
        let m = ((now - ms) / 60_000).max(0);
        if m < 60 {
            format!("{m} phút")
        } else if m < 1440 {
            format!("{} giờ", m / 60)
        } else {
            format!("{} ngày", m / 1440)
        }
    };
    let size = |b: i64| {
        if b < 1024 {
            format!("{b} B")
        } else {
            let tenths = (b * 10 + 512) / 1024; // toFixed(1): halves round up
            format!("{}.{} KB", tenths / 10, tenths % 10)
        }
    };
    let mut lines = vec!["Đã lưu:".to_string()];
    lines.extend(
        saved
            .iter()
            .take(SAVED_MAX)
            .map(|r| format!("- {} ({}, {})", r.name, size(r.bytes), age(r.updated_at))),
    );
    if saved.len() > SAVED_MAX {
        lines.push(format!("+{} khác", saved.len() - SAVED_MAX));
    }
    lines
}

fn state_block(items: &[Numbered], j: &Journal, shape: &Shape, saved: &[NamedRow]) -> String {
    let last = |kind: &str| items.iter().rev().find(|n| n.rec.kind == kind);
    let doing = last("user")
        .or_else(|| last("compaction"))
        .or_else(|| last("conclusion"));
    let doing_line = doing.map_or("(chưa có yêu cầu nào trong sổ)".to_string(), |d| {
        with_seq(
            &one_line(d.rec.text.as_deref().unwrap_or("")),
            Some(d.seq),
            shape.line,
        )
    });

    let mut files: Vec<&str> = vec![];
    for n in items.iter().rev() {
        if n.rec.kind == "edit" {
            if let Some(f) = n.rec.file.as_deref().filter(|f| !f.is_empty()) {
                if !files.contains(&f) {
                    files.push(f);
                }
            }
        }
    }
    for f in j.edited.iter().rev() {
        if !files.contains(&f.as_str()) {
            files.push(f);
        }
    }
    let shown = &files[..files.len().min(shape.files)];
    let file_line = if files.is_empty() {
        "(chưa sửa file nào)".to_string()
    } else {
        let more = if files.len() > shown.len() {
            format!(" +{} file nữa", files.len() - shown.len())
        } else {
            String::new()
        };
        with_seq(&format!("{}{more}", shown.join(", ")), None, shape.line)
    };

    let cmds: Vec<&Numbered> = items.iter().filter(|n| n.rec.kind == "command").collect();
    let exit_of = |r: &Rec| r.exit_code.map_or("?".to_string(), |c| c.to_string());
    let cmd_lines: Vec<String> = cmds[cmds.len().saturating_sub(shape.cmds)..]
        .iter()
        .rev()
        .map(|n| {
            format!(
                "- {}",
                with_seq(
                    &format!(
                        "{} → {}",
                        one_line(first_line(n.rec.text.as_deref().unwrap_or(""))),
                        exit_of(&n.rec)
                    ),
                    Some(n.seq),
                    shape.line
                )
            )
        })
        .collect();

    // an error stays open while the newest run of that command (same label or command) still failed
    let mut newest: std::collections::HashMap<String, &Numbered> = std::collections::HashMap::new();
    for n in &cmds {
        newest.insert(key_of(&n.rec), n);
    }
    let mut open: Vec<&Numbered> = newest
        .into_values()
        .filter(|n| n.rec.exit_code.is_some_and(|c| c != 0))
        .collect();
    open.sort_by(|a, b| b.seq.cmp(&a.seq));
    let err_lines: Vec<String> = open
        .iter()
        .take(shape.errs)
        .map(|n| {
            let text = n.rec.text.as_deref().unwrap_or("");
            let error = text.split('\n').nth(1).filter(|e| !e.is_empty());
            let tail = error.map_or(String::new(), |e| format!(" · {}", one_line(e)));
            format!(
                "- {}",
                with_seq(
                    &format!("{} → {}{tail}", one_line(first_line(text)), exit_of(&n.rec)),
                    Some(n.seq),
                    shape.line
                )
            )
        })
        .collect();

    let mut lines = vec![
        "Đang làm:".to_string(),
        format!("- {doing_line}"),
        "File đã sửa:".to_string(),
        format!("- {file_line}"),
        "Lệnh gần nhất:".to_string(),
    ];
    lines.extend(if cmd_lines.is_empty() {
        vec!["- (chưa có)".to_string()]
    } else {
        cmd_lines
    });
    lines.push("Lỗi đang mở:".to_string());
    lines.extend(if err_lines.is_empty() {
        vec!["- (không)".to_string()]
    } else {
        err_lines
    });
    if !saved.is_empty() {
        lines.extend(saved_lines(
            saved,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as i64),
        ));
    }
    lines.join("\n")
}

/// The session whose journal to read: the one the hooks last saw in this repo, else the repo's most recently written journal.
fn pick_journal(repo: &RepoContext, root: &Path, tool: &ToolCtx) -> Option<Journal> {
    let id = (tool.store)().and_then(|s| s.current_session(&root.to_string_lossy()).ok().flatten());
    let read = |sid: &str| update_journal(repo, sid, |_| {}).or_else(|| load_journal(repo, sid)); // the update folds in records hooks queued
    if let Some(own) = id.as_deref().and_then(read) {
        return Some(own);
    }
    let dir = repo.workdir.join("sessions");
    let mut files: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let stem = name.strip_suffix(".json")?.to_string();
            Some((e.metadata().ok()?.modified().ok()?, stem))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    read(&files.first()?.1)
}

fn record_view(n: &Numbered, cursor: usize) -> String {
    let r = &n.rec;
    let mut head0 = format!("seq {} · {} · {}", n.seq, r.kind, r.at);
    if let Some(c) = r.exit_code {
        head0 += &format!(" · exit {c}");
    }
    if let Some(f) = r.file.as_deref().filter(|f| !f.is_empty()) {
        head0 += &format!(" · {f}");
        if let Some(l) = r.line.filter(|l| *l != 0) {
            head0 += &format!(":{l}");
            if let Some(e) = r.end_line.filter(|e| *e != 0) {
                head0 += &format!("-{e}");
            }
        }
    }
    let head = if head0.len() <= 300 {
        head0
    } else {
        format!("{}…", cut_bytes(&head0, 299))
    }; // a very long file path must not eat the page
    let chars: Vec<char> = r.text.as_deref().unwrap_or("").chars().collect();
    let tail = |next: usize| {
        format!(
            "\n… còn tiếp: hub_resume {}",
            json!({"seq": n.seq, "cursor": next.to_string()})
        )
    };
    let budget = LIMIT as i64 - head.len() as i64 - 1 - tail(chars.len()).len() as i64;
    let (mut end, mut used) = (cursor.min(chars.len()), 0i64);
    if end < chars.len() {
        used += chars[end].len_utf8() as i64; // always move on by one character at least
        end += 1;
    }
    while end < chars.len() {
        let b = chars[end].len_utf8() as i64;
        if used + b > budget {
            break;
        }
        used += b;
        end += 1;
    }
    let body: String = chars[cursor.min(chars.len())..end].iter().collect();
    format!(
        "{head}\n{body}{}",
        if end < chars.len() {
            tail(end)
        } else {
            String::new()
        }
    )
}

pub fn resume_tool(args: &Value, ctx: &ToolCtx) -> ToolResult {
    let root = root_of_dir(&ctx.project_dir);
    let repo = root.as_deref().and_then(cached_context);
    let (Some(root), Some(repo)) = (root, repo) else {
        return ok("Thư mục này chưa ghi danh với hub (không có .ctxhub/repo.json), nên chưa có sổ phiên để đọc lại.");
    };
    let Some(j) = pick_journal(&repo, &root, ctx) else {
        return ok("Repo này chưa có sổ phiên nào (chưa có phiên nào chạy hook ở đây).");
    };
    let items = numbered(&j);
    let seq = match args.get("seq") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_f64().filter(|f| f.fract() == 0.0) {
            Some(f) => Some(f as i64),
            None => return fail("seq phải là số nguyên"),
        },
    };
    let Some(seq) = seq else {
        let saved = (ctx.store)()
            .and_then(|s| s.list_named(&ctx.project_dir.to_string_lossy()).ok())
            .unwrap_or_default();
        // when space is tight the saved list goes first: each shape is tried with it, then without it, before the next (tighter) shape
        for shape in &SHAPES {
            if !saved.is_empty() {
                let with_saved = state_block(&items, &j, shape, &saved);
                if with_saved.len() <= LIMIT {
                    return ok(with_saved);
                }
            }
            let block = state_block(&items, &j, shape, &[]);
            if block.len() <= LIMIT {
                return ok(block);
            }
        }
        return ok(cut_bytes(
            &state_block(&items, &j, &SHAPES[SHAPES.len() - 1], &[]),
            LIMIT,
        ));
    };
    let Some(hit) = items.iter().find(|n| n.seq == seq) else {
        let range = match (items.first(), items.last()) {
            (Some(a), Some(b)) => format!("sổ đang giữ seq {}–{}", a.seq, b.seq),
            _ => "sổ đang trống".to_string(),
        };
        return ok(format!("seq {seq} đã trôi khỏi sổ ({range})."));
    };
    let cursor = match args.get("cursor") {
        None | Some(Value::Null) => Some(0.0),
        Some(Value::String(s)) => Some(if s.trim().is_empty() {
            0.0
        } else {
            s.trim().parse::<f64>().unwrap_or(f64::NAN)
        }),
        Some(v) => v.as_f64(),
    };
    match cursor.filter(|c| c.fract() == 0.0 && *c >= 0.0) {
        Some(c) => ok(record_view(hit, c as usize)),
        None => fail("cursor không hợp lệ"),
    }
}
