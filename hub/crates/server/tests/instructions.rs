//! Port of tests/server-instructions.test.ts. Not here: "the state block names HEAD and how to pass it" (it runs `renderState` of plugin/core/render.ts, which
//! the plugin crate has not ported yet).
use ctxhub_server::mcp::instructions::INSTRUCTIONS;
use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

#[test]
fn instructions_is_under_1280_bytes_and_says_to_call_hub_first() {
    assert!(INSTRUCTIONS.len() < 1280, "{}", INSTRUCTIONS.len()); // raised from 1024 for the feature/overview rule in change 2026-11-21-hub-fewer-turns
    assert!(INSTRUCTIONS.contains(
        "For questions about code or prior work in an enrolled repository, call `hub` before searching manually."
    ));
}

#[test]
fn instructions_keeps_the_role_and_hub_state_clauses() {
    assert!(INSTRUCTIONS.contains("Reply in English"));
    assert!(INSTRUCTIONS.contains("Developers may see them directly"));
    assert!(INSTRUCTIONS.contains("in-progress notes and active knowledge"));
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            if p.file_name().unwrap() != "node_modules" {
                out.extend(files(&p));
            }
        } else if !p.file_name().unwrap().to_string_lossy().starts_with('.') {
            // Finder junk such as .DS_Store is never packaged.
            out.push(p);
        }
    }
    out
}

/// `hub_(projects|features|search|feature|symbol|impact|timeline|get|state|file)` as a whole word.
fn old_read_tool(text: &str) -> Option<&'static str> {
    const OLD: [&str; 10] = [
        "projects", "features", "search", "feature", "symbol", "impact", "timeline", "get",
        "state", "file",
    ];
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut from = 0;
    while let Some(i) = text[from..].find("hub_") {
        let start = from + i;
        let tail = &text[start + 4..];
        let end = tail.find(|c| !word(c)).unwrap_or(tail.len());
        if let Some(name) = OLD.iter().find(|n| **n == &tail[..end]) {
            return Some(name);
        }
        from = start + 4;
    }
    None
}

#[test]
fn install_packages_mention_hub_and_the_write_tools_only() {
    let root = root();
    let mut packaged: Vec<PathBuf> = [
        "plugin/skills",
        "plugin/templates",
        "codex/skills",
        "antigravity/rules",
        "antigravity/skills",
    ]
    .iter()
    .flat_map(|d| files(&root.join(d)))
    .collect();
    packaged.extend(
        ["desktop/manifest.json", "desktop/README.md", "README.md"]
            .iter()
            .map(|f| root.join(f)),
    );
    for f in &packaged {
        let text = fs::read_to_string(f).unwrap();
        assert_eq!(old_read_tool(&text), None, "{}", f.display());
    }
    let text = |rel: &str| fs::read_to_string(root.join(rel)).unwrap();
    for rel in [
        "plugin/skills/ask/SKILL.md",
        "codex/skills/ctxhub/SKILL.md",
        "antigravity/rules/AGENTS.md",
        "antigravity/skills/ctxhub/SKILL.md",
        "README.md",
    ] {
        assert!(text(rel).contains("`hub`"), "{rel}");
    }
    for rel in [
        "codex/skills/ctxhub/SKILL.md",
        "antigravity/rules/AGENTS.md",
        "antigravity/skills/ctxhub/SKILL.md",
        "README.md",
    ] {
        assert!(text(rel).contains("hub_note"), "{rel}");
    }
    for w in ["hub_submit", "hub_submit_document"] {
        assert!(text("README.md").contains(w), "{w}");
    }
    assert!(root.join("desktop/manifest.json").exists());
}
