//! The `hub` entry tool: one call with a `mode` that wraps the queries behind the 13 older tools, so an agent needs to know one tool. Each
//! mode answers within its own byte cap (MODE_BYTES) and every code answer carries `staleness` against the caller's `head` (src/hub-tool.ts).
use super::reply::{cut_text, decode_cursor, page_object_sourced, Call, Reply};
use anyhow::Result;
use ctxhub_store::auth::{require_role, HttpError, Role, User};
use ctxhub_store::feature_scope::{feature_vocab, has_repos};
use ctxhub_store::feature_search::feature_names;
use ctxhub_store::handoff::{build_handoff, latest_handoff, render_handoff, LatestQuery};
use ctxhub_store::queries::code::list_features;
use ctxhub_store::queries::common::{empty, find_project, project_of, Answer};
use ctxhub_store::queries::feature_overview::{
    feature_summary_overview, feature_view, FeatureViewResult,
};
use ctxhub_store::queries::flows::{find_flows, FlowOptions};
use ctxhub_store::queries::graph_impact::staleness_for;
use ctxhub_store::queries::history::{timeline, TimelineFilter};
use ctxhub_store::queries::impact_reply::{impact_reply, ImpactReplyOptions};
use ctxhub_store::queries::memory::{file_history, FileView};
use ctxhub_store::queries::r#ref::{decode_ref, with_ref};
use ctxhub_store::queries::search::{search, SearchKind, SearchOptions};
use ctxhub_store::queries::source::get_source_lines;
use ctxhub_store::queries::symbol_overview::{
    overview_parts, symbol_overview, OverviewResult, OverviewScope,
};
use ctxhub_store::queries::symbols::{get_symbol, SymbolResult};
use ctxhub_store::sessions::{can_read_sessions, now_ms, purge_store_if_due};
use ctxhub_store::Store;
use regex::Regex;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::LazyLock;

/// When to call it, in the user's words; every mode only reads (notes go to hub_note).
pub const HUB_DESCRIPTION: &str = "Dành cho lập kế hoạch, phân tích tác động và triển khai chi tiết (tra cứu diện rộng dùng `fast_search`). Câu về một tính năng → mode feature; \"sửa X ảnh hưởng gì / X dùng ở đâu\" → mode overview; gọi một lần trước khi tự nối nhiều mode hay grep. Bảng của tính năng là \"có thể\". Gọi trước lần sửa đầu tiên, trước khi lập kế hoạch, trước khi nói X không tồn tại, trước khi gỡ lại một lỗi cũ. Không gọi cho câu hỏi lập trình chung. mode: find (q), symbol (q), impact (q, head), changes (q), recall (q hoặc id phiên), get (ref), feature (q), overview (q). Chỉ đọc; ghi chú dùng hub_note. Có more thì gọi lại đúng more.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HubMode {
    Find,
    Symbol,
    Impact,
    Changes,
    Recall,
    Get,
    Feature,
    Overview,
}

pub const HUB_MODES: [HubMode; 8] = [
    HubMode::Find,
    HubMode::Symbol,
    HubMode::Impact,
    HubMode::Changes,
    HubMode::Recall,
    HubMode::Get,
    HubMode::Feature,
    HubMode::Overview,
];

impl HubMode {
    pub fn as_str(self) -> &'static str {
        match self {
            HubMode::Find => "find",
            HubMode::Symbol => "symbol",
            HubMode::Impact => "impact",
            HubMode::Changes => "changes",
            HubMode::Recall => "recall",
            HubMode::Get => "get",
            HubMode::Feature => "feature",
            HubMode::Overview => "overview",
        }
    }
    /// The byte cap of one reply of the mode.
    pub fn bytes(self) -> usize {
        match self {
            HubMode::Recall | HubMode::Get => 8192,
            _ => 4096,
        }
    }
}

/// The arguments of `hub` as the tool receives them.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct HubArgs {
    pub mode: Option<String>,
    pub q: Option<String>,
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    pub head: Option<String>,
    pub project: Option<String>,
    pub repo: Option<String>,
    pub branch: Option<String>,
    pub cursor: Option<String>,
}

