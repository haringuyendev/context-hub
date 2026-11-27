//! GET /api/format: the version of the data format and the kinds of data a client may submit.
use axum::Json;
use ctxhub_core::format::{fields, FORMAT_VERSION};
use serde_json::{json, Value};

pub async fn format() -> Json<Value> {
    let kinds: Vec<&str> = fields().iter().map(|(kind, _)| *kind).collect();
    Json(json!({ "format_version": FORMAT_VERSION, "kinds": kinds }))
}
