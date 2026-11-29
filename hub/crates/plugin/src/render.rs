//! The blocks the plugin injects into an agent's context (plugin/core/render.ts): the state of a repo at session start, recalled items for a
//! prompt, and the hint for a file. All text is Vietnamese, as the TS; every block is framed (frame.rs) and capped in bytes.
use crate::frame::{cut_bytes, frame_items, FrameLine};
use crate::repo::{git, relative, resolve, RepoContext};
use crate::session_log::SourceLabel;
use crate::types::{FileView, KnowledgeFileLine, NoteView, RecallItem, RepoStateView, Stale};
use regex::Regex;
use serde_json::Value;
use std::path::Path;
use std::sync::LazyLock;

const STATE_BYTES: usize = 4096;
const RECALL_BYTES: usize = 2048;
const FILE_HINT_BYTES: usize = 1024;
const SECTION_CHARS: usize = 300;
/// Knowledge lines shown in a state block.
const STATE_KNOWLEDGE_LINES: usize = 5;
/// Room a recalled knowledge body may take, so one item always fits the recall block with its title and source.
const RECALL_BODY_BYTES: usize = 1100;
/// A file hint line of a knowledge item (title, first line): short, so a few items and a note share 1,024 bytes.
const HINT_LINE_CHARS: usize = 120;
const MORE: &str = "… còn nữa, hỏi hub để xem tiếp";
const UNKNOWN_STALE: &str = "không kiểm được ghi chú còn đúng không";

/// `header` plus whole `items`, in order, while they fit; when some are left out the last line is `more`. Never above `max_bytes`.
pub fn cap_items(header: &str, items: &[String], max_bytes: usize, more: &str) -> String {
    let join = |count: usize, with_more: bool| -> String {
        let mut parts: Vec<&str> = vec![header];
        parts.extend(items[..count].iter().map(String::as_str));
        if with_more {
            parts.push(more);
        }
        parts.join("\n")
    };
    let mut count = 0;
    while count < items.len() && join(count + 1, false).len() <= max_bytes {
        count += 1;
    }
    if count == items.len() {
        return join(count, false);
    }
    while count > 0 && join(count, true).len() > max_bytes {
        count -= 1;
    }
    cut_bytes(&join(count, true), max_bytes).to_string()
}

static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

/// One line of at most `max` characters.
fn one_line(text: &str, max: usize) -> String {
    let flat = SPACES.replace_all(text, " ").trim().to_string();
    if flat.chars().count() > max {
        format!("{}…", flat.chars().take(max).collect::<String>())
    } else {
        flat
    }
}

fn source_line(source: &Value) -> String {
    format!(
        "source: {}",
        serde_json::to_string(source).unwrap_or_default()
    )
}

/// `s` up to its first `n` characters (the TS `slice` on text that is ASCII or BMP).
fn head(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// What staleness is counted from: a note, or a knowledge item's file refs with its last write as `created_at`.
struct StaleSubject<'a> {
    created_at: &'a str,
    commit: &'a str,
    files: &'a [String],
}

fn commits_stale(n: i64) -> String {
    if n == 0 {
        "chưa có commit nào đổi các file này từ khi ghi chú".into()
    } else {
        format!("{n} commit đã đổi file này từ khi ghi chú")
    }
}

/// The hub's count worded as `local_stale` words a local one; None when the hub sent none (an item with no file refs).
fn hub_stale(s: Option<&Stale>) -> Option<String> {
    Some(match s? {
        Stale::Unknown { .. } => UNKNOWN_STALE.to_string(),
        Stale::Commits { commits, .. } => commits_stale(*commits),
    })
}

/// The staleness line of a knowledge item that names `files`, for the file hint and recall alike. In the item's own folder (`ctx`, not a
/// git checkout) it is counted locally by modification time, as for a note. Otherwise the hub's count is worded: a git checkout has no
/// commit of the item to count from, and a project-wide item has no checkout (`ctx` None).
fn knowledge_stale(
    ctx: Option<&RepoContext>,
    updated_at: Option<&str>,
    stale: Option<&Stale>,
    files: &[String],
) -> Option<String> {
    if let (Some(ctx), Some(at)) = (ctx.filter(|c| !c.git), updated_at.filter(|a| !a.is_empty())) {
        if !files.is_empty() {
            return Some(local_stale_of(
                ctx,
                &StaleSubject {
                    created_at: at,
                    commit: "",
                    files,
                },
            ));
        }
    }
    hub_stale(stale)
}

