//! Port of tests/engine-config.test.ts (the loadConfig case; walk and feature cases belong to the index crate)
use ctxhub_core::config::{
    config_dir, load_client_config, load_client_config_with, load_repo_config, Conventions,
};
use std::fs;
use std::path::Path;

/// The TS tests reset `CTXHUB_WORKDIR` per case; here no test sets it, so unsetting pins `<root>/.ctxhub`.
fn pin_workdir() {
    std::env::remove_var("CTXHUB_WORKDIR");
}

fn write_repo_json(root: &Path, body: &str) {
    fs::create_dir_all(root.join(".ctxhub")).unwrap();
    fs::write(root.join(".ctxhub/repo.json"), body).unwrap();
}

#[test]
fn load_config_without_a_file_returns_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = load_repo_config(dir.path()).unwrap();
    assert_eq!(cfg.conventions, Conventions::Generic);
    assert_eq!(cfg.default_branch, "main");
    assert_eq!(cfg.feature_regex, "");
    assert_eq!(
        cfg.exclude,
        [
            ".env*",
            "*.pem",
            "*.key",
            "appsettings.*.json",
            "Deploy/Data/**",
            "bin/**",
            "obj/**",
            ".gitnexus/**",
            ".git/**",
            "node_modules/**",
            "dist/**",
            "build/**",
            ".next/**",
            "coverage/**"
        ]
    );
    assert_eq!(cfg.server_url, None);
}

#[test]
fn ctxhub_json_overrides_defaults_and_conventions_pick_the_exclude_list() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("ctxhub.json"),
        r#"{"repo":"his","conventions":"folder","server_url":"http://h"}"#,
    )
    .unwrap();
    let cfg = load_repo_config(dir.path()).unwrap();
    assert_eq!(
        (cfg.repo.as_str(), cfg.server_url.as_deref()),
        ("his", Some("http://h"))
    );
    assert_eq!(cfg.conventions, Conventions::Folder);
    assert!(
        cfg.exclude.contains(&".ctxhub/**".to_string())
            && cfg.exclude.contains(&"dist/**".to_string())
    );
}

#[test]
fn ctxhub_json_is_strict() {
    let dir = tempfile::tempdir().unwrap();
    for bad in [
        "{",
        "[]",
        r#"{"repo":""}"#,
        r#"{"conventions":"x"}"#,
        r#"{"exclude":[1]}"#,
    ] {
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
    assert_eq!(
        (c.server.as_str(), c.token.as_str()),
        ("http://127.0.0.1:3000", "tok123")
    );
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
    fs::write(
        dir.path().join("config.json"),
        r#"{"server_url":"http://h"}"#,
    )
    .unwrap();
    fs::write(dir.path().join("token"), "filetok\n").unwrap();
    let env = |k: &str| (k == "CTXHUB_TOKEN").then(|| "  envtok \n".to_string());
    assert_eq!(
        load_client_config_with(dir.path(), &env).unwrap().token,
        "envtok"
    );
    let blank = |k: &str| (k == "CTXHUB_TOKEN").then(|| "   ".to_string());
    assert_eq!(
        load_client_config_with(dir.path(), &blank).unwrap().token,
        "filetok"
    );
    let sandbox = |k: &str| (k == "CTXHUB_SANDBOX").then(|| "0".to_string());
    assert_eq!(
        load_client_config_with(dir.path(), &sandbox)
            .unwrap()
            .sandbox,
        Some(false)
    );
}

#[test]
fn default_feature_regex_compiles_and_matches_whole_codes_only() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("ctxhub.json"),
        r#"{"conventions":"his-server"}"#,
    )
    .unwrap();
    let re = load_repo_config(dir.path())
        .unwrap()
        .feature_regex_compiled()
        .unwrap();
    assert!(re.is_match("fix(M02F00720): x").unwrap());
    assert!(!re.is_match("XM02F007201").unwrap());
    assert!(!re.is_match("m02f00720").unwrap());
    fs::write(dir.path().join("ctxhub.json"), r#"{"feature_regex":"("}"#).unwrap();
    assert!(load_repo_config(dir.path())
        .unwrap()
        .feature_regex_compiled()
        .is_err());
}

