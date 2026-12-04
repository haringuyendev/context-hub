//! Port of tests/server-admin-init.test.ts
mod common;

use common::Cli;
use ctxhub_server::allow_run_tool::{
    allow_run_tool, claude_settings_path, legacy_preallowed_tools, preallowed_tools, Allowed,
    EXEC_TOOL, FIND_TOOL,
};
use ctxhub_server::local::{init, InitOptions};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const STALE_RUN_TOOL: &str = "mcp__plugin_medviet-context-hub_context-hub__hub_run"; // what a 0.3.0-era init may have left in settings
const FULL_PREFIX: &str = "mcp__plugin_context-hub_context-hub__";

fn read_json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn allow_of(p: &Path) -> Vec<String> {
    read_json(p)["permissions"]["allow"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect()
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

fn bak(p: &Path) -> PathBuf {
    PathBuf::from(format!("{}.bak-ctxhub", p.display()))
}

fn write_json(p: &Path, v: &Value) {
    std::fs::write(p, serde_json::to_string(v).unwrap()).unwrap();
}

/// The plugin's TS sources, while they exist: the names in them are what the Rust constants must equal.
fn plugin_source(file: &str) -> Option<String> {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../plugin/core")
            .join(file),
    )
    .ok()
}

#[test]
fn tool_names_equal_the_plugins_constants() {
    if let Some(policy) = plugin_source("sandbox-policy.ts") {
        assert!(policy.contains(&format!("EXEC_TOOL = \"{EXEC_TOOL}\"")));
        assert!(policy.contains(&format!("FIND_TOOL = \"{FIND_TOOL}\"")));
    }
    assert_eq!(EXEC_TOOL, format!("{FULL_PREFIX}hub_exec"));
    assert_eq!(FIND_TOOL, format!("{FULL_PREFIX}hub_find_output"));
}

#[test]
fn preallowed_tools_match_plugin_tool_names() {
    let pre = preallowed_tools();
    if let Some(local) = plugin_source("local-tools.ts") {
        for n in &pre {
            let name = n.strip_prefix(FULL_PREFIX).unwrap();
            assert!(
                local.contains(&format!("name: \"{name}\"")),
                "{name} is not a plugin tool"
            );
        }
    }
    let want: Vec<String> = [
        "hub_find_output",
        "hub_resume",
        "hub_stats",
        "hub_doctor",
        "hub_index",
    ]
    .iter()
    .map(|n| format!("{FULL_PREFIX}{n}"))
    .collect();
    assert_eq!(sorted(pre.clone()), sorted(want));
    for never in ["hub_exec", "hub_fetch", "hub_purge", "hub_batch"] {
        assert!(!pre.contains(&format!("{FULL_PREFIX}{never}")));
    }
    assert!(!pre.contains(&EXEC_TOOL.to_string()));
}

#[test]
fn init_pre_allows_exactly_the_five_tools() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("five.json");
    allow_run_tool(&p).unwrap();
    assert_eq!(sorted(allow_of(&p)), sorted(preallowed_tools()));
}

#[test]
fn adds_the_five_tools_only_once_and_keeps_other_keys() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("settings.json");
    write_json(
        &p,
        &json!({ "model": "x", "permissions": { "allow": ["Bash(git:*)"] } }),
    );
    assert_eq!(allow_run_tool(&p).unwrap(), Allowed::Added);
    assert_eq!(allow_run_tool(&p).unwrap(), Allowed::Present);
    let s = read_json(&p);
    assert_eq!(s["model"], "x");
    let mut want = vec!["Bash(git:*)".to_string()];
    want.extend(preallowed_tools());
    assert_eq!(allow_of(&p), want);
    assert!(!allow_of(&p).contains(&EXEC_TOOL.to_string()));
    assert!(bak(&p).exists());
    assert_eq!(
        read_json(&bak(&p))["permissions"]["allow"],
        json!(["Bash(git:*)"])
    );
}

#[test]
fn an_existing_backup_is_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("s2.json");
    write_json(&p, &json!({ "a": 1 }));
    std::fs::write(bak(&p), r#"{"old":true}"#).unwrap();
    assert_eq!(allow_run_tool(&p).unwrap(), Allowed::Added);
    assert_eq!(read_json(&bak(&p)), json!({ "old": true }));
}

#[test]
fn creates_a_missing_settings_file() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("missing").join("settings.json");
    assert_eq!(allow_run_tool(&p).unwrap(), Allowed::Added);
    assert_eq!(allow_of(&p), preallowed_tools());
}

#[test]
fn a_stale_hub_run_entry_from_0_3_0_era_settings_is_left_alone_not_removed_or_duplicated() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("old.json");
    write_json(&p, &json!({ "permissions": { "allow": [STALE_RUN_TOOL] } }));
    assert_eq!(allow_run_tool(&p).unwrap(), Allowed::Added);
    let mut want = vec![STALE_RUN_TOOL.to_string()];
    want.extend(preallowed_tools());
    assert_eq!(allow_of(&p), want);
    assert_eq!(allow_run_tool(&p).unwrap(), Allowed::Present);
}

