//! Port of tests/plugin-tool-ops.test.ts
//! The TS cases go through the bridge process; here they call `local_tools::call` with the same inputs and read the same texts. The doctor's
//! direct call (`doctorTool({}, ctx, home)`) is `doctor_tool_in`.
#[path = "common/sdk.rs"]
mod sdk;

use ctxhub_plugin::local_tools::{call, LocalCtx, TOOLS};
use ctxhub_plugin::tools::ops::{doctor_allow, doctor_tool_in, doctor_tool_in_env};
use ctxhub_plugin::tools::ToolCtx;
use regex::Regex;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

struct Fix {
    _env: sdk::EnvGuard,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
    cfg: PathBuf,
    work: PathBuf,
    home: PathBuf,
    ctx: LocalCtx,
}

/// A bridge's worth of setup for `session`: config for `server_url` (token unless `token` is false), a home with an empty .claude, a work folder.
fn fix_with(server_url: &str, mode: &str, token: bool, session: &str) -> Fix {
    let (c, w) = (
        tempfile::Builder::new()
            .prefix("ctxhub-cfg-")
            .tempdir()
            .unwrap(),
        tempfile::Builder::new()
            .prefix("ctxhub-work-")
            .tempdir()
            .unwrap(),
    );
    let (cfg, work) = (
        std::fs::canonicalize(c.path()).unwrap(),
        std::fs::canonicalize(w.path()).unwrap(),
    );
    let home = cfg.join("home");
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    std::fs::write(
        cfg.join("config.json"),
        json!({"server_url": server_url, "mode": mode, "install_dir": "/opt/ctxhub"}).to_string(),
    )
    .unwrap();
    if token {
        std::fs::write(cfg.join("token"), "tok-test").unwrap();
    }
    let env = sdk::EnvGuard::new(&cfg, &home);
    let ctx = LocalCtx::new(&work, &work, session).with_store_dir(cfg.join("sandbox"));
    Fix {
        _env: env,
        _dirs: (c, w),
        cfg,
        work,
        home,
        ctx,
    }
}

fn healthy() -> (sdk::FakeHttp, String) {
    let hub = sdk::FakeHttp::start(|_| Some(sdk::json_response(&json!({"ok": true}))));
    let url = hub.url();
    (hub, url)
}

impl Fix {
    fn call(&self, name: &str, args: Value) -> Value {
        call(name, &args, &self.ctx).unwrap()
    }

    fn text(&self, name: &str, args: Value) -> String {
        text(&self.call(name, args))
    }

    fn index(&self, body: &str, label: &str) {
        self.call("hub_index", json!({"text": body, "label": label}));
    }
}

fn text(r: &Value) -> String {
    r["content"][0]["text"].as_str().unwrap().to_string()
}

fn is_error(r: &Value) -> bool {
    r["isError"] == json!(true)
}

fn re(p: &str) -> Regex {
    Regex::new(p).unwrap()
}

fn settings(dir: &Path, body: Value) {
    std::fs::create_dir_all(dir.join(".claude")).unwrap();
    std::fs::write(dir.join(".claude").join("settings.json"), body.to_string()).unwrap();
}

fn removed(r: &Value) -> Value {
    serde_json::from_str::<Value>(&text(r)).unwrap()["removed"].clone()
}

// ---- hub_stats

#[test]
fn shows_session_and_7_day_lines_and_never_sums_server_numbers() {
    let (_hub, url) = healthy();
    let f = fix_with(&url, "remote", true, "s1");
    f.index("alpha beta", "one");
    f.index("gamma delta", "two");
    f.call("hub_find_output", json!({"q": "alpha"}));
    let t = f.text("hub_stats", json!({}));
    assert!(t.contains("phiên này"), "{t}");
    assert!(t.contains("7 ngày"), "{t}");
    assert!(re(r"hub_index.*2").is_match(&t), "{t}");
    assert!(re(r"hub_find_output.*1").is_match(&t), "{t}");
    assert!(t.contains("kho: 2 mục"), "{t}");
    assert!(re(r"server: không có").is_match(&t), "{t}");
    assert!(t.len() <= 4096);
}

#[test]
fn an_empty_store_still_answers() {
    let (_hub, url) = healthy();
    let t = fix_with(&url, "remote", true, "s").text("hub_stats", json!({}));
    assert!(t.contains("phiên này: chưa có lượt gọi"), "{t}");
    assert!(t.contains("kho: 0 mục"), "{t}");
}

// ---- hub_doctor

#[test]
fn flags_a_missing_token_with_a_fix_command() {
    let (_hub, url) = healthy();
    let t = fix_with(&url, "remote", false, "s").text("hub_doctor", json!({}));
    assert!(re(r"LỖI .*token.*ctxhub admin init").is_match(&t), "{t}");
}

#[test]
fn flags_a_missing_config() {
    let (_hub, url) = healthy();
    let f = fix_with(&url, "remote", true, "s");
    std::fs::remove_file(f.cfg.join("config.json")).unwrap();
    let t = f.text("hub_doctor", json!({}));
    assert!(re(r"LỖI .*cấu hình.*ctxhub admin init").is_match(&t), "{t}");
}

