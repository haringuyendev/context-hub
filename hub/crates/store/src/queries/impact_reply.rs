//! The paged reply of an impact question, shared by `hub_impact` and `hub` mode `impact`: the graph answer when the target
//! resolves in a graphed submission, else the by-name fallback. Both carry `staleness` (src/queries/impact-reply.ts).
use super::graph_impact::{graph_impact, no_graph_marks, GraphImpactResult, ImpactOptions};
use super::r#ref::with_ref;
use super::symbols::{impact, ImpactResult};
use crate::reply::{page_object, Call};
use anyhow::Result;
use serde_json::{json, Map, Value};

#[derive(Default, Clone, Copy)]
pub struct ImpactReplyOptions<'a> {
    pub branch: Option<&'a str>,
    pub depth: Option<usize>,
    pub head: Option<&'a str>,
}

fn list_of<T: serde::Serialize>(xs: &[T]) -> Vec<Value> {
    xs.iter()
        .map(|x| serde_json::to_value(x).unwrap_or(Value::Null))
        .collect()
}

fn take_list(page: &mut Map<String, Value>, key: &str) -> Value {
    page.remove(key).unwrap_or_else(|| json!([]))
}

pub fn impact_reply(
    c: &rusqlite::Connection,
    project: &str,
    target: &str,
    opts: ImpactReplyOptions,
    call: &Call,
    start: usize,
    cap: usize,
) -> Result<Value> {
    let g = graph_impact(
        c,
        project,
        target,
        &ImpactOptions {
            branch: opts.branch,
            depth: opts.depth,
            head: opts.head,
        },
    )?;
    match g {
        GraphImpactResult::Empty(e) => return Ok(serde_json::to_value(e)?),
        GraphImpactResult::Ambiguous(a) => {
            return Ok(page_object(
                &json!({ "reason": a.reason }),
                &[("candidates".into(), list_of(&a.candidates))],
                call,
                start,
                cap,
            ));
        }
        GraphImpactResult::Impact(g) => {
            // The sent shape is measured: level skeletons sit in the base and only the flat symbol keys are moved into them afterwards.
            let mut lists: Vec<(String, Vec<Value>)> = g
                .levels
                .iter()
                .map(|l| (format!("{}.symbols", l.depth), list_of(&l.symbols)))
                .collect();
            lists.push(("routes".into(), list_of(&g.routes)));
            lists.push(("cross_repo".into(), list_of(&g.cross_repo)));
            lists.push(("flows".into(), list_of(&g.flows)));
            lists.push(("modules".into(), list_of(&g.modules)));
            let base = json!({
                "target": g.target, "resolution": "by-name", "counts": g.counts, "risk": g.risk, "epistemic": g.epistemic, "staleness": g.staleness,
                "levels": g.levels.iter().map(|l| json!({ "depth": l.depth, "symbols": [], "truncated": l.truncated })).collect::<Vec<_>>(),
            });
            let Value::Object(mut page) = page_object(&base, &lists, call, start, cap) else {
                unreachable!()
            };
            let levels = page.remove("levels").unwrap_or_else(|| json!([]));
            let mut out = Map::new();
            let symbol_keys: Vec<String> = g
                .levels
                .iter()
                .map(|l| format!("{}.symbols", l.depth))
                .collect();
            let mut by_level: Vec<Value> = Vec::new();
            for (l, k) in levels
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .zip(&symbol_keys)
            {
                let mut l = l;
                l["symbols"] = page.get(k).cloned().unwrap_or_else(|| json!([]));
                by_level.push(l);
            }
            for k in &symbol_keys {
                page.remove(k);
            }
            out.extend(page);
            out.insert("levels".into(), Value::Array(by_level));
            return Ok(Value::Object(out));
        }
        GraphImpactResult::NoGraph => {}
    }
    let result = match impact(c, project, target, opts.branch, opts.depth.unwrap_or(3))? {
        ImpactResult::Empty(e) => return Ok(serde_json::to_value(e)?),
        ImpactResult::Found(r) => r,
    };
    // Every level's lists join one run, so a page may end inside a level. They are paged under flat keys and put back into
    // `levels` afterwards, which can only shorten the page.
    let mut lists: Vec<(String, Vec<Value>)> = Vec::new();
    for l in &result.levels {
        lists.push((
            format!("{}.symbols", l.depth),
            l.symbols.iter().map(with_ref).collect(),
        ));
        lists.push((
            format!("{}.endpoints", l.depth),
            l.endpoints.iter().map(with_ref).collect(),
        ));
        lists.push((format!("{}.features", l.depth), list_of(&l.features)));
    }
    let marks = no_graph_marks(c, project, opts.branch, opts.head)?;
    let mut base = Map::new();
    base.insert("target".into(), json!(result.target));
    base.insert("resolution".into(), json!(result.resolution));
    if let Some(m) = &marks {
        if let Value::Object(mm) = serde_json::to_value(m)? {
            base.extend(mm);
        }
    }
    base.insert(
        "levels".into(),
        Value::Array(
            result
                .levels
                .iter()
                .map(|l| json!({ "depth": l.depth }))
                .collect(),
        ),
    );
    let Value::Object(mut page) = page_object(&Value::Object(base), &lists, call, start, cap)
    else {
        unreachable!()
    };
    let more = page.remove("more");
    let truncated = page.remove("truncated");
    let mut out = Map::new();
    out.insert("target".into(), json!(result.target));
    out.insert("resolution".into(), json!(result.resolution));
    if let Some(m) = &marks {
        if let Value::Object(mm) = serde_json::to_value(m)? {
            out.extend(mm);
        }
    }
    let levels: Vec<Value> = result
        .levels
        .iter()
        .map(|l| {
            let d = l.depth;
            json!({
                "depth": d, "symbols": take_list(&mut page, &format!("{d}.symbols")), "endpoints": take_list(&mut page, &format!("{d}.endpoints")),
                "features": take_list(&mut page, &format!("{d}.features")),
            })
        })
        .collect();
    out.insert("levels".into(), Value::Array(levels));
    if let Some(m) = more {
        out.insert("more".into(), m);
    }
    if let Some(t) = truncated {
        out.insert("truncated".into(), t);
    }
    Ok(Value::Object(out))
}
