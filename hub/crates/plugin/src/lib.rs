//! The Claude Code plugin's core library (plugin/core/*.ts): config, repo detection, adapters per agent, the blocks injected into an
//! agent's context, frames, the session journal and the blocking hub client. Everything here is synchronous: a hook is a short process
//! and starts no async runtime.
pub mod adapters;
pub mod bash_rules;
pub mod bridge;
pub mod clip_window;
pub mod config;
pub mod events;
pub mod frame;
pub mod hook;
pub mod hub_client;
pub mod install;
pub mod journal;
pub mod local;
pub mod local_tools;
pub mod output_store;
pub mod render;
pub mod repo;
pub mod sandbox_config;
pub mod sandbox_policy;
pub mod sandbox_run;
pub mod script_run;
pub mod sdk_server;
pub mod server;
pub mod session_index;
pub mod session_log;
pub mod session_track;
pub mod templates;
pub mod tool_text;
pub mod tools;
pub mod types;
pub mod usage;
pub mod work;
