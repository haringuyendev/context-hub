//! The REST routes of src/server.ts and src/api.ts: the plugin's hooks speak HTTP only. Every handler runs behind the auth layer, which
//! puts the signed-in `User` in the request; a route that writes checks the role first (403), then the size of the body (413, rate.rs), then
//! reads it (422). Errors are `{ error, reason }`; the extractors of axum are not used for bodies and queries because they would answer
//! with their own status and a plain-text body.
use crate::app::AppState;
use crate::auth_mw::dev_only;
use crate::mcp::tool_calls::{discovery_result_json, error_body};
use crate::rate::{
    read_limited, API_JSON_MAX_BYTES, DISCOVERY_MAX_BYTES, SESSION_RECORDS_MAX_BYTES,
    SUBMIT_MAX_BYTES,
};
use axum::body::Body;
use axum::extract::{FromRequest, Multipart, Path, RawQuery, Request, State};
use axum::http::{header::CONTENT_TYPE, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use ctxhub_core::config::Conventions;
use ctxhub_store::auth::{HttpError, User};
use ctxhub_store::handoff::{latest_handoff, own_handoff, render_handoff, LatestQuery, OwnQuery};
use ctxhub_store::hint::{
    hint_for_error, hint_for_file, hint_for_name, ErrorQuery, FileQuery, NameQuery, ERROR_LINE_MAX,
    HINT_NAME_MAX,
};
use ctxhub_store::ingest_discovery::{ingest_standalone_discovery, StandaloneDiscoveryInput};
use ctxhub_store::notes::ingest_work_note;
use ctxhub_store::queries::common::{find_project, Answer};
use ctxhub_store::queries::memory::{
    file_history, recall as recall_query, repo_state, RecallQuery,
};
use ctxhub_store::repos::{
    enroll_repo, find_repo_by_origin, find_repo_by_path, RepoConfig,
};
use ctxhub_store::sessions::{get_session, ingest_records, now_ms};
use ctxhub_store::submit::{ingest_code_index, CodeIndexSubmission, IngestStatus};
use ctxhub_store::usage::{record_usage, UsageRecord};
use ctxhub_store::Store;
use serde::Serialize;
use serde_json::{json, Map, Value};

/// The packet text a caller may ask for: at most the default, at least enough for the closing `more` line and a record.
const HANDOFF_DEFAULT_BYTES: f64 = 4096.0;
const HANDOFF_MIN_BYTES: f64 = 256.0;
/// hub_run is gone, but plugins <=0.3.0 still report it; accepted for one more release.
const USAGE_TOOLS: [&str; 12] = [
    "hub_exec",
    "hub_batch",
    "hub_index",
    "hub_fetch",
    "hub_find_output",
    "hub_resume",
    "hub_stats",
    "hub_doctor",
    "hub_purge",
    "hook_deny",
    "hook_replace",
    "hub_run",
];

/// An error that answers `{ error, reason }` with the status of its `HttpError`, or 500 `internal` for any other.
pub struct ApiError(anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(e: E) -> ApiError {
        ApiError(e.into())
    }
}

pub fn http(status: u16, reason: &str) -> ApiError {
    ApiError(HttpError::new(status, reason).into())
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = error_body(&self.0);
        let status = body["error"]
            .as_u64()
            .and_then(|s| StatusCode::from_u16(s as u16).ok())
            .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        (
            status,
            [(CONTENT_TYPE, "application/json")],
            body.to_string(),
        )
            .into_response()
    }
}

type Reply = Result<Json<Value>, ApiError>;

fn to_json<T: Serialize>(v: &T) -> Result<Value, ApiError> {
    Ok(serde_json::to_value(v)?)
}

/// Runs a store call off the async threads (SQLite is blocking).
async fn blocking<T: Send + 'static>(
    state: &AppState,
    f: impl FnOnce(&Store, &std::path::Path) -> anyhow::Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    let (store, dir) = (state.store.clone(), state.data_dir.clone());
    let done = tokio::task::spawn_blocking(move || f(&store, &dir))
        .await
        .map_err(anyhow::Error::from)?;
    Ok(done?)
}