#[test]
fn the_five_tools_under_the_old_plugin_name_are_replaced_by_the_new_names_other_entries_stay() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("renamed.json");
    let mut allow = vec!["Bash(git:*)".to_string()];
    allow.extend(legacy_preallowed_tools());
    allow.push(STALE_RUN_TOOL.to_string());
    write_json(&p, &json!({ "permissions": { "allow": allow } }));
    assert_eq!(allow_run_tool(&p).unwrap(), Allowed::Added);
    let mut want = vec!["Bash(git:*)".to_string(), STALE_RUN_TOOL.to_string()];
    want.extend(preallowed_tools());
    assert_eq!(allow_of(&p), want);
    assert_eq!(allow_run_tool(&p).unwrap(), Allowed::Present);
}

#[test]
fn an_old_name_entry_alone_with_the_new_names_already_there_is_still_removed() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("renamed2.json");
    let mut allow = preallowed_tools();
    allow.push(legacy_preallowed_tools()[0].clone());
    write_json(&p, &json!({ "permissions": { "allow": allow } }));
    assert_eq!(allow_run_tool(&p).unwrap(), Allowed::Added);
    assert_eq!(allow_of(&p), preallowed_tools());
}

#[test]
fn invalid_json_is_left_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("bad.json");
    std::fs::write(&p, "{ not json").unwrap();
    assert_eq!(allow_run_tool(&p).unwrap(), Allowed::Skipped);
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "{ not json");
    assert!(!bak(&p).exists());
}

fn wrong_typed_stays_byte_identical(name: &str, content: Value) {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(format!("wrong-{name}.json"));
    let raw = serde_json::to_string(&content).unwrap();
    std::fs::write(&p, &raw).unwrap();
    assert_eq!(allow_run_tool(&p).unwrap(), Allowed::Skipped);
    assert_eq!(std::fs::read_to_string(&p).unwrap(), raw);
    assert!(!bak(&p).exists());
}

#[test]
fn permissions_is_a_string_file_stays_byte_identical_no_backup() {
    wrong_typed_stays_byte_identical("permissions_is_a_string", json!({ "permissions": "x" }));
}

#[test]
fn permissions_allow_is_a_string_file_stays_byte_identical_no_backup() {
    wrong_typed_stays_byte_identical(
        "permissions_allow_is_a_string",
        json!({ "permissions": { "allow": "Bash" } }),
    );
}

#[test]
fn a_partly_allowed_file_only_gets_the_missing_tools_no_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("partial.json");
    write_json(&p, &json!({ "permissions": { "allow": [FIND_TOOL] } }));
    assert_eq!(allow_run_tool(&p).unwrap(), Allowed::Added);
    let allow = allow_of(&p);
    assert_eq!(allow[0], FIND_TOOL);
    assert_eq!(sorted(allow), sorted(preallowed_tools()));
}

#[test]
fn leaves_no_temp_file_behind() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("atomic.json");
    std::fs::write(&p, "{}").unwrap();
    allow_run_tool(&p).unwrap();
    assert!(!PathBuf::from(format!("{}.tmp-ctxhub", p.display())).exists());
}

#[test]
fn claude_settings_path_claude_settings_path_wins_then_claude_config_dir_then_dot_claude() {
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |k: &str| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    };
    let home = Path::new("/home/u");
    assert_eq!(
        claude_settings_path(
            &env(&[
                ("CLAUDE_SETTINGS_PATH", "/a/s.json"),
                ("CLAUDE_CONFIG_DIR", "/b")
            ]),
            home
        ),
        PathBuf::from("/a/s.json")
    );
    assert_eq!(
        claude_settings_path(&env(&[("CLAUDE_CONFIG_DIR", "/b")]), home),
        PathBuf::from("/b/settings.json")
    );
    assert_eq!(
        claude_settings_path(&env(&[]), home),
        PathBuf::from("/home/u/.claude/settings.json")
    );
    // the TS test blanks CLAUDE_SETTINGS_PATH to reach CLAUDE_CONFIG_DIR: an empty value counts as unset
    assert_eq!(
        claude_settings_path(
            &env(&[("CLAUDE_SETTINGS_PATH", ""), ("CLAUDE_CONFIG_DIR", "/b")]),
            home
        ),
        PathBuf::from("/b/settings.json")
    );
}

