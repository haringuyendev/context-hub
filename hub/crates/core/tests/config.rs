//! Port of tests/engine-config.test.ts (the loadConfig case; walk and feature cases belong to the index crate)
use ctxhub_core::config::{config_dir, load_client_config, load_client_config_with, load_repo_config, Conventions};
use std::fs;

#[test]
fn load_config_without_a_file_returns_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = load_repo_config(dir.path()).unwrap();
    assert_eq!(cfg.conventions, Conventions::HisServer);
    assert_eq!(cfg.default_branch, "main");
    assert_eq!(cfg.feature_regex, "(?<![A-Za-z0-9])([A-Z][A-Z0-9]{1,2})F([0-9]{5})(?![0-9])");
    assert_eq!(
        cfg.exclude,
        [".env*", "*.pem", "*.key", "appsettings.*.json", "Deploy/Data/**", "bin/**", "obj/**", ".gitnexus/**", ".git/**", "node_modules/**"]
    );
    assert_eq!(cfg.server_url, None);
}

#[test]
fn ctxhub_json_overrides_defaults_and_conventions_pick_the_exclude_list() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("ctxhub.json"), r#"{"repo":"his","conventions":"folder","server_url":"http://h"}"#).unwrap();
    let cfg = load_repo_config(dir.path()).unwrap();
    assert_eq!((cfg.repo.as_str(), cfg.server_url.as_deref()), ("his", Some("http://h")));
    assert_eq!(cfg.conventions, Conventions::Folder);
    assert!(cfg.exclude.contains(&".ctxhub/**".to_string()) && cfg.exclude.contains(&"dist/**".to_string()));
}

#[test]
fn ctxhub_json_is_strict() {
    let dir = tempfile::tempdir().unwrap();
    for bad in ["{", "[]", r#"{"repo":""}"#, r#"{"conventions":"x"}"#, r#"{"exclude":[1]}"#] {
        fs::write(dir.path().join("ctxhub.json"), bad).unwrap();
        assert!(load_repo_config(dir.path()).is_err(), "{bad}");
    }
}

#[test]
fn client_config_reads_config_json_and_token() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("config.json"),
        r#"{"server_url":"http://127.0.0.1:3000","fetch_allow":["Example.com.","bad host","http://x",3]}"#,
    )
    .unwrap();
    fs::write(dir.path().join("token"), "tok123\n").unwrap();
    let c = load_client_config(dir.path()).unwrap();
    assert_eq!((c.server.as_str(), c.token.as_str()), ("http://127.0.0.1:3000", "tok123"));
    assert_eq!(c.fetch_allow, vec!["example.com".to_string()]);
    assert_eq!(c.sandbox, None);
    assert!(load_client_config(&dir.path().join("missing")).is_err());
}

#[test]
fn config_dir_follows_ctxhub_config_dir() {
    // only test in this binary touching the variable
    std::env::set_var("CTXHUB_CONFIG_DIR", "/tmp/ctxhub-cfg-x");
    assert_eq!(config_dir(), std::path::PathBuf::from("/tmp/ctxhub-cfg-x"));
}

#[test]
fn ctxhub_token_env_overrides_the_token_file_and_is_trimmed() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("config.json"), r#"{"server_url":"http://h"}"#).unwrap();
    fs::write(dir.path().join("token"), "filetok\n").unwrap();
    let env = |k: &str| (k == "CTXHUB_TOKEN").then(|| "  envtok \n".to_string());
    assert_eq!(load_client_config_with(dir.path(), &env).unwrap().token, "envtok");
    let blank = |k: &str| (k == "CTXHUB_TOKEN").then(|| "   ".to_string());
    assert_eq!(load_client_config_with(dir.path(), &blank).unwrap().token, "filetok");
    let sandbox = |k: &str| (k == "CTXHUB_SANDBOX").then(|| "0".to_string());
    assert_eq!(load_client_config_with(dir.path(), &sandbox).unwrap().sandbox, Some(false));
}

#[test]
fn default_feature_regex_compiles_and_matches_whole_codes_only() {
    let dir = tempfile::tempdir().unwrap();
    let re = load_repo_config(dir.path()).unwrap().feature_regex_compiled().unwrap();
    assert!(re.is_match("fix(M02F00720): x").unwrap());
    assert!(!re.is_match("XM02F007201").unwrap());
    assert!(!re.is_match("m02f00720").unwrap());
    fs::write(dir.path().join("ctxhub.json"), r#"{"feature_regex":"("}"#).unwrap();
    assert!(load_repo_config(dir.path()).unwrap().feature_regex_compiled().is_err());
}
