//! Every tool of the hub run by name over the store: the handlers of src/mcp.ts without the MCP transport or the input schemas (those come
//! with the /mcp endpoint). A call writes one `tool_log` row (sizes only) and, for the read tools, one `usage` row; an error is the
//! `{ error, reason }` body the HTTP routes also answer with.
use super::hub_tool::{self, hit_value, HubArgs};
use super::reply::{
    cut_text, decode_cursor, page_items_sourced, page_object_sourced, Call, Reply, MAX_REPLY_BYTES,
};
use anyhow::Result;
use base64::Engine;
use ctxhub_store::auth::{require_role, HttpError, Role, User};
use ctxhub_store::candidates::{accept_candidate, AcceptExtra};
use ctxhub_store::feature_search::{capped_query, feature_names};
use ctxhub_store::ingest_discovery::{
    ingest_standalone_discovery, DiscoveryStatus, StandaloneDiscoveryInput,
    StandaloneDiscoveryResult,
};
use ctxhub_store::knowledge::put_knowledge;
use ctxhub_store::notes::ingest_work_note;
use ctxhub_store::queries::code::{
    feature_section, feature_summary, is_feature_section, list_features,
};
use ctxhub_store::queries::common::{empty, find_project, Answer, Source};
use ctxhub_store::queries::fast_search::{fast_search, FastSearchArgs};
use ctxhub_store::queries::history::{iso_of, list_projects, log_tool, timeline, TimelineFilter};
use ctxhub_store::queries::impact_reply::{impact_reply, ImpactReplyOptions};
use ctxhub_store::queries::memory::{file_history, repo_state};
use ctxhub_store::queries::r#ref::{decode_ref, with_ref};
use ctxhub_store::queries::search::{search, SearchKind, SearchOptions};
use ctxhub_store::queries::source::get_source_lines;
use ctxhub_store::queries::symbols::{get_symbol, SymbolResult};
use ctxhub_store::sessions::now_ms;
use ctxhub_store::submit::{
    ingest_code_index, ingest_document, ingest_session_note, CodeIndexSubmission,
    DocumentSubmission, IngestStatus, SessionNoteSubmission,
};
use ctxhub_store::toollog::logged_args;
use ctxhub_store::usage::{record_usage, UsageRecord};
use ctxhub_store::Store;
use serde_json::{json, Map, Value};
use std::path::Path;

pub const DOCUMENT_MAX_BYTES: usize = 10 * 1024 * 1024;
/// The longest `query` hub_search accepts (hub_features cuts it instead): it is echoed in `more.args`, which must not push a page over the cap.
const MAX_QUERY_CHARS: usize = 500;

/// The 15 tools, in the order the endpoint lists them.
pub const TOOL_NAMES: [&str; 15] = [
    "fast_search",
    "hub_projects",
    "hub_features",
    "hub_search",
    "hub_feature",
    "hub_symbol",
    "hub_impact",
    "hub_timeline",
    "hub_get",
    "hub_state",
    "hub_file",
    "hub",
    "hub_note",
    "hub_submit_document",
    "hub_submit",
];
/// The tools that write: the others are read-only and measured in `usage`.
pub const WRITING_TOOLS: [&str; 3] = ["hub_note", "hub_submit", "hub_submit_document"];

/// What a tool call answers: the JSON text and whether it is an error.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolOutput {
    pub is_error: bool,
    pub text: String,
}

impl ToolOutput {
    pub fn data(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or(Value::Null)
    }
}

/// An error as the `{ error, reason }` body the HTTP routes also answer with.
pub fn error_body(e: &anyhow::Error) -> Value {
    match e.downcast_ref::<HttpError>() {
        Some(h) => json!({ "error": h.status, "reason": h.message }),
        None => {
            eprintln!("{e:#}");
            json!({ "error": 500, "reason": "internal" })
        }
    }
}

/// The reply of a standalone discovery graph submission (the MCP tool and POST /api/submit-discovery answer the same JSON).
pub fn discovery_result_json(r: &StandaloneDiscoveryResult) -> Value {
    let status = match r.status {
        DiscoveryStatus::Created => "created",
        DiscoveryStatus::Replaced => "replaced",
        DiscoveryStatus::Stale => "stale",
    };
    json!({ "id": r.id, "status": status, "producer": r.producer, "nodes": r.nodes, "edges": r.edges, "communities": r.communities })
}

