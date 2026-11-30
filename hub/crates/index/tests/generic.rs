//! Port of tests/engine-generic.test.ts, plus the walk and feature cases of tests/engine-config.test.ts.
mod common;

use common::{commit_all, copy_dir, fixture_repo, fixtures, git};
use ctxhub_core::config::{load_repo_config, CtxhubConfig};
use ctxhub_index::build::{build_index, BuildOptions};
use ctxhub_index::features::{extract_feature_codes, feature_of_path, module_of, PathFeature};
use ctxhub_index::walk::walk;
use std::path::Path;

fn opts(dir: &Path) -> BuildOptions {
    common::clear_workdir();
    BuildOptions {
        repo: dir.to_path_buf(),
        full: false,
        graph_json: None,
    }
}

fn write_repo_json(root: &Path, body: &str) {
    std::fs::create_dir_all(root.join(".ctxhub")).unwrap();
    std::fs::write(root.join(".ctxhub/repo.json"), body).unwrap();
}

fn mini_his() -> (std::path::PathBuf, CtxhubConfig) {
    common::clear_workdir();
    let root = fixtures().join("mini-his");
    let cfg = load_repo_config(&root).unwrap();
    (root, cfg)
}

#[test]
fn generic_index_lists_files_commits_and_md_chunks() {
    let root = fixture_repo("mini-web");
    write_repo_json(root.path(), r#"{"conventions":"generic"}"#);
    let index = build_index(&opts(root.path())).unwrap();
    assert_eq!(index.conventions, "generic");
    let mut expected: Vec<String> = [
        "README.md",
        "docs/guide.md",
        "src/app.ts",
        "src/cart/total.test.ts",
        "src/cart/total.ts",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    expected.sort();
    assert_eq!(index.files, expected);
    // symbols are listed for every convention; mini-web has 3, each with a signature
    assert_eq!(index.symbols.len(), 3);
    assert!(index.symbols.iter().all(|s| !s.signature.is_empty()));
    assert!(index.docs.len() >= 2);
    assert!(index.docs.iter().any(|d| d.file == "docs/guide.md"));
    assert!(!index.commits.is_empty());
}

#[test]
fn generic_skips_excluded_dirs() {
    let root = tempfile::tempdir().unwrap();
    copy_dir(&fixtures().join("mini-web"), root.path());
    std::fs::write(
        root.path().join("ctxhub.json"),
        r#"{"conventions":"generic"}"#,
    )
    .unwrap();
    common::init_repo(root.path(), "main");
    commit_all(root.path(), "chore: import");
    std::fs::create_dir(root.path().join("dist")).unwrap();
    std::fs::write(root.path().join("dist/out.js"), "console.log(1);\n").unwrap();
    git(root.path(), &["add", "-A"]);
    git(root.path(), &["commit", "-q", "-m", "build output"]);
    let index = build_index(&opts(root.path())).unwrap();
    assert!(!index.files.contains(&"dist/out.js".to_string()));
    assert!(index.files.contains(&"src/app.ts".to_string()));
}

#[test]
fn his_server_index_also_lists_files() {
    let root = fixture_repo("mini-his");
    let index = build_index(&opts(root.path())).unwrap();
    assert!(index
        .files
        .contains(&"HIS.Server/Service/M02/M02F00720Service.cs".to_string()));
    let mut sorted = index.files.clone();
    sorted.sort();
    assert_eq!(index.files, sorted);
}

#[test]
fn walk_skips_env_and_returns_both_controllers_sorted_posix_paths() {
    let (root, cfg) = mini_his();
    let files = walk(&root, &cfg, false).unwrap();
    assert!(!files.contains(&".env".to_string()));
    assert!(files.contains(&"HIS.API/Controllers/M02/M02F00720Controller.cs".to_string()));
    assert!(files.contains(&"HIS.API/Controllers/IAM/IAMF40030Controller.cs".to_string()));
    assert!(files.contains(&"REPORT/R04R90001.repx".to_string()));
    let mut sorted = files.clone();
    sorted.sort();
    assert_eq!(files, sorted);
}

#[test]
fn walk_honours_double_star_and_star_excludes() {
    let (root, mut cfg) = mini_his();
    cfg.exclude = vec!["HIS.API/**".into(), "*.sql".into()];
    let files = walk(&root, &cfg, false).unwrap();
    assert!(!files.iter().any(|f| f.starts_with("HIS.API/")));
    assert!(!files.iter().any(|f| f.ends_with(".sql")));
    assert!(files.contains(&"HIS.Server/Service/M02/M02F00720Service.cs".to_string()));
}

#[test]
fn extract_feature_codes_is_case_sensitive_unique_ordered() {
    let (_, cfg) = mini_his();
    let codes = |t: &str| extract_feature_codes(t, &cfg);
    assert_eq!(codes("fix(M02F30000): ... m02f00720"), vec!["M02F30000"]);
    assert_eq!(
        codes("20260724_M02F40010_LaborChart.sql"),
        vec!["M02F40010"]
    );
    assert_eq!(
        codes("IAMF40030 and DWHF00000"),
        vec!["IAMF40030", "DWHF00000"]
    );
    assert_eq!(
        codes("M02F00720 IAMF40030 M02F00720"),
        vec!["M02F00720", "IAMF40030"]
    );
}

#[test]
fn module_of_and_feature_of_path() {
    let (_, cfg) = mini_his();
    assert_eq!(module_of("M02F00720"), "M02");
    assert_eq!(
        feature_of_path("HIS.API/Controllers/M02/M02F00720Controller.cs", &cfg),
        PathFeature {
            feature: Some("M02F00720".into()),
            module: Some("M02".into())
        }
    );
    assert_eq!(
        feature_of_path("HIS.Server/Service/M02/AdmissionWarningService.cs", &cfg),
        PathFeature {
            feature: None,
            module: Some("M02".into())
        }
    );
}