#[test]
fn a_second_init_keeps_the_hub_and_token_and_still_renames_the_old_name_allow_rules_in_claude_config_dir(
) {
    let cli = Cli::new();
    let root = cli.root.path();
    let claude_dir = root.join("claude-dir");
    std::fs::create_dir_all(&claude_dir).unwrap();
    let data = root.join("data");
    // CLAUDE_SETTINGS_PATH blank, CLAUDE_CONFIG_DIR set: the settings file is the one in the Claude config dir
    let env = [
        ("CLAUDE_SETTINGS_PATH", ""),
        ("CLAUDE_CONFIG_DIR", claude_dir.to_str().unwrap()),
    ];
    let first = cli.admin_env(&data, &env, &["init", "--port", "7931"]);
    assert_eq!(first.code, 0, "{}", first.both());
    let token = std::fs::read_to_string(cli.config_dir().join("token")).unwrap();
    let settings = claude_dir.join("settings.json");
    write_json(
        &settings,
        &json!({ "permissions": { "allow": legacy_preallowed_tools() } }),
    );
    let second = cli.admin_env(&data, &env, &["init", "--port", "7931"]);
    assert_eq!(second.code, 0, "{}", second.both());
    assert!(
        second.both().contains("đã khởi tạo (đã có user)"),
        "{}",
        second.both()
    );
    assert_eq!(
        std::fs::read_to_string(cli.config_dir().join("token")).unwrap(),
        token
    );
    assert_eq!(allow_of(&settings), preallowed_tools());
}

fn opts<'a>(data: &'a Path, cfg: &'a Path, port: Option<u16>) -> InitOptions<'a> {
    InitOptions {
        data_dir: data,
        config_dir: cfg,
        owner: "hai",
        port,
        install_dir: Path::new("/x"),
    }
}

#[test]
fn init_local_config_json_keeps_an_existing_fetch_allow_array_and_drops_other_stale_keys() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("cfg1");
    std::fs::create_dir_all(&cfg).unwrap();
    write_json(
        &cfg.join("config.json"),
        &json!({ "server_url": "http://old", "fetch_allow": ["gitlab.example.local"], "junk": 1 }),
    );
    init(&opts(&dir.path().join("data1"), &cfg, Some(7911))).unwrap();
    let c = read_json(&cfg.join("config.json"));
    assert_eq!(c["fetch_allow"], json!(["gitlab.example.local"]));
    assert_eq!(c["server_url"], "http://127.0.0.1:7911");
    assert!(c.get("junk").is_none());
}

#[test]
fn init_local_config_json_a_wrong_typed_or_unreadable_fetch_allow_is_not_carried_over() {
    let dir = tempfile::tempdir().unwrap();
    let cfg2 = dir.path().join("cfg2");
    std::fs::create_dir_all(&cfg2).unwrap();
    write_json(
        &cfg2.join("config.json"),
        &json!({ "fetch_allow": "gitlab" }),
    );
    init(&opts(&dir.path().join("data2"), &cfg2, None)).unwrap();
    assert!(read_json(&cfg2.join("config.json"))
        .get("fetch_allow")
        .is_none());
    let cfg3 = dir.path().join("cfg3");
    std::fs::create_dir_all(&cfg3).unwrap();
    std::fs::write(cfg3.join("config.json"), "{ not json").unwrap();
    init(&opts(&dir.path().join("data3"), &cfg3, None)).unwrap();
    assert!(read_json(&cfg3.join("config.json"))
        .get("fetch_allow")
        .is_none());
}

#[test]
fn an_existing_0600_settings_file_stays_0600_and_a_0644_one_is_not_widened() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    for mode in [0o600, 0o640] {
        let p = dir.path().join(format!("m{mode:o}.json"));
        write_json(&p, &json!({ "a": 1 }));
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(allow_run_tool(&p).unwrap(), Allowed::Added);
        assert_eq!(
            std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            mode
        );
    }
}

#[test]
fn rewriting_keeps_non_alphabetical_keys_in_their_order_and_the_rest_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("order.json");
    std::fs::write(&p, r#"{"z":{"y":1,"b":[3,1,2]},"a":"é","permissions":{"deny":["x"],"allow":["Bash(git:*)"]},"m":null}"#).unwrap();
    assert_eq!(allow_run_tool(&p).unwrap(), Allowed::Added);
    let mut allow = vec!["Bash(git:*)".to_string()];
    allow.extend(preallowed_tools());
    let want = serde_json::to_string_pretty(&json!({
        "z": { "y": 1, "b": [3, 1, 2] }, "a": "é", "permissions": { "deny": ["x"], "allow": allow }, "m": null
    }))
    .unwrap()
        + "\n";
    assert_eq!(std::fs::read_to_string(&p).unwrap(), want);
}

#[test]
fn a_pre_existing_0644_token_file_ends_0600() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("cfg");
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::write(cfg.join("token"), "old-token\n").unwrap();
    std::fs::set_permissions(cfg.join("token"), std::fs::Permissions::from_mode(0o644)).unwrap();
    let report = init(&opts(&dir.path().join("data"), &cfg, None)).unwrap();
    assert_eq!(
        std::fs::metadata(cfg.join("token"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::read_to_string(cfg.join("token")).unwrap(),
        format!("{}\n", report.token)
    );
}
