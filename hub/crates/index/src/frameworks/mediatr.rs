//! MediatR dispatch: `x.Send(new Req(..))` / `x.Publish(new Outer.Req(..))` -> the `Handle` method of the class whose
//! first `Handle` parameter is `Req` (else the class named `<Req>Handler`). Zero or several candidates give no edge.
//! Port of engine/graph/mediatr.ts.

use super::{Framework, Repo};
use crate::conventions::param_types;
use crate::resolve::ParsedFiles;
use ctxhub_core::format::{GEdge, GRoute, GSymbol};
use std::collections::{HashMap, HashSet};

pub struct Mediatr;

fn last_segment(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// The text of a symbol up to its first `{`, `=>` or `;`.
fn signature_of<'a>(
    lines: &mut HashMap<&'a str, Vec<&'a str>>,
    repo: &Repo<'a>,
    h: &'a GSymbol,
) -> String {
    let l = lines
        .entry(h.file.as_str())
        .or_insert_with(|| repo.read(&h.file).split('\n').collect());
    let from = (h.line.saturating_sub(1) as usize).min(l.len());
    let to = (h.end_line as usize).clamp(from, l.len());
    let text = l[from..to].join("\n");
    let cut = ["{", "=>", ";"]
        .iter()
        .filter_map(|p| text.find(p))
        .min()
        .unwrap_or(text.len());
    text[..cut].to_string()
}

impl Framework for Mediatr {
    fn id(&self) -> &'static str {
        "mediatr"
    }

    fn detect(&self, files: &ParsedFiles) -> bool {
        files.cs.iter().any(|f| !f.raw_calls.is_empty())
    }

    /// MediatR adds no routes, only dispatch edges.
    fn routes(&self, _files: &ParsedFiles) -> Vec<GRoute> {
        Vec::new()
    }

    fn edges(&self, files: &ParsedFiles) -> Vec<GEdge> {
        let repo = Repo::new(files);
        let handles: Vec<&GSymbol> = repo
            .symbols
            .iter()
            .filter(|s| s.kind == "method" && s.name == "Handle")
            .collect();
        let classes: Vec<&GSymbol> = repo.symbols.iter().filter(|s| s.kind == "class").collect();
        let mut lines = HashMap::new();
        let mut edges = Vec::new();
        let mut seen = HashSet::new();
        for c in files.cs.iter().flat_map(|f| &f.raw_calls) {
            let Some(arg0) = c.arg0_type.as_deref().filter(|a| !a.is_empty()) else {
                continue;
            };
            if c.callee != "Send" && c.callee != "Publish" {
                continue;
            }
            let req = last_segment(arg0);
            let qualifier = arg0.rfind('.').map_or("", |i| &arg0[..i]);
            let suffix = format!(".{arg0}");
            let fit = |type_name: &str| {
                last_segment(type_name) == req
                    && (qualifier.is_empty()
                        || type_name == arg0
                        || type_name.ends_with(&suffix)
                        || !type_name.contains('.'))
            };
            let mut hits: Vec<&GSymbol> = handles
                .iter()
                .copied()
                .filter(|h| {
                    fit(param_types(&signature_of(&mut lines, &repo, h))
                        .first()
                        .map_or("", String::as_str))
                })
                .collect();
            if hits.is_empty() {
                let owner = format!("{req}Handler");
                hits = classes
                    .iter()
                    .filter(|k| k.name == owner)
                    .flat_map(|k| {
                        handles.iter().copied().filter(move |h| {
                            h.file == k.file && h.qualified == format!("{}.Handle", k.qualified)
                        })
                    })
                    .collect();
            }
            let [hit] = hits.as_slice() else { continue };
            if seen.insert((c.from.clone(), hit.id.clone())) {
                edges.push(GEdge {
                    src: c.from.clone(),
                    dst: hit.id.clone(),
                    kind: "calls".into(),
                    confidence: "high".into(),
                    reason: "convention".into(),
                });
            }
        }
        edges
    }
}
