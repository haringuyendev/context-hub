//! Approximate call graph from C# raw calls. Port of engine/calls.ts.

use crate::csharp::CsFile;
use ctxhub_core::format::{Call, Symbol};
use std::collections::{HashMap, HashSet};

const MAX_CANDIDATES: usize = 5;

fn in_container(s: &Symbol, owner: &str) -> bool {
    s.container
        .as_deref()
        .is_some_and(|c| c == owner || c.ends_with(&format!(".{owner}")))
}

/// Qualified callee `A.B`: method or class `B` inside `A`; `IA` falls back to `A` by naming convention.
fn match_qualified<'a>(by_name: &HashMap<&str, Vec<&'a Symbol>>, callee: &str) -> Vec<&'a Symbol> {
    let dot = callee.rfind('.').unwrap_or(0);
    let (owner, name) = (&callee[..dot], &callee[dot + 1..]);
    let candidates: Vec<&Symbol> = by_name
        .get(name)
        .map(|v| {
            v.iter()
                .copied()
                .filter(|s| s.kind == "method" || s.kind == "class")
                .collect()
        })
        .unwrap_or_default();
    let direct: Vec<&Symbol> = candidates
        .iter()
        .copied()
        .filter(|s| in_container(s, owner))
        .collect();
    let mut chars = owner.chars();
    let is_interface_name =
        matches!((chars.next(), chars.next()), (Some('I'), Some(c)) if c.is_ascii_uppercase());
    if !direct.is_empty() || !is_interface_name {
        return direct;
    }
    candidates
        .into_iter()
        .filter(|s| in_container(s, &owner[1..]))
        .collect()
}

/// Plain callee `B`: methods in the caller's file first, else the whole repo; too many means ambiguous.
fn match_plain<'a>(methods: &[&'a Symbol], caller_file: &str) -> Vec<&'a Symbol> {
    let same_file: Vec<&Symbol> = methods
        .iter()
        .copied()
        .filter(|s| s.loc.file == caller_file)
        .collect();
    let candidates = if same_file.is_empty() {
        methods.to_vec()
    } else {
        same_file
    };
    if candidates.len() > MAX_CANDIDATES {
        Vec::new()
    } else {
        candidates
    }
}

/// Links raw callee names to symbols by name only, never guessing when ambiguous.
pub fn resolve_calls(files: &[CsFile]) -> Vec<Call> {
    let mut by_name: HashMap<&str, Vec<&Symbol>> = HashMap::new();
    for s in files.iter().flat_map(|f| &f.symbols) {
        by_name.entry(s.name.as_str()).or_default().push(s);
    }
    let mut seen: HashSet<(&str, &str)> = HashSet::new();
    let mut edges: Vec<Call> = Vec::new();

    for call in files.iter().flat_map(|f| &f.raw_calls) {
        let targets = if call.callee.contains('.') {
            match_qualified(&by_name, &call.callee)
        } else {
            let methods: Vec<&Symbol> = by_name
                .get(call.callee.as_str())
                .map(|v| v.iter().copied().filter(|s| s.kind == "method").collect())
                .unwrap_or_default();
            match_plain(&methods, call.from.split('#').next().unwrap_or(""))
        };
        for t in targets {
            if t.id != call.from && seen.insert((call.from.as_str(), t.id.as_str())) {
                edges.push(Call {
                    from: call.from.clone(),
                    to: t.id.clone(),
                    resolution: "by-name".to_string(),
                });
            }
        }
    }
    edges.sort_by(|a, b| a.from.cmp(&b.from).then_with(|| a.to.cmp(&b.to)));
    edges
}