/// The JSON object of a request body of at most `max` bytes.
async fn json_body(req: Request, max: usize) -> Result<Map<String, Value>, ApiError> {
    let (parts, body) = req.into_parts();
    let bytes = read_limited(&parts.headers, body, max).await?;
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(m)) => Ok(m),
        _ => Err(http(422, "invalid_json")),
    }
}

/// A required string field of the body.
fn text(source: &Map<String, Value>, name: &str) -> Result<String, ApiError> {
    match source.get(name).and_then(Value::as_str) {
        Some(v) if !v.is_empty() => Ok(v.to_string()),
        _ => Err(http(422, &format!("missing_field:{name}"))),
    }
}

/// An optional string field; absent or not a string reads as empty and the data layer decides if that is allowed.
fn optional_text(source: &Map<String, Value>, name: &str) -> String {
    source
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// The query string as Hono reads it: the first value of a name, `+` and %XX decoded.
struct Query(Vec<(String, String)>);

impl Query {
    fn of(raw: Option<String>) -> Query {
        Query(
            raw.and_then(|q| serde_urlencoded::from_str(&q).ok())
                .unwrap_or_default(),
        )
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// A required, non-empty parameter.
    fn text(&self, name: &str) -> Result<String, ApiError> {
        match self.get(name) {
            Some(v) if !v.is_empty() => Ok(v.to_string()),
            _ => Err(http(422, &format!("missing_field:{name}"))),
        }
    }

    /// A parameter that is absent or empty reads as None.
    fn non_empty(&self, name: &str) -> Option<String> {
        self.get(name).filter(|v| !v.is_empty()).map(String::from)
    }
}

/// JavaScript's `Number(text)`: NaN for anything that is not a number, 0 for blank text.
fn js_number(s: &str) -> f64 {
    let t = s.trim();
    if t.is_empty() {
        return 0.0;
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    if t.chars().all(|c| c.is_ascii_digit() || "+-.eE".contains(c)) {
        t.parse().unwrap_or(f64::NAN)
    } else {
        f64::NAN
    }
}

fn is_integer(n: f64) -> bool {
    n.is_finite() && n.fract() == 0.0
}

fn answer_or_404<T: Serialize>(a: Answer<T>) -> Reply {
    match a {
        Answer::Found(v) => Ok(Json(to_json(&v)?)),
        Answer::Empty(e) => Err(http(404, &e.reason)),
    }
}

// ---- GET /api/repo, POST /api/repos ----

pub async fn repo(State(st): State<AppState>, RawQuery(q): RawQuery) -> Reply {
    let q = Query::of(q);
    let (origin, path) = (q.non_empty("origin"), q.non_empty("path"));
    if origin.is_none() && path.is_none() {
        return Err(http(422, "missing_field:origin"));
    }
    if origin.is_some() && path.is_some() {
        return Err(http(422, "invalid_field:path"));
    }
    let found = blocking(&st, move |s, _| match (origin, path) {
        (Some(o), _) => find_repo_by_origin(s, &o),
        (None, Some(p)) => find_repo_by_path(s, &p),
        (None, None) => Ok(None),
    })
    .await?;
    match found {
        Some(r) => Ok(Json(to_json(&r)?)),
        None => Err(http(404, "repo_not_found")),
    }
}

/// The error `enroll_repo` would give for a config the typed `RepoConfig` cannot hold (unknown conventions, a bad `exclude`): the same
/// checks, in the same order, as Bun's validate.
fn bad_repo_field(origin: &str, path: &str, conventions: &str) -> ApiError {
    if origin.is_empty() && path.is_empty() {
        return http(422, "missing_field:origin");
    }
    if !origin.is_empty() && !path.is_empty() {
        return http(422, "invalid_field:local_path");
    }
    if origin.is_empty() && !std::path::Path::new(path).is_absolute() {
        return http(422, "invalid_field:local_path");
    }
    if !["his-server", "generic", "folder"].contains(&conventions)
        || (conventions == "folder" && !origin.is_empty())
    {
        return http(422, "invalid_field:conventions");
    }
    http(422, "invalid_field:exclude")
}

pub async fn repos(
    State(st): State<AppState>,
    Extension(user): Extension<User>,
    req: Request,
) -> Reply {
    dev_only(&user)?;
    let body = json_body(req, API_JSON_MAX_BYTES).await?;
    let (project, repo) = (text(&body, "project")?, text(&body, "repo")?);
    let origin = optional_text(&body, "origin");
    let conventions = text(&body, "conventions")?;
    let default_branch = text(&body, "default_branch")?;
    let local_path = optional_text(&body, "local_path");
    let exclude: Option<Vec<String>> = match body.get("exclude") {
        None | Some(Value::Null) => Some(vec![]),
        Some(Value::Array(a)) => a.iter().map(|x| x.as_str().map(String::from)).collect(),
        Some(_) => None,
    };
    let parsed = serde_json::from_value::<Conventions>(Value::String(conventions.clone()));
    let (Ok(conventions), Some(exclude)) = (parsed, exclude) else {
        return Err(bad_repo_field(&origin, &local_path, &conventions));
    };
    let cfg = RepoConfig {
        project,
        repo,
        origin,
        local_path: (!local_path.is_empty()).then_some(local_path),
        conventions,
        default_branch,
        exclude,
    };
    // an old client may still send `feature_regex`: features come from the code graph, so the key is ignored
    let move_ = body.get("move") == Some(&Value::Bool(true));
    let (id, created) = blocking(&st, move |s, _| {
        enroll_repo(s, &user, &cfg, move_)
    })
    .await?;
    Ok(Json(json!({ "id": id, "created": created })))
}

// ---- GET /api/state, /api/file, /api/hint; POST /api/recall ----

pub async fn state(State(st): State<AppState>, RawQuery(q): RawQuery) -> Reply {
    let q = Query::of(q);
    let (project, repo) = (q.text("project")?, q.text("repo")?);
    let branch = q.non_empty("branch");
    let answer = blocking(&st, move |s, _| {
        s.read(|c| {
            let branch = match branch {
                Some(b) => b,
                None => find_project(c, &project)?
                    .map(|p| p.default_branch)
                    .unwrap_or_default(),
            };
            repo_state(c, &project, &repo, &branch)
        })
    })
    .await?;
    answer_or_404(answer)
}

pub async fn file(State(st): State<AppState>, RawQuery(q): RawQuery) -> Reply {
    let q = Query::of(q);
    let (project, repo, path) = (q.text("project")?, q.text("repo")?, q.text("path")?);
    let answer = blocking(&st, move |s, _| {
        s.read(|c| file_history(c, &project, &repo, &path))
    })
    .await?;
    answer_or_404(answer)
}

/// JavaScript's `string.length`: UTF-16 code units.
fn js_len(s: &str) -> usize {
    s.encode_utf16().count()
}

pub async fn hint(
    State(st): State<AppState>,
    Extension(user): Extension<User>,
    RawQuery(q): RawQuery,
) -> Reply {
    let q = Query::of(q);
    let kind = q.text("kind")?;
    if !["name", "file", "error"].contains(&kind.as_str()) {
        return Err(http(422, "invalid_field:kind"));
    }
    let (project, repo) = (q.text("project")?, q.text("repo")?);
    let found: Option<Value> = match kind.as_str() {
        "file" => {
            let file = q.text("path")?;
            if js_len(&file) > 500 {
                return Err(http(422, "invalid_field:path"));
            }
            blocking(&st, move |s, _| {
                s.read(|c| {
                    hint_for_file(
                        c,
                        &user,
                        &FileQuery {
                            project: &project,
                            repo: &repo,
                            file: &file,
                        },
                    )?
                    .map(|h| Ok(serde_json::to_value(h)?))
                    .transpose()
                })
            })
            .await?
        }
        "error" => {
            let error_line = q.text("error_line")?;
            if js_len(&error_line) > ERROR_LINE_MAX {
                return Err(http(422, "invalid_field:error_line"));
            }
            blocking(&st, move |s, _| {
                s.read(|c| {
                    hint_for_error(
                        c,
                        &user,
                        &ErrorQuery {
                            project: &project,
                            repo: &repo,
                            error_line: &error_line,
                        },
                    )?
                    .map(|h| Ok(serde_json::to_value(h)?))
                    .transpose()
                })
            })
            .await?
        }
        _ => {
            let name = q.text("q")?;
            if js_len(&name) > HINT_NAME_MAX {
                return Err(http(422, "invalid_field:q"));
            }
            blocking(&st, move |s, _| {
                s.read(|c| {
                    hint_for_name(
                        c,
                        &user,
                        &NameQuery {
                            project: &project,
                            repo: &repo,
                            name: &name,
                        },
                    )?
                    .map(|h| Ok(serde_json::to_value(h)?))
                    .transpose()
                })
            })
            .await?
        }
    };
    found.map(Json).ok_or_else(|| http(404, "no_match"))
}

pub async fn recall(State(st): State<AppState>, req: Request) -> Reply {
    let body = json_body(req, API_JSON_MAX_BYTES).await?;
    let exclude: Vec<String> = body
        .get("exclude")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let (project, repo, prompt) = (
        text(&body, "project")?,
        text(&body, "repo")?,
        text(&body, "prompt")?,
    );
    let items = blocking(&st, move |s, _| {
        s.read(|c| {
            recall_query(
                c,
                &RecallQuery {
                    project: &project,
                    repo: &repo,
                    prompt: &prompt,
                    exclude: &exclude,
                },
            )
        })
    })
    .await?;
    Ok(Json(json!({ "items": to_json(&items)? })))
}

// ---- POST /api/usage, /api/note ----

/// A size field: a non-negative integer (JSON `1.0` counts, as in JavaScript).
fn size_field(body: &Map<String, Value>, name: &str) -> Result<i64, ApiError> {
    match body.get(name).and_then(Value::as_f64) {
        Some(n) if is_integer(n) && n >= 0.0 => Ok(n as i64),
        _ => Err(http(400, &format!("invalid_field:{name}"))),
    }
}

/// Size-only measures of the local sandbox tools; reads tool, served, source and nothing else.
pub async fn usage(
    State(st): State<AppState>,
    Extension(user): Extension<User>,
    req: Request,
) -> Reply {
    let body = json_body(req, API_JSON_MAX_BYTES).await?;
    let tool = match body.get("tool").and_then(Value::as_str) {
        Some(t) if USAGE_TOOLS.contains(&t) => t.to_string(),
        _ => return Err(http(400, "invalid_field:tool")),
    };
    let (served, source) = (size_field(&body, "served")?, size_field(&body, "source")?);
    blocking(&st, move |s, _| {
        record_usage(
            s,
            &UsageRecord {
                user: user.id,
                session: None,
                tool: &tool,
                mode: None,
                served,
                source,
            },
        );
        Ok(())
    })
    .await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn note(
    State(st): State<AppState>,
    Extension(user): Extension<User>,
    req: Request,
) -> Reply {
    dev_only(&user)?;
    let body = Value::Object(json_body(req, API_JSON_MAX_BYTES).await?);
    let n = blocking(&st, move |s, dir| ingest_work_note(s, dir, &user, &body)).await?;
    let mut out = json!({ "id": n.id, "redacted": n.redacted });
    if !n.unknown_features.is_empty() {
        out["unknown_features"] = json!(n.unknown_features);
    }
    Ok(Json(out))
}

// ---- POST /api/submit-discovery, /api/session/records; GET /api/handoff, /api/session/{id} ----

pub async fn submit_discovery(
    State(st): State<AppState>,
    Extension(user): Extension<User>,
    req: Request,
) -> Reply {
    dev_only(&user)?;
    let body = json_body(req, DISCOVERY_MAX_BYTES).await?;
    let graph = match body.get("graph") {
        Some(g) if !g.is_null() => g.clone(),
        _ => body
            .get("discovery_graph")
            .cloned()
            .ok_or_else(|| http(422, "missing_field:graph"))?,
    };
    // Deliberately stricter than Bun: an ancestors array with a non-string in it is a 422 here, where Bun's route passed it on unchecked.
    if body.get("ancestors").is_some_and(|a| !a.is_array()) {
        return Err(http(422, "invalid_field:ancestors"));
    }
    let (project, repo) = (text(&body, "project")?, text(&body, "repo")?);
    let ancestors: Vec<String> = match body.get("ancestors") {
        Some(Value::Array(a)) => a
            .iter()
            .map(|x| x.as_str().map(String::from))
            .collect::<Option<_>>()
            .ok_or_else(|| http(422, "invalid_field:ancestors"))?,
        _ => vec![],
    };
    let (branch, commit) = (
        optional_text(&body, "branch"),
        optional_text(&body, "commit"),
    );
    let r = blocking(&st, move |s, _| {
        ingest_standalone_discovery(
            s,
            &user,
            &StandaloneDiscoveryInput {
                project: &project,
                repo: &repo,
                branch: (!branch.is_empty()).then_some(branch.as_str()),
                commit: (!commit.is_empty()).then_some(commit.as_str()),
                ancestors,
                graph: &graph,
            },
        )
    })
    .await?;
    Ok(Json(discovery_result_json(&r)))
}

pub async fn session_records(
    State(st): State<AppState>,
    Extension(user): Extension<User>,
    req: Request,
) -> Reply {
    dev_only(&user)?;
    let body = Value::Object(json_body(req, SESSION_RECORDS_MAX_BYTES).await?);
    let done = blocking(&st, move |s, _| ingest_records(s, &user, &body, now_ms())).await?;
    Ok(Json(to_json(&done)?))
}

pub async fn handoff(
    State(st): State<AppState>,
    Extension(user): Extension<User>,
    RawQuery(q): RawQuery,
) -> Reply {
    dev_only(&user)?;
    let q = Query::of(q);
    let (project, repo, branch) = (q.text("project")?, q.text("repo")?, q.text("branch")?);
    let (head, agent_session, agent) = (
        q.non_empty("head"),
        q.non_empty("agent_session"),
        q.non_empty("agent"),
    );
    let asked = q.get("max_bytes").map_or(HANDOFF_DEFAULT_BYTES, js_number);
    let max_bytes = if is_integer(asked) {
        asked.clamp(HANDOFF_MIN_BYTES, HANDOFF_DEFAULT_BYTES)
    } else {
        HANDOFF_DEFAULT_BYTES
    } as usize;
    let own = q.get("self") == Some("1");
    let found = blocking(&st, move |s, _| {
        let now = now_ms();
        if own {
            match &agent_session {
                Some(a) => own_handoff(
                    s,
                    &user,
                    &OwnQuery {
                        project: &project,
                        repo: &repo,
                        branch: &branch,
                        head: head.as_deref(),
                        agent_session: a,
                        agent: agent.as_deref(),
                    },
                    now,
                ),
                None => Ok(None),
            }
        } else {
            let q = LatestQuery {
                project: &project,
                repo: &repo,
                branch: &branch,
                head: head.as_deref(),
                exclude_agent_session: agent_session.as_deref(),
                exclude_agent: agent.as_deref(),
            };
            latest_handoff(s, &user, &q, now)
        }
    })
    .await?;
    let Some(h) = found else {
        return Err(http(404, "no_handoff"));
    };
    let Value::Object(mut packet) = to_json(&h)? else {
        return Err(http(500, "internal"));
    };
    packet.insert("text".into(), Value::String(render_handoff(&h, max_bytes)));
    Ok(Json(Value::Object(packet)))
}

pub async fn session(
    State(st): State<AppState>,
    Extension(user): Extension<User>,
    Path(id): Path<String>,
    RawQuery(q): RawQuery,
) -> Reply {
    dev_only(&user)?;
    let id = js_number(&id);
    if !is_integer(id) || id < 1.0 {
        return Err(http(422, "invalid_field:id"));
    }
    let from = js_number(Query::of(q).get("from").unwrap_or("0"));
    let from = if is_integer(from) && from > 0.0 {
        from as i64
    } else {
        0
    };
    let found = blocking(&st, move |s, _| {
        get_session(s, &user, id as i64, from, 500, now_ms())
    })
    .await?;
    match found {
        Some(v) => Ok(Json(to_json(&v)?)),
        None => Err(http(404, "session_not_found")),
    }
}

// ---- POST /api/submit ----

/// A multipart code-index upload (dev/admin), for the dev-side hook.
pub async fn submit(
    State(st): State<AppState>,
    Extension(user): Extension<User>,
    req: Request,
) -> Result<Response, ApiError> {
    dev_only(&user)?;
    let (parts, body) = req.into_parts();
    let bytes = read_limited(&parts.headers, body, SUBMIT_MAX_BYTES).await?;
    let invalid = |_| http(422, "invalid_multipart");
    let mut multipart = Multipart::from_request(Request::from_parts(parts, Body::from(bytes)), &())
        .await
        .map_err(|_| http(422, "invalid_multipart"))?;
    // name, whether it came as a file, content
    let mut form: Vec<(String, bool, Vec<u8>)> = Vec::new();
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| http(422, "invalid_multipart"))?
    {
        let (name, is_file) = (
            field.name().unwrap_or("").to_string(),
            field.file_name().is_some(),
        );
        form.push((
            name,
            is_file,
            field.bytes().await.map_err(invalid)?.to_vec(),
        ));
    }
    let field = |name: &str| -> Result<&(String, bool, Vec<u8>), ApiError> {
        match form.iter().find(|f| f.0 == name) {
            Some(f) if f.1 || !f.2.is_empty() => Ok(f),
            _ => Err(http(422, &format!("missing_field:{name}"))),
        }
    };
    let string = |name: &str| -> Result<String, ApiError> {
        Ok(String::from_utf8_lossy(&field(name)?.2).into_owned())
    };
    if string("kind")? != "code-index" {
        return Err(http(422, "unsupported_kind"));
    }
    let (project, summary) = (string("project")?, string("summary")?);
    let index = field("index")?;
    if !index.1 {
        return Err(http(422, "missing_field:index"));
    }
    let index_gz = index.2.clone();
    let r = blocking(&st, move |s, dir| {
        ingest_code_index(
            s,
            dir,
            &CodeIndexSubmission {
                user_id: user.id,
                project: &project,
                index_gz: &index_gz,
                summary: &summary,
            },
        )
    })
    .await?;
    let status = if r.status == IngestStatus::Stale {
        StatusCode::CONFLICT
    } else {
        StatusCode::OK
    };
    let label = match r.status {
        IngestStatus::Replaced => "replaced",
        IngestStatus::Stale => "stale",
        IngestStatus::Divergent => "divergent",
    };
    let mut body = json!({ "id": r.id, "status": label });
    // the codes the hub keeps for features of this index: what `index run` printed is not what the hub shows for them
    if !r.kept_codes.is_empty() {
        body["kept_codes"] = json!(r.kept_codes);
    }
    Ok((status, Json(body)).into_response())
}
