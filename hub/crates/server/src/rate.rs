//! The size limits of the routes (src/api.ts, src/server.ts). The Bun hub has no request-rate limiter, so "giới hạn tần suất" of the plan is
//! these byte limits; a body over its limit is answered 413 `too_large`.
use crate::api::{http, ApiError};
use axum::body::{to_bytes, Body, Bytes};
use axum::http::{header::CONTENT_LENGTH, HeaderMap};

/// The JSON write and recall routes.
pub const API_JSON_MAX_BYTES: usize = 256 * 1024;
/// A batch of 200 session records may be larger than the other JSON bodies.
pub const SESSION_RECORDS_MAX_BYTES: usize = 4 * 1024 * 1024;
pub const DISCOVERY_MAX_BYTES: usize = 16 * 1024 * 1024;
pub const SUBMIT_MAX_BYTES: usize = 50 * 1024 * 1024;

fn too_large() -> ApiError {
    http(413, "too_large")
}

/// The body of a request whose size is at most `max`: a larger Content-Length is refused before reading, and a body that turns out larger
/// than it said is refused as it is read.
pub async fn read_limited(headers: &HeaderMap, body: Body, max: usize) -> Result<Bytes, ApiError> {
    let declared = headers.get(CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok());
    if declared.is_some_and(|n| n > max as u64) {
        return Err(too_large());
    }
    to_bytes(body, max).await.map_err(|_| too_large())
}
