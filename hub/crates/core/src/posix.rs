//! Small POSIX path helpers shared by the indexer and the discovery graph.

pub fn dirname(path: &str) -> &str {
    path.rfind('/')
        .map_or(".", |i| if i == 0 { "/" } else { &path[..i] })
}

/// `path.posix.join(dir, spec)` for relative specs: `.` and `..` segments folded.
pub fn join_posix(dir: &str, spec: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in dir.split('/').chain(spec.split('/')) {
        match seg {
            "" | "." => {}
            ".." if parts.last().is_some_and(|l| *l != "..") => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}
