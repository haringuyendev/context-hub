//! The Claude Code plugin's core library (plugin/core/*.ts): config, repo detection, adapters per agent, the blocks injected into an
//! agent's context, frames, the session journal and the blocking hub client. Everything here is synchronous: a hook is a short process
//! and starts no async runtime.
pub mod adapters;
pub mod config;
pub mod error_line;
pub mod events;
pub mod frame;
pub mod hook;
pub mod hub_client;
pub mod journal;
pub mod render;
pub mod repo;
pub mod session_index;
pub mod session_log;
pub mod session_track;
pub mod tool_text;
pub mod types;
pub mod usage;
pub mod work;