/// How many items a reply holds: a list's length, a page's items, else 1.
pub fn result_count(result: &Value) -> usize {
    match result {
        Value::Array(a) => a.len(),
        Value::Object(m) => m.get("items").and_then(Value::as_array).map_or(1, Vec::len),
        _ => 1,
    }
}

fn refuse(status: u16, message: &str) -> anyhow::Error {
    HttpError::new(status, message).into()
}

fn arg_str(args: &Value, k: &str) -> Option<String> {
    args.get(k).and_then(Value::as_str).map(String::from)
}

fn arg_i64(args: &Value, k: &str) -> Option<i64> {
    args.get(k).and_then(Value::as_i64)
}

fn need(args: &Value, k: &str) -> Result<String> {
    arg_str(args, k)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| refuse(422, &format!("missing_field:{k}")))
}

fn plain(value: Value) -> Reply {
    Reply {
        reply: value,
        source_bytes: None,
    }
}

/// A call whose arguments leave out what was not given.
fn call(tool: &str, args: Vec<(&str, Option<Value>)>) -> Call {
    let mut m = Map::new();
    for (k, v) in args {
        if let Some(v) = v.filter(|v| !v.is_null()) {
            m.insert(k.into(), v);
        }
    }
    Call {
        tool: tool.into(),
        args: m,
        key: None,
    }
}

fn opt(args: &Value, k: &str) -> Option<Value> {
    args.get(k).filter(|v| !v.is_null()).cloned()
}

fn list_of<T: serde::Serialize>(xs: &[T]) -> Vec<Value> {
    xs.iter()
        .map(|x| serde_json::to_value(x).unwrap_or(Value::Null))
        .collect()
}

fn refs_of<T: serde::Serialize>(xs: &[T]) -> Vec<Value> {
    xs.iter().map(with_ref).collect()
}

/// A query for `more.args`: as sent if short, else the part of it the keyword search reads (hub_features accepts any length).
fn echo_query(query: &Option<String>) -> Option<Value> {
    query.as_ref().map(|q| {
        if q.chars().count() > MAX_QUERY_CHARS {
            json!(cut_text(&capped_query(q), MAX_QUERY_CHARS))
        } else {
            json!(q)
        }
    })
}

fn check_query(query: &str) -> Result<()> {
    if query.chars().count() > MAX_QUERY_CHARS {
        Err(refuse(422, "invalid_field:query"))
    } else {
        Ok(())
    }
}

fn answer_value<T: serde::Serialize>(a: &Answer<T>) -> Result<Value> {
    Ok(serde_json::to_value(a)?)
}

/// The source size to record: the pre-paging size on a first page, 0 on a later page, else what was served.
fn source_for(served: usize, noted: Option<usize>) -> usize {
    match noted {
        None => served,
        Some(0) => 0,
        Some(n) => served.max(n),
    }
}

/// Runs the tool `name` with `args` (a JSON object) as `user`.
pub fn call_tool(
    store: &Store,
    data_dir: &Path,
    user: &User,
    name: &str,
    args: &Value,
) -> ToolOutput {
    let logged = Value::Object(logged_args(args.as_object().unwrap_or(&Map::new())));
    // the log line never makes a reply wait: during an ingest the writer is held for seconds, and it is written when the writer is free
    let log = |count: usize| {
        let (user_id, tool, logged) = (user.id, name.to_string(), logged.clone());
        store.write_or_defer(move |c| log_tool(c, user_id, &tool, &logged, count as i64));
    };
    match run_tool(store, data_dir, user, name, args) {
        Ok(reply) => {
            log(result_count(&reply.reply));
            let text = reply.reply.to_string();
            if !WRITING_TOOLS.contains(&name) {
                let mode = match name {
                    "fast_search" => Some("fast_search".to_string()),
                    "hub" => hub_tool::mode_of(arg_str(args, "mode").as_deref())
                        .ok()
                        .map(|m| m.as_str().to_string()),
                    _ => None,
                };
                // a hub call with an unknown mode is not measured
                if name != "hub" || mode.is_some() {
                    let served = text.len();
                    record_usage(
                        store,
                        &UsageRecord {
                            user: user.id,
                            session: None,
                            tool: name,
                            mode: mode.as_deref(),
                            served: served as i64,
                            source: source_for(served, reply.source_bytes) as i64,
                        },
                    );
                }
            }
            ToolOutput {
                is_error: false,
                text,
            }
        }
        Err(e) => {
            log(0);
            ToolOutput {
                is_error: true,
                text: error_body(&e).to_string(),
            }
        }
    }
}

