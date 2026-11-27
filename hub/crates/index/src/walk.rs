//! Which repo-relative paths are indexable (mirrors `engine/walk.ts`).

use crate::lang;
use std::sync::LazyLock;

/// Every extension of a registered language, plus the non-code kinds the index also reads.
pub static EXTENSIONS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut v: Vec<&'static str> = lang::all().iter().flat_map(|l| l.exts.iter().copied()).collect();
    v.extend([".sql", ".md", ".repx"]);
    v.sort_unstable();
    v.dedup();
    v
});

const TS_BUILD_DIRS: [&str; 3] = ["node_modules", "dist", ".next"];

/// Declaration files and TypeScript under dependency or build-output folders are never source.
fn is_typescript_noise(rel: &str) -> bool {
    if !(rel.ends_with(".ts") || rel.ends_with(".tsx")) {
        return false;
    }
    if rel.ends_with(".d.ts") {
        return true;
    }
    let mut parts = rel.split('/').collect::<Vec<_>>();
    parts.pop();
    parts.iter().any(|d| TS_BUILD_DIRS.contains(d))
}

/// True when a repo-relative posix path has an indexable extension and is not TypeScript noise.
pub fn is_indexable(rel: &str) -> bool {
    EXTENSIONS.iter().any(|x| rel.ends_with(x)) && !is_typescript_noise(rel)
}
