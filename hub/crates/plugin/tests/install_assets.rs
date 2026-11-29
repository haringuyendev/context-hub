//! New in the Rust port: the assets embedded in the binary stay byte-equal to the TS tree they were copied from, while that tree exists.
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn assets() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .join("install")
}

#[test]
fn embedded_install_assets_and_templates_equal_their_ts_sources() {
    let pairs = [
        ("codex-skill.md", "codex/skills/ctxhub/SKILL.md"),
        ("antigravity-rules.md", "antigravity/rules/AGENTS.md"),
        ("antigravity-skill.md", "antigravity/skills/ctxhub/SKILL.md"),
        ("summary.md", "plugin/templates/summary.md"),
        ("work-note.md", "plugin/templates/work-note.md"),
    ];
    for (asset, source) in pairs {
        let src = repo().join(source);
        if !src.exists() {
            eprintln!("skipped {asset}: {source} is gone");
            continue;
        }
        assert_eq!(
            std::fs::read(assets().join(asset)).unwrap(),
            std::fs::read(&src).unwrap(),
            "{asset} differs from {source}"
        );
    }
    // the embedded constants are those files
    assert_eq!(
        ctxhub_plugin::templates::SUMMARY.as_bytes(),
        std::fs::read(assets().join("summary.md")).unwrap()
    );
    assert_eq!(
        ctxhub_plugin::templates::WORK_NOTE.as_bytes(),
        std::fs::read(assets().join("work-note.md")).unwrap()
    );
}

#[test]
fn plugin_version_equals_the_plugin_manifest_version() {
    let manifest = repo()
        .join("plugin")
        .join(".claude-plugin")
        .join("plugin.json");
    if !manifest.exists() {
        eprintln!("skipped: {} is gone", manifest.display());
        return;
    }
    let v: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(manifest).unwrap()).unwrap();
    assert_eq!(
        ctxhub_plugin::install::antigravity::PLUGIN_VERSION,
        v["version"].as_str().unwrap()
    );
}