// Port of the loadConfig cases of tests/engine-generic.test.ts

#[test]
fn repo_json_supplies_the_config_when_ctxhub_json_is_absent() {
    pin_workdir();
    let root = tempfile::tempdir().unwrap();
    write_repo_json(
        root.path(),
        r#"{"project":"example","repo":"mini-web","conventions":"generic","default_branch":"main"}"#,
    );
    let cfg = load_repo_config(root.path()).unwrap();
    assert_eq!(cfg.conventions, Conventions::Generic);
    assert_eq!(cfg.project, "example");
    assert!(cfg.exclude.contains(&"dist/**".to_string()));
}

#[test]
fn repo_json_supplies_server_url() {
    pin_workdir();
    let root = tempfile::tempdir().unwrap();
    write_repo_json(root.path(), r#"{"server_url":"http://hub.example:8080"}"#);
    assert_eq!(
        load_repo_config(root.path()).unwrap().server_url.as_deref(),
        Some("http://hub.example:8080")
    );
    fs::write(
        root.path().join("ctxhub.json"),
        r#"{"server_url":"http://own.example"}"#,
    )
    .unwrap();
    assert_eq!(
        load_repo_config(root.path()).unwrap().server_url.as_deref(),
        Some("http://own.example")
    );
}

#[test]
fn ctxhub_json_wins_over_repo_json() {
    pin_workdir();
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("ctxhub.json"),
        r#"{"project":"mine","conventions":"his-server"}"#,
    )
    .unwrap();
    write_repo_json(
        root.path(),
        r#"{"project":"theirs","repo":"from-cache","conventions":"generic"}"#,
    );
    let cfg = load_repo_config(root.path()).unwrap();
    assert_eq!(cfg.project, "mine");
    assert_eq!(cfg.conventions, Conventions::HisServer);
    assert_eq!(cfg.repo, "from-cache");
}

#[test]
fn malformed_repo_json_is_ignored() {
    pin_workdir();
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join(".ctxhub")).unwrap();
    fs::write(root.path().join(".ctxhub/repo.json"), "{ not json").unwrap();
    assert_eq!(
        load_repo_config(root.path()).unwrap().conventions,
        Conventions::Generic
    );
    write_repo_json(root.path(), r#"{"conventions":"rails","project":3}"#);
    assert_eq!(
        load_repo_config(root.path()).unwrap().conventions,
        Conventions::Generic
    );
}

