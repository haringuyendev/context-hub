//! The size limits of the routes (src/api.ts, src/server.ts). The Bun hub has no request-rate limiter, so "giới hạn tần suất" of the plan is
//! these byte limits; a body over its limit is answered 413 `too_large`.
use crate::api::{http, ApiError};
use crate::mcp::tool_calls::DOCUMENT_MAX_BYTES;
use axum::body::{to_bytes, Body, Bytes};
use axum::http::{header::CONTENT_LENGTH, HeaderMap};
use ctxhub_store::auth::Role;

/// The JSON write and recall routes.
pub const API_JSON_MAX_BYTES: usize = 256 * 1024;
/// A batch of 200 session records may be larger than the other JSON bodies.
pub const SESSION_RECORDS_MAX_BYTES: usize = 4 * 1024 * 1024;
pub const DISCOVERY_MAX_BYTES: usize = 16 * 1024 * 1024;
pub const SUBMIT_MAX_BYTES: usize = 50 * 1024 * 1024;

/// The largest /mcp body of a role (src/server.ts `mcpMaxBody`): a JSON-RPC message holding a base64 payload plus 1 MB for the rest of it. A ba
/// only submits documents (10 MB), a dev or an admin also code indexes (50 MB).
pub fn mcp_max_bytes(role: Role) -> usize {
    let payload = if role == Role::Ba {
        DOCUMENT_MAX_BYTES
    } else {
        SUBMIT_MAX_BYTES
    };
    (payload * 4).div_ceil(3) + 1024 * 1024
}

fn too_large() -> ApiError {
    http(413, "too_large")
}

/// The body of a request whose size is at most `max`: a larger Content-Length is refused before reading, and a body that turns out larger
/// than it said is refused as it is read.
pub async fn read_limited(headers: &HeaderMap, body: Body, max: usize) -> Result<Bytes, ApiError> {
    let declared = headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok());
    if declared.is_some_and(|n| n > max as u64) {
        return Err(too_large());
    }
    to_bytes(body, max).await.map_err(|_| too_large())
}
