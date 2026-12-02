//! Task 3: the top-level `symbols` list carries signatures for every convention, not only his-server.
mod common;

use common::{clear_workdir, fixture_repo};
use ctxhub_core::config::workdir_of;
use ctxhub_core::format::IndexJson;
use ctxhub_index::build::{build_with_cache, BuildOptions, ENGINE_VERSION};
use ctxhub_index::cache::ParseCache;
use std::path::Path;

fn build(dir: &Path) -> IndexJson {
    clear_workdir();
    let cache = ParseCache::open(&workdir_of(dir), ENGINE_VERSION, false).unwrap();
    build_with_cache(
        &BuildOptions {
            repo: dir.to_path_buf(),
            full: false,
            graph_json: None,
        },
        &cache,
    )
    .unwrap()
    .0
}

/// The fixture copied to a temp git repo, with the convention written explicitly (the default is not relied on).
fn repo_with(fixture: &str, conventions: &str) -> tempfile::TempDir {
    let repo = fixture_repo(fixture);
    std::fs::write(
        repo.path().join("ctxhub.json"),
        format!(r#"{{"conventions":"{conventions}"}}"#),
    )
    .unwrap();
    repo
}

#[test]
fn every_language_fixture_lists_symbols_with_signatures() {
    for lang in [
        "rust",
        "typescript",
        "tsx",
        "javascript",
        "python",
        "java",
        "go",
        "kotlin",
        "php",
        "ruby",
        "c",
        "cpp",
        "swift",
        "scala",
        "bash",
        "csharp",
    ] {
        let repo = repo_with(&format!("langs/{lang}"), "generic");
        let idx = build(repo.path());
        assert!(!idx.symbols.is_empty(), "{lang}: no symbols");
        assert!(
            idx.symbols.iter().all(|s| !s.signature.is_empty()),
            "{lang}: symbol without signature"
        );
    }
}

#[test]
fn a_generic_repo_symbol_matches_its_graph_symbol() {
    let repo = repo_with("langs/rust", "generic");
    let idx = build(repo.path());
    let graph = idx.graph.as_ref().expect("a graph");
    assert!(!idx.symbols.is_empty());
    for s in &idx.symbols {
        let g = graph
            .symbols
            .iter()
            .find(|g| g.id == s.id)
            .unwrap_or_else(|| panic!("{} missing from graph.symbols", s.id));
        assert_eq!(g.file, s.loc.file, "{}", s.id);
        assert_eq!(g.line, s.loc.line, "{}", s.id);
    }
}

#[test]
fn mini_his_counts_are_unchanged() {
    let repo = repo_with("mini-his", "his-server");
    let idx = build(repo.path());
    let calls_edges = idx
        .graph
        .as_ref()
        .unwrap()
        .edges
        .iter()
        .filter(|e| e.kind == "calls")
        .count();
    // symbols, calls, endpoints, handlers, entities, features, graph `calls` edges
    let got = (
        idx.symbols.len(),
        idx.calls.len(),
        idx.endpoints.len(),
        idx.handlers.len(),
        idx.entities.len(),
        idx.features.len(),
        calls_edges,
    );
    // one feature: M02F00720; the lone IAM controller links to nothing and forms none (it had a regex code before)
    assert_eq!(got, (29, 4, 3, 2, 1, 1, 8));
}
