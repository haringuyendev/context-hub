//! Language-agnostic collection: the file list and every markdown file as search chunks. Port of engine/generic.ts.

use crate::docs::chunk_markdown;
use crate::walk::compile_exclude;
use ctxhub_core::config::CtxhubConfig;
use ctxhub_core::format::DocChunk;
use std::collections::BTreeSet;
use std::path::Path;

/// Committed files that still exist and are not excluded, sorted ascending.
/// A file deleted in the work tree, or a submodule, is not a file and is left out.
pub fn list_tracked(root: &Path, cfg: &CtxhubConfig, tracked: &BTreeSet<String>) -> Vec<String> {
    let excluded = compile_exclude(&cfg.exclude);
    tracked
        .iter()
        .filter(|f| !excluded(f) && root.join(f).is_file())
        .cloned()
        .collect()
}

pub fn collect_generic(
    root: &Path,
    cfg: &CtxhubConfig,
    tracked: &BTreeSet<String>,
) -> (Vec<String>, Vec<DocChunk>) {
    let files = list_tracked(root, cfg, tracked);
    let docs = files
        .iter()
        .filter(|f| f.ends_with(".md"))
        .flat_map(|f| {
            chunk_markdown(
                f,
                &String::from_utf8_lossy(&std::fs::read(root.join(f)).unwrap_or_default()),
                cfg,
            )
        })
        .collect();
    (files, docs)
}
