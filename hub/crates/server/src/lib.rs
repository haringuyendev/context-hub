//! The hub server: MCP tools over the store (src/mcp.ts, src/hub-tool.ts) and the HTTP routes of src/server.ts and src/api.ts.
pub mod admin;
pub mod allow_run_tool;
pub mod api;
pub mod app;
pub mod auth_mw;
pub mod format_route;
pub mod local;
pub mod mcp;
pub mod rate;

pub use app::{router, serve, serve_on, AppState};
