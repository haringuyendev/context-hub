//! The axum app: the routes of src/server.ts, auth in front of every /api route, and the listener.
use crate::api;
use crate::auth_mw::authenticate;
use crate::format_route;
use crate::mcp;
use axum::extract::{DefaultBodyLimit, Request};
use axum::http::StatusCode;
use axum::middleware::{from_fn, from_fn_with_state, Next};
use axum::response::Response;
use axum::routing::{any, get, post};
use axum::{Json, Router};
use ctxhub_store::sessions::{now_ms, purge_store_if_due};
use ctxhub_store::Store;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<Store>,
    pub data_dir: PathBuf,
}

async fn health() -> Json<Value> {
    Json(json!({ "ok": true }))
}

/// Hono answers an unknown route, or a known route with another method, with this plain 404.
async fn not_found() -> (StatusCode, &'static str) {
    (StatusCode::NOT_FOUND, "404 Not Found")
}

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/api/format", get(format_route::format))
        .route("/api/submit", post(api::submit))
        .route("/api/repo", get(api::repo))
        .route("/api/repos", post(api::repos))
        .route("/api/state", get(api::state))
        .route("/api/file", get(api::file))
        .route("/api/hint", get(api::hint))
        .route("/api/recall", post(api::recall))
        .route("/api/usage", post(api::usage))
        .route("/api/note", post(api::note))
        .route("/api/submit-discovery", post(api::submit_discovery))
        .route("/api/session/records", post(api::session_records))
        .route("/api/handoff", get(api::handoff))
        .route("/api/session/{id}", get(api::session))
        // Unknown /api paths still need a token first, as in Hono.
        .route("/api/{*rest}", any(not_found))
        .method_not_allowed_fallback(not_found)
        // The routes size their own bodies (rate.rs); axum's 2 MB default would answer its own 413.
        .layer(DefaultBodyLimit::disable())
        .layer(from_fn_with_state(state.clone(), authenticate));
    Router::new()
        .route("/health", get(health))
        .merge(api)
        .fallback(not_found)
        .with_state(state.clone())
        .merge(mcp::service(state))
        .layer(from_fn(request_timing))
}

/// `CTXHUB_REQ_LOG=1`: one line per request on stderr, `req <method> <path> <status> <ms>ms`. Sizes and times only: no query, no header, no body.
async fn request_timing(req: Request, next: Next) -> Response {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ON.get_or_init(|| std::env::var("CTXHUB_REQ_LOG").is_ok_and(|v| !v.is_empty() && v != "0"))
    {
        return next.run(req).await;
    }
    let (method, path) = (req.method().clone(), req.uri().path().to_string());
    let started = std::time::Instant::now();
    let res = next.run(req).await;
    eprintln!(
        "req {method} {path} {} {}ms",
        res.status().as_u16(),
        started.elapsed().as_millis()
    );
    res
}

/// Retention also runs while nobody sends or reads anything.
fn spawn_purge(store: Arc<Store>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60 * 60));
        tick.tick().await;
        loop {
            tick.tick().await;
            let store = store.clone();
            match tokio::task::spawn_blocking(move || purge_store_if_due(&store, now_ms())).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => eprintln!("session purge failed: {e:#}"),
                Err(e) => eprintln!("session purge failed: {e}"),
            }
        }
    });
}

/// Serves `state` on an open listener until the process ends. Bun's `idleTimeout: 120` has no counterpart: `axum::serve` has no idle or keep-alive setting, and
/// a timeout layer would cap whole requests (a 50 MB upload) rather than idle connections, so connections are left to hyper's defaults.
pub async fn serve_on(listener: TcpListener, state: AppState) -> anyhow::Result<()> {
    spawn_purge(state.store.clone());
    axum::serve(listener, router(state)).await?;
    Ok(())
}

/// Binds `addr` (port 0 picks a free one), prints the address it listens on and serves.
pub async fn serve(addr: SocketAddr, state: AppState) -> anyhow::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    println!(
        "context-hub listening on http://{}  data={}",
        listener.local_addr()?,
        state.data_dir.display()
    );
    serve_on(listener, state).await
}