/// The longest `q` a find or symbol call accepts: it is echoed in `more.args`, which must not push a page over its cap.
const MAX_Q_CHARS: usize = 500;
/// Room kept in a page for the `staleness` key added to a `get` reply.
const STALENESS_ROOM: usize = 32;

fn refuse(status: u16, message: &str) -> anyhow::Error {
    HttpError::new(status, message).into()
}

/// Other names an agent may use for a mode.
pub fn mode_of(raw: Option<&str>) -> Result<HubMode> {
    let Some(raw) = raw.filter(|r| !r.is_empty()) else {
        return Err(refuse(422, "missing_field:mode"));
    };
    let mode = match raw {
        "search" => "find",
        "read" => "get",
        "history" => "changes",
        other => other,
    };
    HUB_MODES
        .iter()
        .copied()
        .find(|m| m.as_str() == mode)
        .ok_or_else(|| refuse(422, "invalid_field:mode"))
}

fn need<'a>(value: &'a Option<String>, name: &str) -> Result<&'a str> {
    value
        .as_deref()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| refuse(422, &format!("missing_field:{name}")))
}

fn check_q(q: &str) -> Result<()> {
    if q.chars().count() > MAX_Q_CHARS {
        Err(refuse(422, "invalid_field:q"))
    } else {
        Ok(())
    }
}

/// An empty answer or a reply, as the JSON the tool sends.
fn val<T: Serialize>(a: &Answer<T>) -> Result<Value> {
    Ok(serde_json::to_value(a)?)
}

/// Marks an empty answer with `staleness` too, so every code answer from `hub` has it.
fn marked(mut reply: Value, staleness: &str) -> Value {
    if let Value::Object(m) = &mut reply {
        if !m.contains_key("staleness") {
            m.insert("staleness".into(), json!(staleness));
        }
    }
    reply
}

fn list_of<T: Serialize>(xs: &[T]) -> Vec<Value> {
    xs.iter()
        .map(|x| serde_json::to_value(x).unwrap_or(Value::Null))
        .collect()
}

fn refs_of<T: Serialize>(xs: &[T]) -> Vec<Value> {
    xs.iter().map(with_ref).collect()
}

fn plain(value: Value) -> Reply {
    Reply {
        reply: value,
        source_bytes: None,
    }
}

/// The call `more` points at: this tool, this mode, the arguments that make the answer.
fn call_of(mode: HubMode, args: &HubArgs, extra: Vec<(&str, Option<Value>)>) -> Call {
    let mut m = Map::new();
    m.insert("mode".into(), json!(mode.as_str()));
    for (k, v) in extra {
        if let Some(v) = v {
            m.insert(k.into(), v);
        }
    }
    if let Some(h) = &args.head {
        m.insert("head".into(), json!(h));
    }
    Call {
        tool: "hub".into(),
        key: Some(format!("hub:{}", mode.as_str())),
        args: m,
    }
}

fn some(s: &Option<String>) -> Option<Value> {
    s.as_ref().map(|v| json!(v))
}

static SOURCE_EXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\.(cs|ts|tsx|js|jsx|mjs|cjs|json|sql|md|cshtml|razor|csproj|sln|xml|yml|yaml|config|py|go|java|vue|html|css|scss)$").unwrap()
});

/// A `q` that reads as a repo file path: one word with a slash, or ending in a known source extension.
fn looks_like_path(q: &str) -> bool {
    let t = q.trim();
    !t.is_empty()
        && !t.chars().any(char::is_whitespace)
        && (t.contains('/') || SOURCE_EXT.is_match(t))
}