/// Modification time of a note's file inside the folder, in ms; None when it is gone, not a file, or outside the folder.
fn mtime_of(ctx: &RepoContext, file: &str) -> Option<f64> {
    let full = resolve(&ctx.root, Path::new(file));
    let rel = relative(&ctx.root, &full);
    if rel.is_empty() || rel.starts_with("..") || Path::new(&rel).is_absolute() {
        return None;
    }
    let md = std::fs::metadata(&full).ok().filter(|m| m.is_file())?;
    Some(
        md.modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs_f64()
            * 1000.0,
    )
}

/// A folder has no commits: the files of `note` that were modified after the note was written.
fn folder_stale(ctx: &RepoContext, note: &StaleSubject) -> String {
    let since = chrono::DateTime::parse_from_rfc3339(note.created_at)
        .ok()
        .map(|t| t.timestamp_millis() as f64);
    let times: Vec<f64> = note.files.iter().filter_map(|f| mtime_of(ctx, f)).collect();
    let Some(since) = since.filter(|_| !times.is_empty()) else {
        return UNKNOWN_STALE.into();
    };
    let changed = times.iter().filter(|t| **t > since).count();
    if changed == 0 {
        "chưa file nào đổi sau khi ghi chú".into()
    } else {
        format!("{changed} file đã đổi sau khi ghi chú")
    }
}

fn local_stale_of(ctx: &RepoContext, note: &StaleSubject) -> String {
    if !ctx.git {
        return folder_stale(ctx, note);
    }
    static HEX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-fA-F]{4,64}$").unwrap());
    if note.files.is_empty() || !HEX.is_match(note.commit) {
        return UNKNOWN_STALE.into();
    }
    let range = format!("{}..HEAD", note.commit);
    let literals: Vec<String> = note
        .files
        .iter()
        .map(|f| format!(":(literal){f}"))
        .collect();
    let mut args: Vec<&str> = vec!["rev-list", "--count", &range, "--"];
    args.extend(literals.iter().map(String::as_str));
    match git(&ctx.root, &args).and_then(|o| o.parse::<i64>().ok()) {
        Some(n) => commits_stale(n),
        None => UNKNOWN_STALE.into(),
    }
}

/// Whether the files of `note` changed in this checkout since the note's commit, counted with local git; in a folder, by modification time.
pub fn local_stale(ctx: &RepoContext, note: &NoteView) -> String {
    local_stale_of(
        ctx,
        &StaleSubject {
            created_at: &note.created_at,
            commit: &note.commit,
            files: &note.refs.files,
        },
    )
}

