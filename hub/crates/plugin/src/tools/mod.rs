//! The local tools the bridge serves (plugin/core/tools/*.ts, local-tools.ts's `ToolCtx`). Task 24: hub_exec and hub_batch and what the script
//! SDK needs from the others (`fetch`, `index`: only the helpers the SDK shares with hub_fetch and hub_index).
pub mod batch;
pub mod exec;
pub mod fetch;
pub mod index;

use crate::output_store::{FindOpts, FindResult, Put, PutResult, Store};
use anyhow::Result;
use std::path::PathBuf;

/// The reply limit of every local tool.
pub const REPLY_LIMIT: usize = 4096;

/// A tool's answer: the text and whether it is an error (`isError`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResult {
    pub text: String,
    pub is_error: bool,
}

pub fn ok(text: impl Into<String>) -> ToolResult {
    ToolResult { text: text.into(), is_error: false }
}

pub fn fail(text: impl Into<String>) -> ToolResult {
    ToolResult { text: text.into(), is_error: true }
}

/// What the tools use of the output store; the real `Store` implements it, a test may wrap one to make a call fail.
pub trait ToolStore {
    fn put(&self, o: &Put) -> Result<PutResult>;
    fn search(&self, q: &str, opts: &FindOpts) -> Result<FindResult>;
    fn record_usage(&self, session: &str, tool: &str, served: i64, source: i64) -> Result<()>;
}

impl ToolStore for Store {
    fn put(&self, o: &Put) -> Result<PutResult> {
        Store::put(self, o)
    }
    fn search(&self, q: &str, opts: &FindOpts) -> Result<FindResult> {
        Store::search(self, q, opts)
    }
    fn record_usage(&self, session: &str, tool: &str, served: i64, source: i64) -> Result<()> {
        Store::record_usage(self, session, tool, served, source)
    }
}

/// What every local tool gets: where it starts, the project root it must stay inside, the session, and the output store (None: it cannot
/// be opened).
pub struct ToolCtx<'a> {
    pub cwd: PathBuf,
    pub project_dir: PathBuf,
    pub session: String,
    pub store: &'a dyn Fn() -> Option<&'a dyn ToolStore>,
    pub reply_limit: Option<usize>,
}

impl<'a> ToolCtx<'a> {
    pub fn new(cwd: impl Into<PathBuf>, project_dir: impl Into<PathBuf>, session: impl Into<String>, store: &'a dyn Fn() -> Option<&'a dyn ToolStore>) -> Self {
        ToolCtx { cwd: cwd.into(), project_dir: project_dir.into(), session: session.into(), store, reply_limit: None }
    }
}
