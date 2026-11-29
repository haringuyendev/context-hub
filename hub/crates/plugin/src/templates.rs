//! Where the work-note and summary templates are, for every layout the binary runs in. One lookup for every caller:
//! 1. `$CLAUDE_PLUGIN_ROOT/templates` (Claude Code sets it; the old Bun layout),
//! 2. `<binary dir>/plugin/templates` (an Antigravity package, a checkout run in place),
//! 3. `<binary dir>/../templates` (a binary in `<plugin>/bin` beside `<plugin>/templates`),
//! 4. the copies embedded in the binary, written once under `<CTXHUB_CONFIG_DIR>/templates/` (Codex sets no plugin root and the binary may sit in
//!    `~/.local/bin`); that path is used, and the file is rewritten when its content differs from the embedded one.
use ctxhub_core::config::config_dir;
use std::path::{Path, PathBuf};

pub const SUMMARY: &str = include_str!("../assets/install/summary.md");
pub const WORK_NOTE: &str = include_str!("../assets/install/work-note.md");

fn embedded(name: &str) -> Option<&'static str> {
    match name {
        "summary.md" => Some(SUMMARY),
        "work-note.md" => Some(WORK_NOTE),
        _ => None,
    }
}

/// The path of template `name` (`summary.md` or `work-note.md`) that exists, whatever the layout.
pub fn template_path(name: &str) -> PathBuf {
    template_path_in(
        name,
        std::env::var_os("CLAUDE_PLUGIN_ROOT")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .as_deref(),
        std::env::current_exe().ok().as_deref(),
        &config_dir(),
    )
}

/// `template_path` with the plugin root, the binary and the config directory given.
pub fn template_path_in(
    name: &str,
    plugin_root: Option<&Path>,
    exe: Option<&Path>,
    config: &Path,
) -> PathBuf {
    let bin_dir = exe.and_then(Path::parent);
    let candidates = [
        plugin_root.map(|r| r.join("templates").join(name)),
        bin_dir.map(|d| d.join("plugin").join("templates").join(name)),
        bin_dir
            .and_then(Path::parent)
            .map(|d| d.join("templates").join(name)),
    ];
    if let Some(found) = candidates.into_iter().flatten().find(|p| p.is_file()) {
        return found;
    }
    let target = config.join("templates").join(name);
    if let Some(text) = embedded(name) {
        if std::fs::read_to_string(&target).ok().as_deref() != Some(text) {
            let _ = crate::install::write_atomic(&target, text.as_bytes()); // best effort: the hook never fails for this
        }
    }
    target
}
