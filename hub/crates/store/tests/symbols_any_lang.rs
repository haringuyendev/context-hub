//! Task 4: `symbol` and `impact` work on a generic repo and say why a name is missing from an index without signatures.
mod common;

use common::{copy_dir, fixtures, index_dir, ingest, store_with_projects};
use ctxhub_core::format::IndexJson;
use ctxhub_store::queries::common::Empty;
use ctxhub_store::queries::symbols::{get_symbol, impact, ImpactResult, SymbolResult};

/// The rust fixture, indexed with the generic convention written explicitly (the default is not relied on).
fn generic_rust(repo: &str) -> IndexJson {
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&fixtures().join("langs/rust"), dir.path());
    std::fs::write(
        dir.path().join("ctxhub.json"),
        r#"{"conventions":"generic"}"#,
    )
    .unwrap();
    let mut idx = index_dir(dir.path());
    idx.repo = repo.into();
    idx.branch = "main".into();
    idx
}

/// An index from before `symbols` carried signatures: only the graph symbols are left.
fn old(mut idx: IndexJson) -> IndexJson {
    idx.symbols.clear();
    idx
}

fn empty_of_symbol(r: &SymbolResult) -> &Empty {
    match r {
        SymbolResult::Empty(e) => e,
        other => panic!("expected Empty, got {other:?}"),
    }
}

fn empty_of_impact(r: &ImpactResult) -> &Empty {
    match r {
        ImpactResult::Empty(e) => e,
        other => panic!("expected Empty, got {other:?}"),
    }
}

fn reason_of_symbol(r: &SymbolResult) -> &str {
    &empty_of_symbol(r).reason
}

fn reason_of_impact(r: &ImpactResult) -> &str {
    &empty_of_impact(r).reason
}

fn assert_reindex_hint(e: &Empty) {
    let hint = e.hint.as_deref().expect("a hint on an old index");
    assert!(hint.contains("ctxhub index run"), "{hint}");
}

#[test]
fn symbol_and_impact_find_a_function_of_a_generic_repo() {
    let idx = generic_rust("gen");
    assert!(
        idx.graph
            .as_ref()
            .unwrap()
            .edges
            .iter()
            .any(|e| e.kind == "calls"),
        "the fixture has a calls edge"
    );
    let s = store_with_projects(&[(1, "p")]);
    ingest(&s, 1, &idx);
    // `run` calls `helper`.
    let SymbolResult::One(run) = s.read(|c| get_symbol(c, "p", "run", None)).unwrap() else {
        panic!("run should resolve to one symbol");
    };
    assert!(run.callees.iter().any(|x| x.name == "helper"), "{run:?}");
    let SymbolResult::One(helper) = s.read(|c| get_symbol(c, "p", "helper", None)).unwrap() else {
        panic!("helper should resolve to one symbol");
    };
    assert!(helper.callers.iter().any(|x| x.name == "run"), "{helper:?}");
    let ImpactResult::Found(a) = s.read(|c| impact(c, "p", "helper", None, 2)).unwrap() else {
        panic!("impact of helper should be found");
    };
    assert!(a
        .levels
        .iter()
        .any(|l| l.symbols.iter().any(|x| x.name == "run")));
}

#[test]
fn an_old_index_without_signatures_says_so() {
    let idx = old(generic_rust("gen"));
    let s = store_with_projects(&[(1, "p")]);
    ingest(&s, 1, &idx);
    let r = s.read(|c| get_symbol(c, "p", "helper", None)).unwrap();
    assert_eq!(reason_of_symbol(&r), "index_without_signatures");
    assert_reindex_hint(empty_of_symbol(&r));
    let r = s.read(|c| impact(c, "p", "helper", None, 2)).unwrap();
    assert_eq!(reason_of_impact(&r), "index_without_signatures");
    assert_reindex_hint(empty_of_impact(&r));
}

#[test]
fn a_name_that_exists_nowhere_is_still_symbol_not_found() {
    let idx = old(generic_rust("gen"));
    let s = store_with_projects(&[(1, "p")]);
    ingest(&s, 1, &idx);
    let r = s.read(|c| get_symbol(c, "p", "no_such_fn", None)).unwrap();
    assert_eq!(reason_of_symbol(&r), "symbol_not_found");
    assert!(empty_of_symbol(&r).hint.is_none());
    let r = s.read(|c| impact(c, "p", "no_such_fn", None, 2)).unwrap();
    assert_eq!(reason_of_impact(&r), "symbol_not_found");
    assert!(empty_of_impact(&r).hint.is_none());
}

#[test]
fn mixed_old_and_new_repos_find_the_new_one() {
    let s = store_with_projects(&[(1, "p")]);
    ingest(&s, 1, &old(generic_rust("repo-a")));
    ingest(&s, 1, &generic_rust("repo-b"));
    let SymbolResult::One(a) = s.read(|c| get_symbol(c, "p", "run", None)).unwrap() else {
        panic!("run should resolve to the signed symbol");
    };
    assert_eq!(a.symbol.source.repo.as_deref(), Some("repo-b"));
}
