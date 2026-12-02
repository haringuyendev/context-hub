//! Features of a whole index: clusters of the code graph for any language, and every record on the feature of its file.
//! No feature pattern is configured in any fixture.
mod common;

use common::{commit_all, copy_dir, fixtures, init_repo};
use ctxhub_core::format::IndexJson;
use ctxhub_index::build::{build_index, BuildOptions};
use std::path::Path;

fn index_of(fixture: &str) -> (tempfile::TempDir, IndexJson) {
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&fixtures().join(fixture), dir.path());
    init_repo(dir.path(), "main");
    commit_all(dir.path(), "chore: import");
    let index = build(dir.path());
    (dir, index)
}

fn build(root: &Path) -> IndexJson {
    common::clear_workdir();
    build_index(&BuildOptions {
        repo: root.to_path_buf(),
        full: true,
        graph_json: None,
    })
    .unwrap()
}

fn codes(index: &IndexJson) -> Vec<&str> {
    index.features.iter().map(|f| f.code.as_str()).collect()
}

#[test]
fn his_server_files_named_by_one_code_form_that_feature_and_every_record_carries_it() {
    let (_dir, index) = index_of("mini-his");
    // a controller alone is still the feature its file name codes
    assert_eq!(codes(&index), ["IAMF40030", "M02F00720"], "{:?}", index.features);
    let f = &index.features[1];
    assert_eq!(f.module, "m02");
    // the name comes from the catalog table row whose cell is the code
    assert_eq!(f.name.as_deref(), Some("Chỉ định thuốc, dịch truyền, y lệnh"));
    for file in [
        "HIS.API/Controllers/M02/M02F00720Controller.cs",
        "HIS.Server/Service/M02/M02F00720Service.cs",
        "HIS.Server/Features/Command/M02/M02F00720Commands.cs",
    ] {
        assert!(f.files.iter().any(|x| x == file), "{file} not in {:?}", f.files);
    }
    let in_feature = |file: &str| f.files.iter().any(|x| x == file);
    for e in &index.endpoints {
        let want = if in_feature(&e.loc.file) { "M02F00720" } else { "IAMF40030" };
        assert_eq!(e.feature, want, "{e:?}");
    }
    assert!(index.endpoints.iter().any(|e| e.feature == "M02F00720"));
    for h in &index.handlers {
        assert_eq!(in_feature(&h.loc.file), h.feature == "M02F00720", "{h:?}");
    }
    for s in &index.services {
        assert_eq!(in_feature(&s.loc.file), s.feature.as_deref() == Some("M02F00720"), "{s:?}");
    }
    for s in &index.symbols {
        assert_eq!(in_feature(&s.loc.file), s.feature.as_deref() == Some("M02F00720"), "{s:?}");
    }
    assert!(index.commits.iter().all(|c| c.features.contains(&"M02F00720".to_string())), "{:?}", index.commits);
    // the test of M02 sits in no code folder of its own: it joins the feature its folder is named by
    assert!(f.files.iter().any(|x| x == "HIS.Tests/M02/PrescriptionTests.cs"), "{:?}", f.files);
    // the spec names the code: its chunks carry the feature
    assert!(index
        .docs
        .iter()
        .any(|d| d.file == "docs/specs/M02F00720-spec.md" && d.features == ["M02F00720"]));
}

#[test]
fn a_typescript_repo_gets_features_named_by_its_files_and_folders() {
    let (_dir, index) = index_of("mini-ts");
    assert!(codes(&index).contains(&"orders"), "{:?}", index.features);
    let orders = index.features.iter().find(|f| f.code == "orders").unwrap();
    assert!(orders.files.iter().any(|f| f == "src/nest/orders.controller.ts"));
    assert!(index
        .endpoints
        .iter()
        .filter(|e| orders.files.contains(&e.loc.file))
        .all(|e| e.feature == "orders"));
}

#[test]
fn python_java_and_rust_repos_get_features_from_the_same_graph() {
    for (fixture, code) in [
        ("langs/python-django", "items"),
        ("langs/java-spring", "shop"),
    ] {
        let (_dir, index) = index_of(fixture);
        assert_eq!(codes(&index), [code], "{fixture}: {:?}", index.features);
        assert!(index.symbols.iter().all(|s| s.feature.as_deref() == Some(code)), "{fixture}");
    }
    let (_dir, index) = index_of("langs/rust-axum");
    assert_eq!(index.features.len(), 1, "{:?}", index.features);
}

#[test]
fn indexing_the_same_repo_twice_gives_the_same_features() {
    for fixture in ["mini-his", "mini-ts", "langs/python-django"] {
        let (dir, first) = index_of(fixture);
        let again = build(dir.path());
        assert_eq!(first.features, again.features, "{fixture}");
        let of = |i: &IndexJson| i.symbols.iter().map(|s| (s.id.clone(), s.feature.clone())).collect::<Vec<_>>();
        assert_eq!(of(&first), of(&again), "{fixture}");
    }
}
