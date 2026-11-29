//! The local tools the bridge serves (plugin/core/tools/*.ts, local-tools.ts's `ToolCtx`): hub_exec, hub_batch, hub_index, hub_fetch,
//! hub_find_output, hub_resume, hub_stats, hub_doctor, hub_purge. Task 24 ported hub_exec and hub_batch; Task 25 the rest.
pub mod batch;
pub mod exec;
pub mod fetch;
pub mod find;
pub mod index;
pub mod ops;
pub mod result;
pub mod resume;

pub use result::{fail, ok, ToolResult};

use crate::output_store::{
    FindOpts, FindResult, NamedRow, Purge, Put, PutResult, Stats, Store, UsageRow,
};
use anyhow::{anyhow, Result};
use serde_json::Value;
use std::path::PathBuf;

/// The `hub` tool called from a local tool: the parsed result, None when unreachable, or `{"error": ...}`.
pub type HubCall<'a> = dyn Fn(&Value) -> Option<Value> + Send + Sync + 'a;

/// The reply limit of every local tool.
pub const REPLY_LIMIT: usize = 4096;

/// What the tools use of the output store; the real `Store` implements it, a test may wrap one to make a call fail.
pub trait ToolStore {
    fn put(&self, o: &Put) -> Result<PutResult>;
    fn search(&self, q: &str, opts: &FindOpts) -> Result<FindResult>;
    fn record_usage(&self, session: &str, tool: &str, served: i64, source: i64) -> Result<()>;
    // What hub_stats, hub_purge, hub_resume need. A test wrapper that only fakes put/search/record_usage does not have to carry them.
    fn usage_since(&self, _since_ms: i64, _session: Option<&str>) -> Result<Vec<UsageRow>> {
        Err(anyhow!("unsupported"))
    }
    fn stats(&self) -> Result<Stats> {
        Err(anyhow!("unsupported"))
    }
    fn purge(&self, _scope: Purge) -> Result<usize> {
        Err(anyhow!("unsupported"))
    }
    fn current_session(&self, _repo_root: &str) -> Result<Option<String>> {
        Err(anyhow!("unsupported"))
    }
    fn list_named(&self, _project: &str) -> Result<Vec<NamedRow>> {
        Err(anyhow!("unsupported"))
    }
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
    fn usage_since(&self, since_ms: i64, session: Option<&str>) -> Result<Vec<UsageRow>> {
        Store::usage_since(self, since_ms, session)
    }
    fn stats(&self) -> Result<Stats> {
        Store::stats(self)
    }
    fn purge(&self, scope: Purge) -> Result<usize> {
        Store::purge(self, scope)
    }
    fn current_session(&self, repo_root: &str) -> Result<Option<String>> {
        Store::current_session(self, repo_root)
    }
    fn list_named(&self, project: &str) -> Result<Vec<NamedRow>> {
        Store::list(self, project)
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
    /// The `hub` tool called from a local tool (hub_find_output): the parsed result, None when the hub is unreachable, or `{"error": ...}`.
    pub call_hub: Option<&'a HubCall<'a>>,
}

impl<'a> ToolCtx<'a> {
    pub fn new(
        cwd: impl Into<PathBuf>,
        project_dir: impl Into<PathBuf>,
        session: impl Into<String>,
        store: &'a dyn Fn() -> Option<&'a dyn ToolStore>,
    ) -> Self {
        ToolCtx {
            cwd: cwd.into(),
            project_dir: project_dir.into(),
            session: session.into(),
            store,
            reply_limit: None,
            call_hub: None,
        }
    }

    pub fn with_call_hub(mut self, call_hub: &'a HubCall<'a>) -> Self {
        self.call_hub = Some(call_hub);
        self
    }
}