fn note_head(n: &NoteView) -> String {
    let commit = if n.commit.is_empty() {
        String::new()
    } else {
        format!("@{}", head(&n.commit, 8))
    };
    [head(&n.created_at, 10), n.branch.clone(), commit]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn render_note(ctx: &RepoContext, n: &NoteView) -> String {
    let flags = [
        n.auto.then_some("tự động"),
        n.dirty.then_some("chưa commit"),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(", ");
    let mut lines = vec![format!(
        "- {}{}",
        note_head(n),
        if flags.is_empty() {
            String::new()
        } else {
            format!(" ({flags})")
        }
    )];
    match &n.sections {
        Some(s) => {
            if !s.doing.trim().is_empty() {
                lines.push(format!(
                    "  Đang làm dở: {}",
                    one_line(&s.doing, SECTION_CHARS)
                ));
            }
            if !s.next.trim().is_empty() {
                lines.push(format!(
                    "  Bước tiếp theo: {}",
                    one_line(&s.next, SECTION_CHARS)
                ));
            }
        }
        None => lines.push(format!(
            "  phiên này đã sửa file, không có phần lời: {}",
            one_line(&n.refs.files.join(", "), SECTION_CHARS)
        )),
    }
    lines.push(format!("  {}", local_stale(ctx, n)));
    lines.push(format!("  {}", source_line(&n.source)));
    lines.join("\n")
}

fn knowledge_title(kind: &str, title: &str, max: usize) -> String {
    format!("- [{kind}] {}", one_line(title, max))
}

/// `note_file`: where this session's work note is written; it sits in the header so the cap never drops it. `reserve_bytes`: room kept for
/// text the caller appends (the handoff packet).
pub fn render_state(
    ctx: &RepoContext,
    s: &RepoStateView,
    indexing: Option<&str>,
    note_file: Option<&str>,
    reserve_bytes: usize,
) -> String {
    let mut header: Vec<String> = vec![format!(
        "# Context Hub: {}/{}{}",
        s.project,
        s.repo,
        if ctx.git {
            format!(" nhánh {}", s.branch)
        } else {
            String::new()
        }
    )];
    if let Some(f) = note_file.filter(|f| !f.is_empty()) {
        header.push(format!("ghi chú làm việc của phiên này: viết vào {f} (skill note), nộp ở lần dừng lượt kế tiếp"));
    }
    header.push(match &s.index {
        Some(i) if !i.commit.is_empty() => {
            format!("index: commit {} ({})", i.commit, i.submitted_at)
        }
        Some(i) => format!("index: cập nhật lúc {}", i.submitted_at),
        None => "index: chưa có".into(),
    });
    if let Some(i) = indexing.filter(|i| !i.is_empty()) {
        header.push(i.to_string());
    }
    if ctx.git && !ctx.head.is_empty() {
        header.push(format!(
            "HEAD {}; truyền head vào hub để biết độ tươi",
            head(&ctx.head, 7)
        ));
    }
    let notes: Vec<String> = s.notes.iter().map(|n| render_note(ctx, n)).collect();
    let unwritten: Vec<String> = s
        .unwritten
        .iter()
        .map(|u| {
            format!(
                "- phiên {} ({}) đã sửa {} file, chưa có phần lời. {}",
                head(&u.session_id, 8),
                head(&u.created_at, 10),
                u.files.len(),
                source_line(&u.source)
            )
        })
        .collect();
    // last, so the cap drops them before any note; the heading rides on the first one so it never stands alone
    let knowledge: Vec<String> = s
        .knowledge
        .iter()
        .flatten()
        .take(STATE_KNOWLEDGE_LINES)
        .enumerate()
        .map(|(i, k)| {
            format!(
                "{}{}\n  {}",
                if i == 0 {
                    "Tri thức (hỏi hub để đọc nội dung):\n"
                } else {
                    ""
                },
                knowledge_title(&k.kind, &k.title, SECTION_CHARS),
                source_line(&k.source)
            )
        })
        .collect();
    let item = |text: &String| FrameLine::new(SourceLabel::RepoNote, text.clone());
    let heads: Vec<FrameLine> = header
        .iter()
        .map(|t| FrameLine::new(SourceLabel::Tool, t.clone()))
        .collect();
    let pinned = heads.len();
    let mut lines = heads;
    lines.extend(notes.iter().chain(&unwritten).chain(&knowledge).map(item));
    frame_items(
        "state",
        &lines,
        STATE_BYTES.saturating_sub(reserve_bytes),
        MORE,
        pinned,
    )
}

/// A recalled knowledge item: kind, title, its body (cut so the item always fits the block), staleness, source. `ctx`: the checkout of the
/// item's repo; None for a project-wide item.
fn render_recalled_knowledge(ctx: Option<&RepoContext>, it: &RecallItem) -> String {
    let body = it.body.as_deref().unwrap_or(&it.snippet);
    let full = body
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .filter(|l| !l.trim().is_empty())
        .map(|l| format!("  {}", l.trim()))
        .collect::<Vec<_>>()
        .join("\n");
    let cut = cut_bytes(&full, RECALL_BODY_BYTES);
    let mut lines = vec![knowledge_title(
        it.item_kind.as_deref().unwrap_or(&it.kind),
        &it.title,
        SECTION_CHARS,
    )];
    if !full.is_empty() {
        lines.push(if cut.len() == full.len() {
            full.clone()
        } else {
            format!("{cut}…")
        });
    }
    let files: &[String] = it.refs.as_ref().map(|r| r.files.as_slice()).unwrap_or(&[]);
    if let Some(stale) = knowledge_stale(ctx, it.updated_at.as_deref(), it.stale.as_ref(), files) {
        lines.push(format!("  {stale}"));
    }
    lines.push(format!("  {}", source_line(&it.source)));
    lines.join("\n")
}

fn has_repo(it: &RecallItem) -> bool {
    it.source
        .get("repo")
        .is_some_and(|r| r.as_str().is_some_and(|s| !s.is_empty()))
}

/// `ctx`: the checkout a note's staleness is counted in, for the repo of each item (the items may come from several repos).
pub fn render_recall<'a>(
    ctx: &dyn Fn(&RecallItem) -> &'a RepoContext,
    items: &[RecallItem],
) -> String {
    let rendered: Vec<String> = items
        .iter()
        .map(|it| {
            if it.kind == "knowledge" {
                return render_recalled_knowledge(has_repo(it).then(|| ctx(it)), it);
            }
            let mut lines = vec![
                format!("- [{}] {}", it.kind, one_line(&it.title, SECTION_CHARS)),
                format!("  {}", one_line(&it.snippet, SECTION_CHARS)),
            ];
            if let Some(n) = &it.note {
                lines.push(format!("  {}", local_stale(ctx(it), n)));
            }
            lines.push(format!("  {}", source_line(&it.source)));
            lines.join("\n")
        })
        .collect();
    let mut lines = vec![FrameLine::new(
        SourceLabel::Tool,
        "# Context Hub: kết quả liên quan",
    )];
    for (it, r) in items.iter().zip(rendered) {
        let label = if it.kind == "note" || it.kind == "knowledge" {
            SourceLabel::RepoNote
        } else {
            SourceLabel::Tool
        };
        lines.push(FrameLine::new(label, r));
    }
    frame_items("recall", &lines, RECALL_BYTES, MORE, 1)
}

/// `render_recall` for items that all belong to one checkout.
pub fn render_recall_in(ctx: &RepoContext, items: &[RecallItem]) -> String {
    render_recall(&|_| ctx, items)
}

/// A note as the file hint shows it: date, decisions, staleness, source.
fn render_hint_note(ctx: &RepoContext, n: &NoteView) -> String {
    let mut lines = vec![format!("- {}", note_head(n))];
    match n.sections.as_ref().map(|s| s.decisions.trim()) {
        Some(d) if !d.is_empty() => lines.push(format!(
            "  Quyết định và lý do: {}",
            one_line(d, SECTION_CHARS)
        )),
        Some(_) => {}
        None => lines.push("  phiên này đã sửa file, không có phần lời".into()),
    }
    lines.push(format!("  {}", local_stale(ctx, n)));
    lines.push(format!("  {}", source_line(&n.source)));
    lines.join("\n")
}

/// A knowledge item that names the file, as the file hint shows it: kind, title, first line of the body, staleness, source.
fn render_hint_knowledge(ctx: &RepoContext, k: &KnowledgeFileLine, file: &str) -> String {
    let mut lines = vec![knowledge_title(
        &k.line.kind,
        &k.line.title,
        HINT_LINE_CHARS,
    )];
    if !k.first_line.trim().is_empty() {
        lines.push(format!("  {}", one_line(&k.first_line, HINT_LINE_CHARS)));
    }
    if let Some(stale) = knowledge_stale(
        Some(ctx),
        Some(&k.line.updated_at),
        k.stale.as_ref(),
        &[file.to_string()],
    ) {
        lines.push(format!("  {stale}"));
    }
    lines.push(format!("  {}", source_line(&k.line.source)));
    lines.join("\n")
}

/// `line` is the one decision, "tránh" or check-command line of the hub (at most 480 bytes), kept right under the header.
pub fn render_file_hint(ctx: &RepoContext, f: &FileView, line: Option<&str>) -> String {
    let header = format!(
        "# Context Hub: {}{}",
        f.path,
        if f.features.is_empty() {
            String::new()
        } else {
            format!(" ({})", f.features.join(", "))
        }
    );
    let line = line.filter(|l| !l.is_empty());
    let action: Vec<FrameLine> = line
        .map(|l| {
            let label = if l.starts_with("quyết định: ") || l.starts_with("tránh: ") {
                SourceLabel::RepoNote
            } else {
                SourceLabel::Tool
            };
            vec![FrameLine::new(label, l)]
        })
        .unwrap_or_default();
    let mut base = vec![FrameLine::new(SourceLabel::Tool, header)];
    base.extend(action.iter().cloned());
    base.extend(f.knowledge.iter().flatten().map(|k| {
        FrameLine::new(
            SourceLabel::RepoNote,
            render_hint_knowledge(ctx, k, &f.path),
        )
    }));
    base.extend(
        f.notes
            .iter()
            .map(|n| FrameLine::new(SourceLabel::RepoNote, render_hint_note(ctx, n))),
    );
    let pinned = 1 + action.len();
    let framed = |list: &[FrameLine]| frame_items("file", list, FILE_HINT_BYTES, MORE, pinned);
    let mut out = framed(&base);
    if out.contains(MORE) {
        return out;
    }
    let mut list = base;
    for c in &f.commits {
        // commits only fill what the notes left over
        let text = format!(
            "- {} {} {}: {}\n  {}",
            head(&c.hash, 8),
            head(&c.date, 10),
            c.author,
            one_line(&c.message, SECTION_CHARS),
            source_line(&c.source)
        );
        let mut next_list = list.clone();
        next_list.push(FrameLine::new(SourceLabel::Tool, text.clone()));
        let next = framed(&next_list);
        if next.contains(MORE) {
            break;
        }
        list.push(FrameLine::new(SourceLabel::Tool, text));
        out = next;
    }
    out
}
