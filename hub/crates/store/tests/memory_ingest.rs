//! Port of tests/server-memory-ingest.test.ts: file nodes and name/path lookup through node_trigram. The search function itself
//! (and the "FTS special characters" case) is Task 13.
mod common;

use common::{copy_dir, count, fixtures, git, index_dir, ingest, init_repo, store_with_projects};
use ctxhub_core::format::IndexJson;
use ctxhub_store::Store;
use std::sync::OnceLock;

struct Fixtures {
    his: IndexJson,
    web: IndexJson,
    /// Same repo, next commit: src/cart/total.test.ts removed.
    web2: IndexJson,
}

fn fx() -> &'static Fixtures {
    static F: OnceLock<Fixtures> = OnceLock::new();
    F.get_or_init(|| {
        std::env::remove_var("CTXHUB_WORKDIR");
        let his_dir = tempfile::tempdir().unwrap();
        copy_dir(&fixtures().join("mini-his"), his_dir.path());
        init_repo(
            his_dir.path(),
            "his-server",
            "feat(M02F00720): kê đơn",
            None,
        );
        let his = index_dir(his_dir.path());

        let web_dir = tempfile::tempdir().unwrap();
        copy_dir(&fixtures().join("mini-web"), web_dir.path());
        std::fs::write(
            web_dir.path().join("ctxhub.json"),
            r#"{"conventions":"generic"}"#,
        )
        .unwrap();
        init_repo(
            web_dir.path(),
            "mini-web",
            "chore: import",
            Some("ctxhub.json"),
        ); // config stays untracked: the file list is the fixture's 5
        let web = index_dir(web_dir.path());
        std::fs::remove_file(web_dir.path().join("src/cart/total.test.ts")).unwrap();
        git(web_dir.path(), &["commit", "-q", "-am", "chore: drop test"]);
        let web2 = index_dir(web_dir.path());
        Fixtures { his, web, web2 }
    })
}

fn store() -> Store {
    store_with_projects(&[(1, "p")])
}

fn files(s: &Store) -> i64 {
    count(s, "SELECT count(*) FROM node WHERE kind = 'file'")
}

#[test]
fn ingests_a_generic_index() {
    let s = store();
    let web = &fx().web;
    assert_eq!(web.conventions, "generic");
    ingest(&s, 1, web);
    assert_eq!(files(&s), 5);
}

#[test]
fn old_index_without_files_still_ingests() {
    let s = store();
    let mut old = fx().his.clone();
    old.files.clear();
    ingest(&s, 1, &old);
    // The file nodes now come from the graph's file list only.
    assert_eq!(files(&s) as usize, old.graph.as_ref().unwrap().files.len());
    let mut bare = old.clone();
    bare.graph = None;
    let s2 = store();
    ingest(&s2, 1, &bare);
    assert_eq!(files(&s2), 0);
}

#[test]
fn a_symbol_is_found_by_part_of_its_name() {
    let s = store();
    ingest(&s, 1, &fx().his);
    let found = common::strings(&s, "SELECT n.name FROM node_trigram t JOIN node n ON n.id = t.rowid WHERE node_trigram MATCH 'f00720serv' AND n.kind = 'symbol'");
    assert!(
        found.iter().any(|n| n.contains("M02F00720Service")),
        "{found:?}"
    );
}

#[test]
fn a_file_is_found_by_part_of_its_path() {
    let s = store();
    let web = &fx().web;
    ingest(&s, 1, web);
    let found = common::strings(&s, "SELECT n.file || '@' || n.rsk FROM node_trigram t JOIN node n ON n.id = t.rowid WHERE node_trigram MATCH '\"cart/tot\"' AND n.kind = 'file'");
    assert!(
        found.contains(&format!("src/cart/total.ts@1|{}|main", web.repo)),
        "{found:?}"
    );
    assert_eq!(web.branch, "main");
}

#[test]
fn replacing_an_index_replaces_its_files_and_paths() {
    let s = store();
    let f = fx();
    ingest(&s, 1, &f.web);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node WHERE kind = 'file' AND key = 'src/cart/total.test.ts'"
        ),
        1
    );
    ingest(&s, 1, &f.web2);
    assert_eq!(files(&s), 4);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node WHERE key = 'src/cart/total.test.ts'"
        ),
        0
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node_trigram WHERE node_trigram MATCH '\"total.test\"'"
        ),
        0
    );
}