#[test]
fn an_unreachable_hub_is_an_error_with_a_fix() {
    let t = fix_with("http://127.0.0.1:1", "local", true, "s").text("hub_doctor", json!({}));
    assert!(re(r"LỖI hub tới được.*ctxhub serve").is_match(&t), "{t}");
    let f = fix_with("http://127.0.0.1:1", "remote", true, "s");
    let remote = f.text("hub_doctor", json!({}));
    assert!(
        remote.contains("gọi hub_fetch với url http://127.0.0.1:1/health"),
        "{remote}"
    );
    assert!(
        remote.contains(&format!(
            "sửa server_url trong {}",
            f.cfg.join("config.json").display()
        )),
        "{remote}"
    );
}

#[test]
fn a_healthy_setup_passes_the_config_hub_and_store_lines() {
    let (_hub, url) = healthy();
    let f = fix_with(&url, "remote", true, "s");
    let t = f.text("hub_doctor", json!({}));
    for line in [
        "ĐẠT cấu hình + token",
        "ĐẠT hub tới được",
        "ĐẠT kho mở được + FTS5",
    ] {
        assert!(t.contains(line), "{t}");
    }
}

#[test]
fn notes_context_mode() {
    let (_hub, url) = healthy();
    let f = fix_with(&url, "remote", true, "s");
    settings(
        &f.home,
        json!({"enabledPlugins": {"context-mode@context-mode": true}}),
    );
    let t = f.text("hub_doctor", json!({}));
    assert!(re(r"CHÚ Ý .*context-mode").is_match(&t), "{t}");
}

#[test]
fn hook_plugin_and_the_five_allowed_tools() {
    let (_hub, url) = healthy();
    let f = fix_with(&url, "remote", true, "s");
    let none = f.text("hub_doctor", json!({}));
    assert!(
        re(r"LỖI hook hub.*enabledPlugins").is_match(&none),
        "{none}"
    );
    assert!(
        re(r"LỖI 5 tool.*permissions\.allow").is_match(&none),
        "{none}"
    );
    assert!(!none.contains("context-mode"), "{none}");
    settings(
        &f.home,
        json!({"enabledPlugins": {"context-hub@context-hub": true}, "permissions": {"allow": doctor_allow()[..4].to_vec()}}),
    );
    let part = f.text("hub_doctor", json!({}));
    assert!(part.contains("ĐẠT hook hub"), "{part}");
    assert!(re(r"LỖI 5 tool.*hub_index").is_match(&part), "{part}");
}

#[test]
fn allow_list_may_come_from_the_project_settings_direct_call_takes_a_home_param() {
    let (_hub, url) = healthy();
    let f = fix_with(&url, "remote", true, "s");
    settings(
        &f.home,
        json!({"enabledPlugins": {"context-hub@context-hub": true}}),
    );
    settings(&f.work, json!({"permissions": {"allow": doctor_allow()}}));
    let t = f.text("hub_doctor", json!({}));
    assert!(t.contains("ĐẠT 5 tool"), "{t}");
    let other = tempfile::Builder::new()
        .prefix("ctxhub-home-")
        .tempdir()
        .unwrap();
    settings(
        other.path(),
        json!({"enabledPlugins": {"context-mode@x": true}}),
    );
    std::fs::write(
        f.cfg.join("config.json"),
        json!({"server_url": url, "mode": "remote", "install_dir": "/opt/ctxhub"}).to_string(),
    )
    .unwrap();
    let no_store = || None;
    let r = doctor_tool_in(
        &ToolCtx::new(&f.work, &f.work, "d", &no_store),
        other.path(),
    );
    assert!(r.text.contains("CHÚ Ý"), "{}", r.text);
    assert!(re(r"LỖI kho").is_match(&r.text), "{}", r.text);
    assert!(
        r.text
            .contains(&format!("rm -rf {}", f.cfg.join("sandbox").display())),
        "{}",
        r.text
    );
}

// ---- hub_purge

#[test]
fn needs_confirm_and_exactly_one_scope() {
    let (_hub, url) = healthy();
    let f = fix_with(&url, "remote", true, "a");
    f.index("one", "l1");
    f.index("two", "l2");
    assert!(is_error(&f.call("hub_purge", json!({"all": true}))));
    assert!(is_error(&f.call("hub_purge", json!({"confirm": true}))));
    assert!(is_error(&f.call(
        "hub_purge",
        json!({"confirm": true, "all": true, "session": "a"})
    )));
    assert!(f.text("hub_stats", json!({})).contains("kho: 2 mục"));
    assert_eq!(
        removed(&f.call("hub_purge", json!({"confirm": true, "session": "a"}))),
        json!(2)
    );
    assert!(f.text("hub_stats", json!({})).contains("kho: 0 mục"));
}