#[test]
fn unsupported_conventions_still_throws() {
    pin_workdir();
    let root = tempfile::tempdir().unwrap();
    fs::write(
        root.path().join("ctxhub.json"),
        r#"{"conventions":"rails"}"#,
    )
    .unwrap();
    let err = load_repo_config(root.path()).unwrap_err().to_string();
    assert!(err.contains(r#"unsupported conventions "rails""#), "{err}");
}

#[test]
fn a_repo_without_config_is_generic() {
    pin_workdir();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("shop-api");
    fs::create_dir_all(&root).unwrap();
    assert_eq!(
        load_repo_config(&root).unwrap().conventions,
        Conventions::Generic
    );
}

#[test]
fn a_repo_named_his_server_without_config_is_generic() {
    pin_workdir();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("his-server");
    fs::create_dir_all(&root).unwrap();
    assert_eq!(
        load_repo_config(&root).unwrap().conventions,
        Conventions::Generic
    );
}

#[test]
fn a_his_layout_without_config_is_generic() {
    pin_workdir();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("hospital");
    fs::create_dir_all(root.join("HIS.API")).unwrap();
    fs::create_dir_all(root.join("HIS.Server")).unwrap();
    assert_eq!(
        load_repo_config(&root).unwrap().conventions,
        Conventions::Generic
    );
}

#[test]
fn a_declared_convention_wins() {
    pin_workdir();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("his-server");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("ctxhub.json"), r#"{"conventions":"generic"}"#).unwrap();
    assert_eq!(
        load_repo_config(&root).unwrap().conventions,
        Conventions::Generic
    );
}

#[test]
fn empty_feature_regex_finds_no_codes() {
    use ctxhub_core::config::HIS_SERVER_FEATURE_REGEX;
    use ctxhub_core::features::codes_in;
    assert!(codes_in("M02F00720 abc", &[""]).is_empty());
    assert_eq!(
        codes_in("x M02F00720 y", &[HIS_SERVER_FEATURE_REGEX]),
        vec!["M02F00720"]
    );
}

#[test]
fn codes_in_skips_bad_patterns_and_keeps_first_appearance_order() {
    use ctxhub_core::config::HIS_SERVER_FEATURE_REGEX;
    use ctxhub_core::features::codes_in;
    assert_eq!(
        codes_in(
            "B01F00002 then M02F00720 and B01F00002 TCK-12",
            &["(", "", HIS_SERVER_FEATURE_REGEX, r"TCK-[0-9]+"]
        ),
        vec!["B01F00002", "M02F00720", "TCK-12"]
    );
}

#[test]
fn codes_in_skips_empty_matches() {
    use ctxhub_core::features::codes_in;
    let codes = codes_in("ab M02F00720", &["[A-Z]*"]);
    assert!(!codes.iter().any(String::is_empty), "{codes:?}");
    assert_eq!(codes, vec!["M", "F"]);
}

#[test]
fn default_feature_regex_is_only_for_his_server() {
    use ctxhub_core::config::{default_feature_regex, HIS_SERVER_FEATURE_REGEX};
    assert_eq!(
        default_feature_regex(Conventions::HisServer),
        HIS_SERVER_FEATURE_REGEX
    );
    assert_eq!(default_feature_regex(Conventions::Generic), "");
    assert_eq!(default_feature_regex(Conventions::Folder), "");
}

#[test]
fn generic_repo_defaults_to_no_feature_regex() {
    pin_workdir();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("shop-api");
    fs::create_dir_all(&root).unwrap();
    let cfg = load_repo_config(&root).unwrap();
    assert_eq!(cfg.conventions, Conventions::Generic);
    assert_eq!(cfg.feature_regex, "");
}

#[test]
fn his_server_declared_without_regex_gets_the_his_server_regex() {
    use ctxhub_core::config::HIS_SERVER_FEATURE_REGEX;
    pin_workdir();
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join("ctxhub.json"),
        r#"{"conventions":"his-server"}"#,
    )
    .unwrap();
    let cfg = load_repo_config(tmp.path()).unwrap();
    assert_eq!(cfg.feature_regex, HIS_SERVER_FEATURE_REGEX);
}

#[test]
fn ctxhub_json_empty_feature_regex_turns_codes_off() {
    pin_workdir();
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join("ctxhub.json"),
        r#"{"conventions":"his-server","feature_regex":""}"#,
    )
    .unwrap();
    let cfg = load_repo_config(tmp.path()).unwrap();
    assert_eq!(cfg.conventions, Conventions::HisServer);
    assert_eq!(cfg.feature_regex, "");
}

#[test]
fn ctxhub_json_other_empty_strings_stay_rejected() {
    pin_workdir();
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("ctxhub.json"), r#"{"project":""}"#).unwrap();
    assert!(load_repo_config(tmp.path()).is_err());
}

#[test]
fn feature_of_path_without_regex_is_empty() {
    use ctxhub_core::features::{feature_of_path, PathFeature};
    pin_workdir();
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = load_repo_config(tmp.path()).unwrap();
    cfg.feature_regex = String::new();
    assert_eq!(
        feature_of_path("HIS.Server/M02/M02F00720Service.cs", &cfg),
        PathFeature::default()
    );
}