fn run_tool(
    store: &Store,
    data_dir: &Path,
    user: &User,
    name: &str,
    args: &Value,
) -> Result<Reply> {
    match name {
        "fast_search" => {
            let a: FastSearchArgs = serde_json::from_value(args.clone())
                .map_err(|_| refuse(422, "invalid_arguments"))?;
            store.read(|c| fast_search(c, &a))
        }
        "hub" => {
            let a: HubArgs = serde_json::from_value(args.clone())
                .map_err(|_| refuse(422, "invalid_arguments"))?;
            hub_tool::run(store, data_dir, user, &a)
        }
        "hub_note" => hub_note(store, data_dir, user, args),
        "hub_submit_document" => hub_submit_document(store, data_dir, user, args),
        "hub_submit" => hub_submit(store, data_dir, user, args),
        "hub_get" => store.read(|c| hub_get(c, data_dir, args)),
        "hub_projects" | "hub_features" | "hub_search" | "hub_feature" | "hub_symbol"
        | "hub_impact" | "hub_timeline" | "hub_state" | "hub_file" => {
            store.read(|c| read_tool(c, name, args))
        }
        _ => Err(refuse(404, "tool_not_found")),
    }
}

fn read_tool(c: &rusqlite::Connection, name: &str, args: &Value) -> Result<Reply> {
    let start = decode_cursor(name, arg_str(args, "cursor").as_deref())?;
    let branch = arg_str(args, "branch");
    let cap = MAX_REPLY_BYTES;
    match name {
        "hub_projects" => {
            let projects = list_projects(c)?;
            match arg_str(args, "repo") {
                None => {
                    let mut st = c.prepare("SELECT slug, default_branch FROM projects")?;
                    let defaults: std::collections::HashMap<String, String> = st
                        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                        .collect::<rusqlite::Result<_>>()?;
                    let rows: Vec<Value> = projects
                        .iter()
                        .map(|p| {
                            let mut repos: Vec<&str> = Vec::new();
                            for r in &p.repos {
                                if !repos.contains(&r.repo.as_str()) {
                                    repos.push(&r.repo);
                                }
                            }
                            json!({ "slug": p.slug, "name": p.name, "default_branch": defaults.get(&p.slug).map_or("main", String::as_str), "repos": repos })
                        })
                        .collect();
                    Ok(page_items_sourced(
                        &rows,
                        &call("hub_projects", vec![]),
                        start,
                        cap,
                    ))
                }
                Some(repo) => {
                    let branches: Vec<Value> = projects
                        .iter()
                        .flat_map(|p| p.repos.iter())
                        .filter(|r| r.repo == repo)
                        .map(|r| json!({ "repo": r.repo, "branch": r.branch, "commit": r.commit, "submitted_at": r.submitted_at, "divergent": r.divergent, "warnings": r.warnings }))
                        .collect();
                    if branches.is_empty() {
                        return Ok(plain(serde_json::to_value(empty("repo_not_found"))?));
                    }
                    Ok(page_items_sourced(
                        &branches,
                        &call("hub_projects", vec![("repo", Some(json!(repo)))]),
                        start,
                        cap,
                    ))
                }
            }
        }
        "hub_features" => {
            let project = need(args, "project")?;
            let query = arg_str(args, "query");
            let module = arg_str(args, "module");
            let list = match list_features(
                c,
                &project,
                module.as_deref(),
                query.as_deref(),
                branch.as_deref(),
            )? {
                Answer::Found(l) => l,
                Answer::Empty(e) => return Ok(plain(serde_json::to_value(e)?)),
            };
            let project_id = find_project(c, &project)?.map(|p| p.id).unwrap_or_default();
            let mut items: Vec<Value> = Vec::new();
            for row in list {
                let mut names: Vec<String> = Vec::new();
                for n in feature_names(c, project_id, &row.code)? {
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
                // where the feature lives; a code several repos have sums the files over them
                o.insert("repos".into(), json!(row.repos));
                items.push(Value::Object(o));
            }
            let cl = call(
                "hub_features",
                vec![
                    ("project", Some(json!(project))),
                    ("module", module.map(|m| json!(m))),
                    ("query", echo_query(&query)),
                    ("branch", branch.map(|b| json!(b))),
                ],
            );
            Ok(page_items_sourced(&items, &cl, start, cap))
        }
        "hub_search" => {
            let query = need(args, "query")?;
            check_query(&query)?;
            let project = arg_str(args, "project");
            let kinds: Vec<SearchKind> = match args.get("kinds").and_then(Value::as_array) {
                Some(ks) => ks
                    .iter()
                    .map(|k| {
                        serde_json::from_value(k.clone())
                            .map_err(|_| refuse(422, "invalid_field:kinds"))
                    })
                    .collect::<Result<_>>()?,
                None => Vec::new(),
            };
            let limit = arg_i64(args, "limit").map(|l| l.max(1) as usize);
            let hits = match search(
                c,
                &query,
                &SearchOptions {
                    project: project.as_deref(),
                    kinds,
                    limit,
                    branch: branch.as_deref(),
                },
            )? {
                Answer::Found(h) => h,
                Answer::Empty(e) => return Ok(plain(serde_json::to_value(e)?)),
            };
            let items: Vec<Value> = hits.iter().map(hit_value).collect();
            let cl = call(
                "hub_search",
                vec![
                    ("query", Some(json!(query))),
                    ("project", project.map(|p| json!(p))),
                    ("kinds", opt(args, "kinds")),
                    ("limit", opt(args, "limit")),
                    ("branch", branch.map(|b| json!(b))),
                ],
            );
            Ok(page_items_sourced(&items, &cl, start, cap))
        }
        "hub_feature" => {
            let project = need(args, "project")?;
            let code = need(args, "code")?;
            let section = arg_str(args, "section");
            if section.as_deref().is_some_and(|s| !is_feature_section(s)) {
                return Err(refuse(422, "invalid_field:section"));
            }
            let cl = call(
                "hub_feature",
                vec![
                    ("project", Some(json!(project))),
                    ("code", Some(json!(code))),
                    ("branch", branch.clone().map(|b| json!(b))),
                    ("section", section.clone().map(|s| json!(s))),
                ],
            );
            match section {
                None => {
                    let summary = match feature_summary(c, &project, &code, branch.as_deref())? {
                        Answer::Found(s) => s,
                        // a code the hub does not hold resolves as feature mode resolves a word (`payment` ->
                        // `payments`, `sandbox` -> the feature of `sandbox_*.rs`), or offers the same candidates
                        Answer::Empty(e) if e.reason == "feature_not_found" => {
                            use ctxhub_store::queries::feature_overview::{
                                feature_view, FeatureViewResult,
                            };
                            match feature_view(c, &project, &code, branch.as_deref(), None)? {
                                FeatureViewResult::View(v) => {
                                    match feature_summary(c, &project, &v.code, branch.as_deref())?
                                    {
                                        Answer::Found(s) => s,
                                        Answer::Empty(e) => {
                                            return Ok(plain(serde_json::to_value(e)?))
                                        }
                                    }
                                }
                                FeatureViewResult::Ambiguous(list) => {
                                    let candidates: Vec<Value> = list
                                        .into_iter()
                                        .map(|c| {
                                            let mut o = json!({ "code": c.code, "files": c.files });
                                            if let Some(n) = c.name {
                                                o["name"] = json!(n);
                                            }
                                            o
                                        })
                                        .collect();
                                    return Ok(plain(json!({
                                        "items": [],
                                        "reason": "feature_not_found",
                                        "candidates": candidates
                                    })));
                                }
                                _ => return Ok(plain(serde_json::to_value(e)?)),
                            }
                        }
                        Answer::Empty(e) => return Ok(plain(serde_json::to_value(e)?)),
                    };
                    let Value::Object(mut rest) = serde_json::to_value(&summary)? else {
                        return Err(refuse(500, "internal"));
                    };
                    let endpoints = rest
                        .remove("endpoints")
                        .and_then(|e| e.as_array().cloned())
                        .unwrap_or_default();
                    let files = rest
                        .remove("files")
                        .and_then(|e| e.as_array().cloned())
                        .unwrap_or_default();
                    Ok(page_object_sourced(
                        &Value::Object(rest),
                        &[
                            ("files".to_string(), files),
                            ("endpoints".to_string(), endpoints),
                        ],
                        &cl,
                        start,
                        cap,
                    ))
                }
                Some(section) => {
                    match feature_section(c, &project, &code, &section, branch.as_deref())? {
                        Answer::Found(rows) => {
                            Ok(page_items_sourced(&list_of(&rows), &cl, start, cap))
                        }
                        Answer::Empty(e) => Ok(plain(serde_json::to_value(e)?)),
                    }
                }
            }
        }
        "hub_symbol" => {
            let project = need(args, "project")?;
            let symbol = need(args, "name")?;
            let cl = call(
                "hub_symbol",
                vec![
                    ("project", Some(json!(project))),
                    ("name", Some(json!(symbol))),
                    ("branch", branch.clone().map(|b| json!(b))),
                ],
            );
            match get_symbol(c, &project, &symbol, branch.as_deref())? {
                SymbolResult::Empty(e) => Ok(plain(serde_json::to_value(e)?)),
                SymbolResult::Ambiguous(a) => Ok(page_object_sourced(
                    &json!({ "reason": a.reason }),
                    &[("candidates".to_string(), refs_of(&a.candidates))],
                    &cl,
                    start,
                    cap,
                )),
                SymbolResult::One(a) => {
                    let mut base = json!({ "symbol": with_ref(&a.symbol) });
                    if let Some(f) = &a.feature {
                        base["feature"] = json!(f);
                    }
                    let lists = vec![
                        ("callers".to_string(), refs_of(&a.callers)),
                        ("callees".to_string(), refs_of(&a.callees)),
                        ("notes".to_string(), refs_of(&a.notes)),
                    ];
                    Ok(page_object_sourced(&base, &lists, &cl, start, cap))
                }
            }
        }
        "hub_impact" => {
            let project = need(args, "project")?;
            let target = need(args, "target")?;
            let depth = arg_i64(args, "depth")
                .filter(|d| *d >= 0)
                .map(|d| d as usize);
            let head = arg_str(args, "head");
            let cl = call(
                "hub_impact",
                vec![
                    ("project", Some(json!(project))),
                    ("target", Some(json!(target))),
                    ("branch", branch.clone().map(|b| json!(b))),
                    ("depth", depth.map(|d| json!(d))),
                    ("head", head.clone().map(|h| json!(h))),
                ],
            );
            let reply = impact_reply(
                c,
                &project,
                &target,
                ImpactReplyOptions {
                    branch: branch.as_deref(),
                    depth,
                    head: head.as_deref(),
                },
                &cl,
                start,
                cap,
            )?;
            Ok(plain(reply))
        }
        "hub_timeline" => {
            let project = need(args, "project")?;
            let (author, feature, since) = (
                arg_str(args, "author"),
                arg_str(args, "feature"),
                arg_str(args, "since"),
            );
            let t = match timeline(
                c,
                &project,
                &TimelineFilter {
                    author: author.clone(),
                    feature: feature.clone(),
                    since: since.clone(),
                },
            )? {
                Answer::Found(t) => t,
                Answer::Empty(e) => return Ok(plain(serde_json::to_value(e)?)),
            };
            let cl = call(
                "hub_timeline",
                vec![
                    ("project", Some(json!(project))),
                    ("author", author.map(|a| json!(a))),
                    ("feature", feature.map(|f| json!(f))),
                    ("since", since.map(|s| json!(s))),
                ],
            );
            Ok(page_object_sourced(
                &json!({}),
                &[
                    ("submissions".to_string(), list_of(&t.submissions)),
                    ("commits".to_string(), list_of(&t.commits)),
                ],
                &cl,
                start,
                cap,
            ))
        }
        "hub_state" => {
            let project = need(args, "project")?;
            let repo = need(args, "repo")?;
            let branch_name = match &branch {
                Some(b) => b.clone(),
                None => find_project(c, &project)?
                    .map(|p| p.default_branch)
                    .unwrap_or_default(),
            };
            let view = match repo_state(c, &project, &repo, &branch_name)? {
                Answer::Found(v) => v,
                Answer::Empty(e) => return Ok(plain(serde_json::to_value(e)?)),
            };
            let Value::Object(mut base) = serde_json::to_value(&view)? else {
                return Err(refuse(500, "internal"));
            };
            let mut lists = Vec::new();
            for k in ["notes", "knowledge", "unwritten"] {
                if let Some(Value::Array(a)) = base.remove(k) {
                    lists.push((k.to_string(), a));
                }
            }
            let cl = call(
                "hub_state",
                vec![
                    ("project", Some(json!(project))),
                    ("repo", Some(json!(repo))),
                    ("branch", branch.map(|b| json!(b))),
                ],
            );
            Ok(page_object_sourced(
                &Value::Object(base),
                &lists,
                &cl,
                start,
                cap,
            ))
        }
        "hub_file" => {
            let project = need(args, "project")?;
            let repo = need(args, "repo")?;
            let path = need(args, "path")?;
            let view = match file_history(c, &project, &repo, &path)? {
                Answer::Found(v) => v,
                Answer::Empty(e) => return Ok(plain(serde_json::to_value(e)?)),
            };
            let lists = vec![
                ("notes".to_string(), list_of(&view.notes)),
                ("knowledge".to_string(), list_of(&view.knowledge)),
                ("commits".to_string(), list_of(&view.commits)),
                ("features".to_string(), list_of(&view.features)),
                ("symbols".to_string(), list_of(&view.symbols)),
            ];
            let cl = call(
                "hub_file",
                vec![
                    ("project", Some(json!(project))),
                    ("repo", Some(json!(repo))),
                    ("path", Some(json!(path))),
                ],
            );
            Ok(page_object_sourced(
                &json!({ "path": view.path }),
                &lists,
                &cl,
                start,
                cap,
            ))
        }
        _ => Err(refuse(404, "tool_not_found")),
    }
}

fn hub_get(c: &rusqlite::Connection, data_dir: &Path, args: &Value) -> Result<Reply> {
    let (reference, source) = (
        arg_str(args, "ref"),
        args.get("source").filter(|s| !s.is_null()),
    );
    if reference.is_some() == source.is_some() {
        return Err(refuse(422, "invalid_field:ref"));
    }
    let src: Source = match source {
        Some(s) => {
            serde_json::from_value(s.clone()).map_err(|_| refuse(422, "invalid_field:source"))?
        }
        None => decode_ref(reference.as_deref().unwrap_or(""))?,
    };
    let from = match arg_str(args, "cursor") {
        None => arg_i64(args, "from_line").map_or(1, |l| l.max(1) as usize),
        Some(cursor) => decode_cursor("hub_get", Some(&cursor))?.max(1),
    };
    let cl = match &reference {
        Some(r) => call("hub_get", vec![("ref", Some(json!(r)))]),
        None => call("hub_get", vec![("source", source.cloned())]),
    };
    Ok(plain(answer_value(&get_source_lines(
        c,
        data_dir,
        &src,
        from,
        &cl,
        MAX_REPLY_BYTES,
    )?)?))
}

fn hub_note(store: &Store, data_dir: &Path, user: &User, args: &Value) -> Result<Reply> {
    let mut input = Map::new();
    for k in ["project", "repo", "branch", "commit"] {
        input.insert(k.into(), args.get(k).cloned().unwrap_or(Value::Null));
    }
    input.insert(
        "dirty".into(),
        json!(args.get("dirty").and_then(Value::as_bool).unwrap_or(false)),
    );
    input.insert(
        "session_id".into(),
        json!(arg_str(args, "session_id").unwrap_or_else(|| format!("mcp-{}", iso_of(now_ms())))),
    );
    input.insert("auto".into(), json!(false));
    let mut refs = Map::new();
    for k in ["files", "symbols", "features", "tickets"] {
        refs.insert(
            k.into(),
            args.get("refs")
                .and_then(|r| r.get(k))
                .cloned()
                .unwrap_or_else(|| json!([])),
        );
    }
    input.insert("refs".into(), Value::Object(refs));
    input.insert(
        "sections".into(),
        args.get("sections").cloned().unwrap_or(Value::Null),
    );
    if let Some(a) = args.get("agent").filter(|a| !a.is_null()) {
        input.insert("agent".into(), a.clone());
    }
    let note = ingest_work_note(store, data_dir, user, &Value::Object(input))?;
    let mut out = json!({ "id": note.id, "redacted": note.redacted });
    if !note.unknown_features.is_empty() {
        out["unknown_features"] = json!(note.unknown_features);
    }
    Ok(plain(out))
}

fn hub_submit_document(store: &Store, data_dir: &Path, user: &User, args: &Value) -> Result<Reply> {
    let (project, filename, content) = (
        need(args, "project")?,
        need(args, "filename")?,
        arg_str(args, "content").unwrap_or_default(),
    );
    let bytes = if arg_str(args, "encoding").as_deref() == Some("base64") {
        base64::engine::general_purpose::STANDARD
            .decode(content.trim())
            .map_err(|_| refuse(422, "invalid_field:content"))?
    } else {
        content.into_bytes()
    };
    if bytes.len() > DOCUMENT_MAX_BYTES {
        return Err(refuse(413, "too_large"));
    }
    let note = arg_str(args, "note");
    let r = ingest_document(
        store,
        data_dir,
        &DocumentSubmission {
            user_id: user.id,
            project: &project,
            filename: &filename,
            bytes: &bytes,
            note: note.as_deref(),
        },
    )?;
    let mut out = json!({ "id": r.id, "chunks": r.chunks });
    if r.reason.is_some() {
        out["reason"] = json!("no_text");
    }
    Ok(plain(out))
}

fn hub_submit(store: &Store, data_dir: &Path, user: &User, args: &Value) -> Result<Reply> {
    require_role(user, &[Role::Dev, Role::Admin])?;
    let project = need(args, "project")?;
    match arg_str(args, "kind").as_deref() {
        Some("discovery-graph") => {
            let repo = need(args, "repo")?;
            let raw = need(args, "discovery_graph_json")?;
            let graph: Value =
                serde_json::from_str(&raw).map_err(|_| refuse(422, "invalid_discovery_graph"))?;
            let (branch, commit) = (arg_str(args, "branch"), arg_str(args, "commit"));
            let ancestors: Vec<String> = args
                .get("ancestors")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            let r = ingest_standalone_discovery(
                store,
                user,
                &StandaloneDiscoveryInput {
                    project: &project,
                    repo: &repo,
                    branch: branch.as_deref(),
                    commit: commit.as_deref(),
                    ancestors,
                    graph: &graph,
                },
            )?;
            Ok(plain(discovery_result_json(&r)))
        }
        Some("knowledge") => {
            let item = args
                .get("knowledge")
                .filter(|k| k.is_object())
                .ok_or_else(|| refuse(422, "missing_field:knowledge"))?;
            if let Some(id) = arg_i64(args, "from_candidate") {
                let list = |k: &str| -> Vec<String> {
                    item.get("refs")
                        .and_then(|r| r.get(k))
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(String::from))
                                .collect()
                        })
                        .unwrap_or_default()
                };
                let extra = AcceptExtra {
                    body: arg_str(item, "body"),
                    key: arg_str(item, "key"),
                    status: arg_str(item, "status"),
                    agent: arg_str(item, "agent"),
                    files: list("files"),
                    features: list("features"),
                    tickets: list("tickets"),
                };
                let key = accept_candidate(
                    store,
                    data_dir,
                    user,
                    &project,
                    id,
                    &arg_str(item, "kind").unwrap_or_default(),
                    &arg_str(item, "title").unwrap_or_default(),
                    &extra,
                )?;
                return Ok(plain(json!({ "key": key, "from_candidate": id })));
            }
            let mut input = item.clone();
            input["project"] = json!(project);
            let put = put_knowledge(store, data_dir, user, &input, None)?;
            Ok(plain(
                json!({ "key": put.key, "version": put.version, "created": put.created }),
            ))
        }
        Some("code-index") => {
            let b64 = need(args, "index_gz_base64")?;
            let summary = need(args, "summary")?;
            let gz = base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .map_err(|_| refuse(422, "invalid_field:index_gz_base64"))?;
            let r = ingest_code_index(
                store,
                data_dir,
                &CodeIndexSubmission {
                    user_id: user.id,
                    project: &project,
                    index_gz: &gz,
                    summary: &summary,
                },
            )?;
            let status = match r.status {
                IngestStatus::Replaced => "replaced",
                IngestStatus::Stale => "stale",
                IngestStatus::Divergent => "divergent",
            };
            let mut body = json!({ "id": r.id, "status": status, "warnings": r.warnings });
            if !r.kept_codes.is_empty() {
                body["kept_codes"] = json!(r.kept_codes);
            }
            Ok(plain(body))
        }
        Some("session-note") => {
            let (repo, branch, commit, text) = (
                need(args, "repo")?,
                need(args, "branch")?,
                need(args, "commit")?,
                need(args, "text")?,
            );
            let id = ingest_session_note(
                store,
                data_dir,
                &SessionNoteSubmission {
                    user_id: user.id,
                    project: &project,
                    repo: &repo,
                    branch: &branch,
                    commit: &commit,
                    text: &text,
                },
            )?;
            Ok(plain(json!({ "id": id })))
        }
        _ => Err(refuse(422, "invalid_field:kind")),
    }
}