#[test]
fn session_current_means_this_bridges_session_and_hub_stats_shows_its_id() {
    let (_hub, url) = healthy();
    let f = fix_with(&url, "remote", true, "sess-42");
    f.index("one", "l1");
    assert!(f.text("hub_stats", json!({})).contains("sess-42"));
    assert!(TOOLS
        .iter()
        .find(|t| t.name == "hub_purge")
        .unwrap()
        .description
        .contains("current"));
    assert_eq!(
        removed(&f.call("hub_purge", json!({"confirm": true, "session": "current"}))),
        json!(1)
    );
    assert!(f.text("hub_stats", json!({})).contains("kho: 0 mục"));
}

#[test]
fn purge_by_label_and_by_all() {
    let (_hub, url) = healthy();
    let f = fix_with(&url, "remote", true, "a");
    f.index("one", "l1");
    f.index("two", "l2");
    assert_eq!(
        removed(&f.call("hub_purge", json!({"confirm": true, "label": "l1"}))),
        json!(1)
    );
    assert_eq!(
        removed(&f.call("hub_purge", json!({"confirm": true, "all": true}))),
        json!(1)
    );
}

#[test]
fn confirm_must_be_the_boolean_true() {
    let (_hub, url) = healthy();
    let f = fix_with(&url, "remote", true, "s");
    assert!(is_error(
        &f.call("hub_purge", json!({"confirm": "true", "all": true}))
    ));
}

#[test]
fn annotations() {
    for n in ["hub_stats", "hub_doctor", "hub_resume", "hub_find_output"] {
        let a = TOOLS
            .iter()
            .find(|t| t.name == n)
            .unwrap()
            .annotations
            .expect(n);
        assert_eq!(
            serde_json::from_str::<Value>(a).unwrap(),
            json!({"readOnlyHint": true}),
            "{n}"
        );
    }
    assert!(TOOLS
        .iter()
        .find(|t| t.name == "hub_purge")
        .unwrap()
        .annotations
        .is_none());
}

#[test]
fn find_and_resume_record_local_usage() {
    let (_hub, url) = healthy();
    let f = fix_with(&url, "remote", true, "u1");
    f.index("alpha", "x");
    f.call("hub_find_output", json!({"q": "alpha"}));
    f.call("hub_resume", json!({}));
    let t = f.text("hub_stats", json!({}));
    assert!(re(r"hub_find_output.*1").is_match(&t), "{t}");
    assert!(re(r"hub_resume.*1").is_match(&t), "{t}");
}

#[test]
fn hub_purge_all_does_not_delete_the_usage_lines_hub_stats_shows() {
    let (_hub, url) = healthy();
    let f = fix_with(&url, "remote", true, "u2");
    f.index("alpha", "x");
    f.call("hub_find_output", json!({"q": "alpha"}));
    assert!(
        removed(&f.call("hub_purge", json!({"confirm": true, "all": true})))
            .as_u64()
            .unwrap()
            > 0
    );
    let t = f.text("hub_stats", json!({}));
    assert!(re(r"hub_find_output.*1").is_match(&t), "{t}");
    assert!(re(r"hub_index.*1").is_match(&t), "{t}");
}

// rust-debt-cleanup Task 3: hub_doctor reads the user settings from CLAUDE_SETTINGS_PATH / $CLAUDE_CONFIG_DIR as the Bash rules do.
#[test]
fn doctor_reads_the_allow_list_from_claude_settings_path_and_config_dir() {
    let (_hub, url) = healthy();
    let f = fix_with(&url, "remote", true, "s");
    let home = tempfile::Builder::new()
        .prefix("ctxhub-home-")
        .tempdir()
        .unwrap();
    let elsewhere = tempfile::Builder::new()
        .prefix("ctxhub-ccd-")
        .tempdir()
        .unwrap();
    let body = json!({"enabledPlugins": {"context-hub@context-hub": true}, "permissions": {"allow": doctor_allow()}});
    std::fs::write(elsewhere.path().join("settings.json"), body.to_string()).unwrap();
    let no_store = || None;
    let ctx = ToolCtx::new(&f.work, &f.work, "d", &no_store);
    let none = doctor_tool_in_env(&ctx, home.path(), &|_| None);
    assert!(re(r"LỖI 5 tool").is_match(&none.text), "{}", none.text);
    let dir = elsewhere.path().to_string_lossy().into_owned();
    let by_dir = doctor_tool_in_env(&ctx, home.path(), &|k| {
        (k == "CLAUDE_CONFIG_DIR").then(|| dir.clone())
    });
    assert!(by_dir.text.contains("ĐẠT 5 tool"), "{}", by_dir.text);
    let file = elsewhere
        .path()
        .join("settings.json")
        .to_string_lossy()
        .into_owned();
    let by_path = doctor_tool_in_env(&ctx, home.path(), &|k| {
        (k == "CLAUDE_SETTINGS_PATH").then(|| file.clone())
    });
    assert!(by_path.text.contains("ĐẠT 5 tool"), "{}", by_path.text);
}
