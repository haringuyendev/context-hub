//! The MCP side of the server. `hub_tool` is the `hub` entry tool, `tool_calls` runs every tool by name over the store, `tools` lists the 15
//! tools with their schemas, `args` checks the arguments against them, `instructions` holds the rules sent on `initialize`, `reply` is the cap
//! every reply fits in, and this module is the /mcp endpoint: Streamable HTTP in the stateless JSON mode of the Bun hub (one JSON-RPC message in
//! the POST, one JSON answer back, no session, no event stream).
//!
//! The JSON-RPC is written on axum instead of using `rmcp`: the instructions depend on the caller's role and the SDK's server handler has no
//! request to read it from, the 413 and 401 bodies are the hub's own `{ error, reason }`, and the tool schemas have to be the zod ones verbatim.
//! What the endpoint needs is four methods, which is less code than the glue.
pub mod args;
pub mod hub_tool;
pub mod instructions;
pub mod reply;
pub mod tool_calls;
pub mod tools;

use crate::api::ApiError;
use crate::app::AppState;
use crate::auth_mw::authenticate;
use crate::rate::{mcp_max_bytes, read_limited};
use axum::extract::{Request, State};
use axum::http::{header::CONTENT_TYPE, Method, StatusCode};
use axum::middleware::from_fn_with_state;
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use axum::{Extension, Router};
use ctxhub_store::auth::User;
use serde_json::{json, Value};

const SERVER_NAME: &str = "context-hub";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
const LATEST_PROTOCOL: &str = "2025-06-18";
const PROTOCOLS: [&str; 4] = [LATEST_PROTOCOL, "2025-03-26", "2024-11-05", "2024-10-07"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// The /mcp endpoint, behind the bearer authentication.
pub fn service(state: AppState) -> Router {
    Router::new()
        .route("/mcp", any(endpoint))
        .layer(from_fn_with_state(state.clone(), authenticate))
        .with_state(state)
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn json_response(status: StatusCode, body: &Value) -> Response {
    (
        status,
        [(CONTENT_TYPE, "application/json")],
        body.to_string(),
    )
        .into_response()
}

async fn endpoint(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
    req: Request,
) -> Result<Response, ApiError> {
    if req.method() != Method::POST {
        return Ok(json_response(
            StatusCode::METHOD_NOT_ALLOWED,
            &rpc_error(Value::Null, -32000, "Method not allowed."),
        ));
    }
    let (parts, body) = req.into_parts();
    let bytes = read_limited(&parts.headers, body, mcp_max_bytes(user.role)).await?;
    let Ok(message) = serde_json::from_slice::<Value>(&bytes) else {
        return Ok(json_response(
            StatusCode::BAD_REQUEST,
            &rpc_error(Value::Null, PARSE_ERROR, "Parse error: Invalid JSON"),
        ));
    };
    let (Some(method), id) = (
        message.get("method").and_then(Value::as_str),
        message.get("id").cloned(),
    ) else {
        // a response of the client, or something that is no message at all
        let ok = message.is_object()
            && (message.get("result").is_some() || message.get("error").is_some());
        return Ok(if ok {
            StatusCode::ACCEPTED.into_response()
        } else {
            json_response(
                StatusCode::BAD_REQUEST,
                &rpc_error(
                    Value::Null,
                    INVALID_REQUEST,
                    "Invalid Request: not a JSON-RPC message",
                ),
            )
        });
    };
    let Some(id) = id else {
        // a notification (notifications/initialized, ...) has no answer
        return Ok(StatusCode::ACCEPTED.into_response());
    };
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    Ok(json_response(
        StatusCode::OK,
        &dispatch(&state, &user, method, id, &params).await,
    ))
}

async fn dispatch(state: &AppState, user: &User, method: &str, id: Value, params: &Value) -> Value {
    match method {
        "initialize" => {
            let asked = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("");
            let protocol = PROTOCOLS
                .iter()
                .copied()
                .find(|p| *p == asked)
                .unwrap_or(LATEST_PROTOCOL);
            rpc_result(
                id,
                json!({
                    "protocolVersion": protocol,
                    "capabilities": { "tools": { "listChanged": true } },
                    "serverInfo": { "name": SERVER_NAME, "version": SERVER_VERSION },
                    "instructions": instructions::instructions_for(user.role),
                }),
            )
        }
        "ping" => rpc_result(id, json!({})),
        "tools/list" => rpc_result(
            id,
            json!({ "tools": tools::TOOLS.iter().map(tools::ToolDef::listed).collect::<Vec<_>>() }),
        ),
        "tools/call" => call(state, user, id, params).await,
        _ => rpc_error(id, METHOD_NOT_FOUND, &format!("Method not found: {method}")),
    }
}

fn tool_result(text: String, is_error: bool) -> Value {
    let mut r = json!({ "content": [{ "type": "text", "text": text }] });
    if is_error {
        r["isError"] = json!(true);
    }
    r
}

async fn call(state: &AppState, user: &User, id: Value, params: &Value) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return rpc_error(
            id,
            INVALID_PARAMS,
            "MCP error -32602: Invalid params: name is required",
        );
    };
    let Some(def) = tools::tool(name) else {
        return rpc_error(
            id,
            INVALID_PARAMS,
            &format!("MCP error -32602: Tool {name} not found"),
        );
    };
    let given = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let args = match args::check_args(&def.schema(), &given) {
        Ok(a) => a,
        Err(why) => {
            let text = format!("MCP error -32602: Input validation error: Invalid arguments for tool {name}: {why}");
            return rpc_result(id, tool_result(text, true));
        }
    };
    let (store, dir, user, name) = (
        state.store.clone(),
        state.data_dir.clone(),
        user.clone(),
        def.name,
    );
    match tokio::task::spawn_blocking(move || {
        tool_calls::call_tool(&store, &dir, &user, name, &args)
    })
    .await
    {
        Ok(out) => rpc_result(id, tool_result(out.text, out.is_error)),
        Err(e) => {
            eprintln!("tool {name}: {e}");
            rpc_result(
                id,
                tool_result(
                    json!({ "error": 500, "reason": "internal" }).to_string(),
                    true,
                ),
            )
        }
    }
}