/// The hub_file view of `path` in the named repo, else in the first repo of the project that knows it; None when none does.
fn file_for(
    c: &Connection,
    project: &str,
    repo: Option<&str>,
    path: &str,
) -> Result<Option<(String, FileView)>> {
    let clean = path.trim();
    let clean = clean.strip_prefix("./").unwrap_or(clean);
    let repos: Vec<String> = match repo {
        Some(r) => vec![r.to_string()],
        None => {
            let mut q = c.prepare(
                "SELECT DISTINCT s.repo FROM submissions s JOIN projects p ON p.id = s.project_id WHERE p.slug = ?1 AND s.repo IS NOT NULL AND s.repo != '' ORDER BY s.repo",
            )?;
            let rows = q.query_map([project], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        }
    };
    for r in repos {
        if let Answer::Found(view) = file_history(c, project, &r, clean)? {
            return Ok(Some((r, view)));
        }
    }
    Ok(None)
}

/// The items of several lists taken in turn: first of each, second of each, and so on.
fn interleave(lists: Vec<Vec<Value>>) -> Vec<Value> {
    let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
    let mut out = Vec::new();
    for i in 0..longest {
        for l in &lists {
            if let Some(x) = l.get(i) {
                out.push(x.clone());
            }
        }
    }
    out
}

/// `{ type, ...item }`: the kind of a find item first.
fn typed(kind: &str, item: Value) -> Value {
    let mut m = Map::new();
    m.insert("type".into(), json!(kind));
    if let Value::Object(o) = item {
        m.extend(o);
    }
    Value::Object(m)
}

/// A search hit as `hub_search` and mode find show it: its source swapped for `ref`/`at`, the status of a knowledge item last.
pub fn hit_value(hit: &ctxhub_store::queries::search::SearchHit) -> Value {
    let status = hit.status.clone();
    let mut bare = hit.clone();
    bare.status = None;
    let mut v = with_ref(&bare);
    if let (Some(s), Value::Object(m)) = (status.filter(|s| !s.is_empty()), &mut v) {
        m.insert("status".into(), json!(s));
    }
    v
}

/// Runs one mode of the `hub` tool for `user`. `data_dir` is needed by mode get (the files of a submission); the reply carries the
/// size it had before paging.
pub fn run(store: &Store, data_dir: &Path, user: &User, args: &HubArgs) -> Result<Reply> {
    let mode = mode_of(args.mode.as_deref())?;
    let key = format!("hub:{}", mode.as_str());
    let start = if mode == HubMode::Get {
        0
    } else {
        decode_cursor(&key, args.cursor.as_deref())?
    };
    if mode == HubMode::Recall {
        return recall(store, user, args, start);
    }
    store.read(|c| read_mode(c, data_dir, mode, args, start))
}

fn read_mode(
    c: &Connection,
    data_dir: &Path,
    mode: HubMode,
    args: &HubArgs,
    start: usize,
) -> Result<Reply> {
    let cap = mode.bytes();
    let key = format!("hub:{}", mode.as_str());

    if mode == HubMode::Get {
        let reference = need(&args.reference, "ref")?;
        let src = decode_ref(reference)?;
        let from = match args.cursor.as_deref() {
            None => 1,
            Some(cursor) => decode_cursor(&key, Some(cursor))?.max(1),
        };
        let row: Option<(String, String, String)> = c
            .query_row(
                "SELECT s.repo, s.branch, p.slug FROM submissions s JOIN projects p ON p.id = s.project_id WHERE s.id = ?1",
                [src.submission_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok();
        let staleness = match row {
            Some((repo, branch, slug)) => {
                staleness_for(c, &slug, Some(&repo), Some(&branch), args.head.as_deref())?
            }
            None => "unknown",
        };
        let call = call_of(mode, args, vec![("ref", Some(json!(reference)))]);
        let reply = get_source_lines(c, data_dir, &src, from, &call, cap - STALENESS_ROOM)?;
        return Ok(plain(marked(val(&reply)?, staleness)));
    }

    let project = project_of(c, args.project.as_deref(), args.repo.as_deref())?;
    let staleness = staleness_for(
        c,
        &project,
        args.repo.as_deref(),
        args.branch.as_deref(),
        args.head.as_deref(),
    )?;
    let branch = args.branch.as_deref();
    let scope = |q: Option<Value>| -> Vec<(&str, Option<Value>)> {
        vec![
            ("q", q),
            ("project", Some(json!(project))),
            ("repo", some(&args.repo)),
            ("branch", some(&args.branch)),
        ]
    };

    match mode {
        HubMode::Find => {
            let q = need(&args.q, "q")?;
            check_q(q)?;
            let flow_call = call_of(mode, args, scope(Some(json!(q))));
            // A repo file path answers what hub_file answers (notes, knowledge incl. "tránh:", commits), so "find before you edit" works.
            if looks_like_path(q) {
                if let Some((repo, view)) = file_for(c, &project, args.repo.as_deref(), q)? {
                    let lists = vec![
                        ("notes".to_string(), list_of(&view.notes)),
                        ("knowledge".to_string(), list_of(&view.knowledge)),
                        ("commits".to_string(), list_of(&view.commits)),
                        ("features".to_string(), list_of(&view.features)),
                        ("symbols".to_string(), list_of(&view.symbols)),
                    ];
                    let base = json!({ "staleness": staleness, "file": { "repo": repo, "path": view.path } });
                    return Ok(page_object_sourced(&base, &lists, &flow_call, start, cap));
                }
            }
            let flows_answer = find_flows(
                c,
                &project,
                q,
                &FlowOptions {
                    repo: args.repo.as_deref(),
                    branch,
                    call: Some(flow_call.clone()),
                    max_bytes: Some(usize::MAX),
                    ..Default::default()
                },
            )?;
            let f = match flows_answer {
                Answer::Found(v) => v,
                Answer::Empty(_) => json!({}),
            };
            let items_of = |k: &str| {
                f.get(k)
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
            };
            let project_id = find_project(c, &project)?.map(|p| p.id);
            let mut features: Vec<Value> = Vec::new();
            if let (Answer::Found(listed), Some(pid)) = (
                list_features(c, &project, None, Some(q), branch)?,
                project_id,
            ) {
                for row in listed {
                    let mut names: Vec<String> = Vec::new();
                    for n in feature_names(c, pid, &row.code)? {
                        if !names.contains(&n.title) {
                            names.push(n.title);
                        }
                    }
                    let mut o = Map::new();
                    o.insert("code".into(), json!(row.code));
                    if let Some(m) = &row.module {
                        o.insert("module".into(), json!(m));
                    }
                    if let Some(n) = &row.name {
                        o.insert("name".into(), json!(n));
                    }
                    if !names.is_empty() {
                        o.insert("names".into(), json!(names));
                    }
                    o.insert("counts".into(), serde_json::to_value(&row.counts)?);
                    features.push(Value::Object(o));
                }
            }
            let hits: Vec<Value> = match search(
                c,
                q,
                &SearchOptions {
                    project: Some(&project),
                    branch,
                    limit: Some(10),
                    ..Default::default()
                },
            )? {
                Answer::Found(found) => found
                    .iter()
                    .filter(|h| h.kind != SearchKind::Feature)
                    .map(hit_value)
                    .collect(),
                Answer::Empty(_) => Vec::new(),
            };
            let (flows, symbols) = (items_of("flows"), items_of("symbols"));
            if flows.is_empty() && symbols.is_empty() && features.is_empty() && hits.is_empty() {
                return Ok(plain(marked(
                    serde_json::to_value(empty("no_match"))?,
                    staleness,
                )));
            }
            let mut base = Map::new();
            base.insert("staleness".into(), json!(staleness));
            for k in ["graph", "without_graph"] {
                if let Some(v) = f.get(k).filter(|v| !v.is_null()) {
                    base.insert(k.into(), v.clone());
                }
            }
            // One run, one part after another in turn, so a page holds a flow, a feature and a hit before any part gets a second item.
            let items = interleave(vec![
                flows.into_iter().map(|x| typed("flow", x)).collect(),
                features.into_iter().map(|x| typed("feature", x)).collect(),
                hits.into_iter().map(|x| typed("hit", x)).collect(),
                symbols.into_iter().map(|x| typed("symbol", x)).collect(),
            ]);
            Ok(page_object_sourced(
                &Value::Object(base),
                &[("items".to_string(), items)],
                &flow_call,
                start,
                cap,
            ))
        }

        HubMode::Feature => {
            let q = need(&args.q, "q")?;
            check_q(q)?;
            let call = call_of(mode, args, scope(Some(json!(q))));
            match feature_view(c, &project, q, branch, args.repo.as_deref())? {
                FeatureViewResult::Empty(mut e) => {
                    // Nothing found and no repo in scope has a feature yet (never indexed since features came from the code graph): say so.
                    if e.reason == "no_match" {
                        let pid = find_project(c, &project)?.map(|p| p.id);
                        if pid.is_some()
                            && has_repos(c, pid, args.repo.as_deref())?
                            && feature_vocab(c, pid, args.repo.as_deref())?.is_empty()
                        {
                            e = empty("no_features");
                        }
                    }
                    Ok(plain(marked(serde_json::to_value(e)?, staleness)))
                }
                FeatureViewResult::Ambiguous(candidates) => {
                    let list: Vec<Value> = candidates
                        .into_iter()
                        .map(|c| {
                            let mut o = json!({ "code": c.code, "files": c.files });
                            if let Some(n) = c.name {
                                o["name"] = json!(n);
                            }
                            o
                        })
                        .collect();
                    Ok(page_object_sourced(
                        &json!({ "staleness": staleness, "reason": "ambiguous" }),
                        &[("candidates".to_string(), list)],
                        &call,
                        start,
                        cap,
                    ))
                }
                FeatureViewResult::View(v) => {
                    let mut feature = json!({ "code": v.code });
                    if let Some(n) = &v.name {
                        feature["name"] = json!(n);
                    }
                    let mut base = json!({ "staleness": staleness, "feature": feature, "files_total": v.files_total });
                    if v.graph_absent {
                        base["graph"] = json!("absent");
                    }
                    if v.callees_skipped > 0 {
                        base["callees_skipped"] = json!(v.callees_skipped);
                        base["epistemic"] = json!({ "bound": "lower", "reasons": ["ambiguous"] });
                    }
                    // the files first: they are what a feature is; then what the code does with them
                    let lists = vec![
                        ("files".to_string(), v.files.clone()),
                        ("endpoints".to_string(), v.endpoints.clone()),
                        ("callees".to_string(), v.callees.clone()),
                        ("flows".to_string(), v.flows.clone()),
                        ("tables".to_string(), v.tables.clone()),
                    ];
                    Ok(page_object_sourced(&base, &lists, &call, start, cap))
                }
            }
        }

        HubMode::Overview => {
            let q = need(&args.q, "q")?;
            check_q(q)?;
            let call = call_of(mode, args, scope(Some(json!(q))));
            let scope_q = OverviewScope {
                repo: args.repo.as_deref(),
                branch,
                head: args.head.as_deref(),
            };
            match symbol_overview(c, &project, q, &scope_q)? {
                OverviewResult::Empty(e) => {
                    // A feature code names no symbol: its precomputed summary answers (one row read, never the edges).
                    if e.reason == "symbol_not_found" {
                        if let Some(summary) =
                            feature_summary_overview(c, &project, q, branch, args.repo.as_deref())?
                        {
                            let base = json!({ "feature": summary["feature"], "size": summary["size"], "staleness": staleness });
                            let lists: Vec<(String, Vec<Value>)> =
                                ["top_symbols", "routes", "entities", "docs", "notes"]
                                    .iter()
                                    .map(|k| {
                                        (
                                            k.to_string(),
                                            summary[*k].as_array().cloned().unwrap_or_default(),
                                        )
                                    })
                                    .collect();
                            return Ok(page_object_sourced(&base, &lists, &call, start, cap));
                        }
                    }
                    Ok(plain(marked(serde_json::to_value(e)?, staleness)))
                }
                OverviewResult::Ambiguous(a) => Ok(page_object_sourced(
                    &json!({ "staleness": staleness, "reason": a.reason }),
                    &[("candidates".to_string(), list_of(&a.candidates))],
                    &call,
                    start,
                    cap,
                )),
                OverviewResult::Overview(view) => {
                    let (base, lists) = overview_parts(&view);
                    let mut merged = Map::new();
                    merged.insert("staleness".into(), json!(staleness));
                    if let Value::Object(b) = base {
                        merged.extend(b);
                    }
                    Ok(page_object_sourced(
                        &Value::Object(merged),
                        &lists,
                        &call,
                        start,
                        cap,
                    ))
                }
            }
        }

        HubMode::Symbol => {
            let q = need(&args.q, "q")?;
            check_q(q)?;
            let answer = get_symbol(c, &project, q, branch)?;
            let call = call_of(mode, args, scope(Some(json!(q))));
            match answer {
                SymbolResult::Empty(e) => Ok(plain(marked(serde_json::to_value(e)?, staleness))),
                SymbolResult::Ambiguous(a) => Ok(page_object_sourced(
                    &json!({ "staleness": staleness, "reason": a.reason }),
                    &[("candidates".to_string(), refs_of(&a.candidates))],
                    &call,
                    start,
                    cap,
                )),
                SymbolResult::One(a) => {
                    let mut base = json!({ "staleness": staleness, "symbol": with_ref(&a.symbol) });
                    if let Some(f) = &a.feature {
                        base["feature"] = json!(f);
                    }
                    let lists = vec![
                        ("callers".to_string(), refs_of(&a.callers)),
                        ("callees".to_string(), refs_of(&a.callees)),
                        ("notes".to_string(), refs_of(&a.notes)),
                    ];
                    Ok(page_object_sourced(&base, &lists, &call, start, cap))
                }
            }
        }

        HubMode::Impact => {
            let q = need(&args.q, "q")?;
            check_q(q)?;
            let call = call_of(mode, args, scope(Some(json!(q))));
            let reply = impact_reply(
                c,
                &project,
                q,
                ImpactReplyOptions {
                    branch,
                    depth: None,
                    head: args.head.as_deref(),
                },
                &call,
                start,
                cap,
            )?;
            Ok(plain(marked(reply, staleness)))
        }

        // changes: the submissions and commits of the project, newest first; q narrows to a feature code.
        _ => {
            let feature = args.q.clone().filter(|q| !q.is_empty());
            let result = timeline(
                c,
                &project,
                &TimelineFilter {
                    feature: feature.clone(),
                    ..Default::default()
                },
            )?;
            let Answer::Found(t) = result else {
                return Ok(plain(marked(val(&result)?, staleness)));
            };
            let repo = args.repo.as_deref();
            let submissions: Vec<Value> = t
                .submissions
                .iter()
                .filter(|s| repo.is_none_or(|r| s.repo == r))
                .map(|s| serde_json::to_value(s).unwrap_or(Value::Null))
                .collect();
            let commits: Vec<Value> = t
                .commits
                .iter()
                .filter(|s| repo.is_none_or(|r| s.repo == r))
                .map(|s| serde_json::to_value(s).unwrap_or(Value::Null))
                .collect();
            let call = call_of(mode, args, scope(feature.map(|f| json!(f))));
            Ok(page_object_sourced(
                &json!({ "staleness": staleness }),
                &[
                    ("submissions".to_string(), submissions),
                    ("commits".to_string(), commits),
                ],
                &call,
                start,
                cap,
            ))
        }
    }
}

/// Session records are cut to this many bytes in a recall reply.
const RECORD_TEXT_BYTES: usize = 300;

fn cut_record(mut r: Value) -> Value {
    if let Some(t) = r
        .get("text")
        .and_then(Value::as_str)
        .map(|t| cut_text(t, RECORD_TEXT_BYTES))
    {
        r["text"] = json!(t);
    }
    r
}

fn recall(store: &Store, user: &User, args: &HubArgs, start: usize) -> Result<Reply> {
    let mode = HubMode::Recall;
    let cap = mode.bytes();
    require_role(user, &[Role::Dev, Role::Admin])?;
    if !can_read_sessions(user) {
        return Err(refuse(403, &format!("role {} không được phép", user.role)));
    }
    purge_store_if_due(store, now_ms())?;
    // The packet shares the reply with a page of records or hits, so it gets all but a fixed room for them.
    let packet_bytes = cap - 2048;
    let q = args.q.as_deref().unwrap_or("").trim().to_string();

    if !q.is_empty() && q.bytes().all(|b| b.is_ascii_digit()) {
        let id: i64 = q.parse().unwrap_or(i64::MAX);
        type Session = (i64, String, String, String, String, String, String);
        let session: Option<Session> = store.read(|c| {
            Ok(c.query_row(
                "SELECT s.id, s.agent, s.repo, s.branch, s.started_at, s.last_at, p.slug FROM session s JOIN projects p ON p.id = s.project_id WHERE s.id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
            )
            .ok())
        })?;
        let Some((sid, agent, repo, branch, started_at, last_at, slug)) = session else {
            return Ok(plain(serde_json::to_value(empty("session_not_found"))?));
        };
        if args.project.as_deref().is_some_and(|p| p != slug) {
            return Ok(plain(serde_json::to_value(empty("session_not_found"))?));
        }
        let (handoff, records) = store.read(|c| {
            let handoff = build_handoff(c, sid, args.head.as_deref())?;
            let mut st = c.prepare("SELECT seq, kind, label, text, file, line, end_line, exit_code, at FROM session_record WHERE session_id = ?1 ORDER BY id")?;
            let rows = st.query_map([sid], |r| {
                Ok(json!({
                    "seq": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?, "label": r.get::<_, String>(2)?, "text": r.get::<_, Option<String>>(3)?,
                    "file": r.get::<_, Option<String>>(4)?, "line": r.get::<_, Option<i64>>(5)?, "end_line": r.get::<_, Option<i64>>(6)?,
                    "exit_code": r.get::<_, Option<i64>>(7)?, "at": r.get::<_, String>(8)?,
                }))
            })?;
            Ok((handoff, rows.collect::<rusqlite::Result<Vec<_>>>()?))
        })?;
        let mut base = json!({ "session": { "id": sid, "agent": agent, "repo": repo, "branch": branch, "started_at": started_at, "last_at": last_at } });
        if let Some(h) = handoff {
            base["handoff"] = json!(render_handoff(&h, packet_bytes));
        }
        let cut: Vec<Value> = records.into_iter().map(cut_record).collect();
        return Ok(page_object_sourced(
            &base,
            &[("records".to_string(), cut)],
            &call_of(mode, args, vec![("q", Some(json!(q)))]),
            start,
            cap,
        ));
    }

    let (project, default_branch) = store.read(|c| {
        let slug = project_of(c, args.project.as_deref(), args.repo.as_deref())?;
        let default_branch = find_project(c, &slug)?.map(|p| p.default_branch);
        Ok((slug, default_branch))
    })?;
    let branch = args.branch.clone().or(default_branch);
    let handoff = match (&args.repo, &branch) {
        (Some(repo), Some(branch)) => latest_handoff(
            store,
            user,
            &LatestQuery {
                project: &project,
                repo,
                branch,
                head: args.head.as_deref(),
                ..Default::default()
            },
            now_ms(),
        )?,
        _ => None,
    };
    let hits: Vec<Value> = match (!q.is_empty()).then(|| ctxhub_core::text::fts_terms(&q)).flatten() {
        Some(m) => store.read(|c| {
            let mut st = c.prepare(
                "SELECT r.session_id, r.seq, r.kind, r.label, r.text, r.at FROM session_record_fts
                   JOIN session_record r ON r.id = session_record_fts.rowid JOIN session s ON s.id = r.session_id JOIN projects p ON p.id = s.project_id
                 WHERE session_record_fts MATCH ?1 AND p.slug = ?2 AND (?3 IS NULL OR s.repo = ?3)
                 ORDER BY bm25(session_record_fts), r.id DESC LIMIT 20",
            )?;
            let rows = st.query_map(params![m, project, args.repo], |r| {
                Ok(json!({
                    "session_id": r.get::<_, i64>(0)?, "seq": r.get::<_, i64>(1)?, "kind": r.get::<_, String>(2)?, "label": r.get::<_, String>(3)?,
                    "text": r.get::<_, Option<String>>(4)?, "at": r.get::<_, String>(5)?,
                }))
            })?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })?
        .into_iter()
        .map(cut_record)
        .collect(),
        None => Vec::new(),
    };
    if handoff.is_none() && hits.is_empty() {
        return Ok(plain(serde_json::to_value(empty("no_session"))?));
    }
    let base = match &handoff {
        Some(h) => json!({ "handoff": render_handoff(h, packet_bytes) }),
        None => json!({}),
    };
    let call = call_of(
        mode,
        args,
        vec![
            ("q", (!q.is_empty()).then(|| json!(q))),
            ("project", Some(json!(project))),
            ("repo", some(&args.repo)),
            ("branch", some(&args.branch)),
        ],
    );
    Ok(page_object_sourced(
        &base,
        &[("hits".to_string(), hits)],
        &call,
        start,
        cap,
    ))
}
