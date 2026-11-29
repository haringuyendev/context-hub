//! Files of a folder that is not a git repo. Port of engine/folder.ts.

use crate::walk::compile_exclude;
use std::path::Path;

pub const FOLDER_MAX_FILES: usize = 20_000;

/// Relative paths with `/`, sorted. No git is involved. Skipped: entries matching `exclude`, every subfolder
/// that holds a `.git` entry (a nested repo owns its files), symbolic links (never followed, so a loop cannot
/// trap the walk, and a link cannot lead out of the folder) and folders that cannot be read. Stops at `max` files.
pub fn list_folder_files(root: &Path, exclude: &[String], max: usize) -> Vec<String> {
    let excluded = compile_exclude(exclude);
    let mut out = Vec::new();
    visit(root, "", &excluded, max, &mut out);
    out.sort();
    out
}

fn visit(
    root: &Path,
    rel: &str,
    excluded: &crate::walk::Matcher,
    max: usize,
    out: &mut Vec<String>,
) {
    if out.len() >= max {
        return;
    }
    let Ok(read) = std::fs::read_dir(root.join(rel)) else {
        return;
    }; // unreadable folder
    let mut entries: Vec<_> = read
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e))
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, entry) in entries {
        if out.len() >= max {
            return;
        }
        let child = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            // pruned when a file directly inside would be excluded (e.g. "node_modules/**"), as `walk` does
            if excluded(&child)
                || excluded(&format!("{child}/x"))
                || root.join(&child).join(".git").exists()
            {
                continue;
            }
            visit(root, &child, excluded, max, out);
        } else if kind.is_file() && !excluded(&child) {
            out.push(child);
        }
    }
}
