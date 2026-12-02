//! The `hub` mode `feature`: one feature in one answer, built from the queries behind hub_feature, hub_symbol and the flow search. Tables are the
//! by-name guess of get_feature (`resolution: "by-name"` = "maybe"), never graph edges (src/queries/feature-overview.ts).
use super::code::{get_feature, list_features};
use super::common::{empty, Answer, Empty, Source};
use super::flows::{find_flows, FlowOptions};
use super::r#ref::{at_of, encode_ref};
use super::symbols::{callees_of_named, NamedTarget};
use anyhow::Result;
use crate::feature_scope::feature_vocab;
use ctxhub_core::features::codes_named;
use rusqlite::OptionalExtension;
use serde_json::{json, Value};
use std::collections::HashSet;

/// Every list is paged by the caller (`more`); flows are cut to the first FLOW_LIMIT that lie in the feature.
const FLOW_LIMIT: usize = 3;
/// Text matches listed after the features whose code or name is or starts with the word asked.
const CANDIDATE_TEXT: usize = 3;

/// The file of a step's `at` (`repo@commit:path/to/file.rs:12`).
fn file_of_at(at: &str) -> Option<&str> {
    let (_, rest) = at.split_once(':')?;
    Some(match rest.rsplit_once(':') {
        Some((file, line)) if line.chars().all(|c| c.is_ascii_digit()) => file,
        _ => rest,
    })
}

#[derive(Debug, Clone)]
pub struct FeatureView {
    pub code: String,
    pub name: Option<String>,
    pub endpoints: Vec<Value>,
    pub callees: Vec<Value>,
    pub flows: Vec<Value>,
    /// Handler or controller targets whose symbol could not be chosen among several; callees are then incomplete.
    pub callees_skipped: usize,
    pub graph_absent: bool,
    pub tables: Vec<Value>,
    /// Every file of the feature (in the repo asked about), source files first; paged by the caller. A path, or
    /// `{repo, path}` when the files come from several repos.
    pub files: Vec<Value>,
    pub files_total: usize,
}

#[derive(Debug, Clone)]
pub struct FeatureCandidate {
    pub code: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone)]
pub enum FeatureViewResult {
    View(Box<FeatureView>),
    Ambiguous(Vec<FeatureCandidate>),
    Empty(Empty),
}

fn cite(s: &Source) -> (String, String) {
    (at_of(s), encode_ref(s))
}

fn last_part(s: &str) -> &str {
    s.rsplit('.').next().unwrap_or(s)
}

/// The precomputed summary of a feature (written at ingest, see summary.rs) merged across the repos in scope: the top symbols, routes,
/// entities, docs and notes it names and its size. One row read per repo, never the edges. None when no summary names the code.
pub fn feature_summary_overview(
    c: &rusqlite::Connection,
    project: &str,
    q: &str,
    branch: Option<&str>,
    repo: Option<&str>,
) -> Result<Option<Value>> {
    let term = q.trim();
    if term.is_empty()
        || !term
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        return Ok(None);
    }
    let Answer::Found(scope) = super::common::code_scope(c, project, branch)? else {
        return Ok(None);
    };
    // the code as stored: codes are matched without case
    let rsks = serde_json::to_string(&scope.states.iter().map(|s| s.rsk.as_str()).collect::<Vec<_>>())?;
    let code: String = c
        .query_row(
            "SELECT key FROM node WHERE kind = 'feature' AND key = ?1 COLLATE NOCASE AND rsk IN (SELECT value FROM json_each(?2)) LIMIT 1",
            rusqlite::params![term, rsks],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_else(|| term.to_string());
    let mut top: Vec<Value> = Vec::new();
    let (mut routes, mut entities, mut docs, mut notes): (
        Vec<String>,
        Vec<String>,
        Vec<String>,
        Vec<String>,
    ) = Default::default();
    let mut size = 0;
    let mut found = false;
    for state in scope
        .states
        .iter()
        .filter(|s| repo.is_none_or(|r| s.repo == r))
    {
        let body: Option<String> = c
            .query_row("SELECT body FROM summary WHERE rsk = ?1 AND scope_kind = 'feature' AND scope_key = ?2", rusqlite::params![state.rsk, code], |r| r.get(0))
            .ok();
        let Some(body) = body.and_then(|b| serde_json::from_str::<Value>(&b).ok()) else {
            continue;
        };
        found = true;
        for mut s in body["top_symbols"].as_array().cloned().unwrap_or_default() {
            // Cite it: where it is and the ref that opens it.
            if let Some(file) = s["file"].as_str().filter(|f| !f.is_empty()) {
                let src = super::common::code_source(
                    state,
                    file,
                    s["line"].as_i64(),
                    None,
                    super::common::SourceKind::Code,
                );
                s["ref"] = json!(encode_ref(&src));
                s["at"] = json!(at_of(&src));
            }
            top.push(s);
        }
        for (list, key) in [
            (&mut routes, "routes"),
            (&mut entities, "entities"),
            (&mut docs, "docs"),
            (&mut notes, "notes"),
        ] {
            for v in body[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if !list.iter().any(|x| x == v) {
                    list.push(v.to_string());
                }
            }
        }
        size += body["size"].as_i64().unwrap_or(0);
    }
    if !found {
        return Ok(None);
    }
    top.sort_by_key(|s| std::cmp::Reverse(s["degree"].as_i64().unwrap_or(0)));
    top.truncate(10);
    for list in [&mut routes, &mut entities, &mut docs, &mut notes] {
        list.sort();
        list.truncate(20);
    }
    let name: Option<String> = c
        .query_row(
            "SELECT name FROM node n WHERE n.kind = 'feature' AND n.key = ?1 AND n.rsk IN (SELECT value FROM json_each(?2)) AND n.name <> n.key LIMIT 1",
            rusqlite::params![code, serde_json::to_string(&scope.states.iter().filter(|s| repo.is_none_or(|r| s.repo == r)).map(|s| s.rsk.as_str()).collect::<Vec<_>>())?],
            |r| r.get(0),
        )
        .ok();
    let mut feature = json!({ "code": code });
    if let Some(n) = name {
        feature["name"] = json!(n);
    }
    Ok(Some(
        json!({ "feature": feature, "top_symbols": top, "routes": routes, "entities": entities, "docs": docs, "notes": notes, "size": size }),
    ))
}

pub fn feature_view(
    c: &rusqlite::Connection,
    project: &str,
    q: &str,
    branch: Option<&str>,
    repo: Option<&str>,
) -> Result<FeatureViewResult> {
    // a repo the project neither enrolled nor indexed answers so, not with an empty feature
    if let (Some(r), Some(p)) = (repo, super::common::find_project(c, project)?) {
        let known: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM repo_state WHERE project_id = ?1 AND repo = ?2)
                 OR EXISTS(SELECT 1 FROM repos WHERE project_id = ?1 AND name = ?2)",
            rusqlite::params![p.id, r],
            |x| x.get(0),
        )?;
        if !known {
            return Ok(FeatureViewResult::Empty(empty("repo_not_found")));
        }
    }
    let term = q.trim();
    let mut code = if !term.is_empty()
        && term
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        term.to_string()
    } else {
        String::new()
    };
    let mut found = if code.is_empty() {
        Answer::empty("feature_not_found")
    } else {
        get_feature(c, project, &code, branch)?
    };
    if let Answer::Empty(e) = &found {
        if e.reason != "feature_not_found" {
            return Ok(FeatureViewResult::Empty(e.clone()));
        }
    }
    // a question that names one feature the hub knows (`sửa phần queries thì ảnh hưởng gì`) is about that feature
    if let Answer::Empty(_) = found {
        if let Some(p) = super::common::find_project(c, project)? {
            let named = codes_named(term, &feature_vocab(c, Some(p.id), repo)?);
            if named.len() == 1 {
                code = named[0].clone();
                found = get_feature(c, project, &code, branch)?;
            }
        }
    }
    if let Answer::Empty(_) = found {
        let listed = match list_features(c, project, None, Some(term), branch)? {
            Answer::Found(l) => l,
            Answer::Empty(e) => return Ok(FeatureViewResult::Empty(e)),
        };
        // the features whose code or name is the word, then those that start with it (`plugin` -> `plugin-adapters`),
        // then at most CANDIDATE_TEXT text matches: a full-text list alone reads as random
        let t = term.to_lowercase();
        let rank = |f: &super::code::FeatureSummaryRow| {
            let names = std::iter::once(f.code.to_lowercase()).chain(f.name.iter().map(|n| n.to_lowercase()));
            let names: Vec<String> = names.collect();
            if names.contains(&t) {
                0
            } else if names.iter().any(|n| n.starts_with(&t)) {
                1
            } else {
                2
            }
        };
        let mut listed: Vec<(u8, super::code::FeatureSummaryRow)> = listed.into_iter().map(|f| (rank(&f), f)).collect();
        listed.sort_by_key(|(r, _)| *r);
        let exact: Vec<usize> = listed.iter().enumerate().filter(|(_, (r, _))| *r == 0).map(|(i, _)| i).collect();
        if exact.len() == 1 {
            listed.swap(0, exact[0]);
            listed.truncate(1);
        }
        let mut text = 0;
        listed.retain(|(r, _)| {
            text += usize::from(*r == 2);
            *r < 2 || text <= CANDIDATE_TEXT
        });
        if listed.len() > 1 {
            return Ok(FeatureViewResult::Ambiguous(
                listed
                    .into_iter()
                    .map(|(_, f)| FeatureCandidate {
                        code: f.code,
                        name: f.name,
                    })
                    .collect(),
            ));
        }
        code = listed[0].1.code.clone();
        found = get_feature(c, project, &code, branch)?;
        if let Answer::Empty(e) = &found {
            return Ok(FeatureViewResult::Empty(e.clone()));
        }
    }
    let Answer::Found(full) = found else {
        return Ok(FeatureViewResult::Empty(empty("feature_not_found")));
    };
    // the code as stored, whatever case it was typed in
    let code = full.feature.code.clone();
    let in_repo = |r: &Option<String>| repo.is_none_or(|want| r.as_deref() == Some(want));
    let endpoints: Vec<_> = full
        .endpoints
        .iter()
        .filter(|e| in_repo(&e.source.repo))
        .collect();
    let entities: Vec<_> = full
        .entities
        .iter()
        .filter(|e| in_repo(&e.source.repo))
        .collect();

    let handler_of = |request: Option<&str>| -> Option<&str> {
        let request = request.filter(|r| !r.is_empty())?;
        full.handlers
            .iter()
            .find(|h| h.request == request || last_part(&h.request) == last_part(request))
            .map(|h| h.handler.as_str())
    };
    let controller_method = |e: &super::code::EndpointRow| {
        (!e.controller.is_empty() && !e.method.is_empty())
            .then(|| format!("{}.{}", e.controller, e.method))
    };
    let eps: Vec<Value> = endpoints
        .iter()
        .map(|e| {
            let handler = handler_of(e.sends.as_deref())
                .map(str::to_string)
                .or_else(|| controller_method(e));
            let (at, r) = cite(&e.source);
            let mut o = json!({ "method": e.verb, "path": e.route });
            if let Some(h) = handler {
                o["handler"] = json!(h);
            }
            o["source"] = json!(at);
            o["ref"] = json!(r);
            o
        })
        .collect();

    // One level below the Handle method of each distinct handler (or the controller method when there is none), per repo of the endpoint.
    let mut seen: HashSet<String> = HashSet::new();
    let mut targets: Vec<(String, String, String)> = Vec::new();
    for e in &endpoints {
        let name = match handler_of(e.sends.as_deref()) {
            Some(h) => Some(format!("{h}.Handle")),
            None => controller_method(e),
        };
        let Some(name) = name else { continue };
        let key = format!("{}\n{}", e.source.repo.as_deref().unwrap_or(""), name);
        if seen.insert(key) {
            targets.push((
                name,
                e.source.repo.clone().unwrap_or_default(),
                e.source.file.clone(),
            ));
        }
    }
    let named: Vec<NamedTarget> = targets
        .iter()
        .map(|(n, r, f)| NamedTarget {
            name: n,
            repo: r,
            file: f,
        })
        .collect();
    let (light, skipped) = callees_of_named(c, project, &named, branch)?;
    let mut callee_names: HashSet<String> = HashSet::new();
    let mut callees: Vec<Value> = Vec::new();
    for s in light {
        if repo.is_some_and(|r| s.repo != r) {
            continue;
        }
        let name = match &s.container {
            Some(cn) if !cn.is_empty() => format!("{cn}.{}", s.name),
            _ => s.name.clone(),
        };
        if callee_names.insert(name.clone()) {
            callees.push(
                json!({ "name": name, "source": at_of(&s.source), "ref": encode_ref(&s.source) }),
            );
        }
    }

    let flow_answer = find_flows(
        c,
        project,
        &code,
        &FlowOptions {
            branch,
            repo,
            max_bytes: Some(usize::MAX),
            ..Default::default()
        },
    )?;
    let (flows, absent) = match flow_answer {
        Answer::Found(v) => (
            v.get("flows")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            v.get("graph").and_then(Value::as_str) == Some("absent"),
        ),
        Answer::Empty(_) => (Vec::new(), false),
    };
    // the search above matches the words of the code: a flow counts only when most of its steps lie in the feature's
    // files (a code like `store` or `main` is in every flow), and only the first few, so the file list is not buried
    let own: HashSet<&str> = full.feature.files.iter().map(String::as_str).collect();
    let flows: Vec<Value> = flows
        .into_iter()
        .filter(|f| {
            let steps = f.get("steps").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
            let inside = steps
                .iter()
                .filter_map(|st| st.get("at").and_then(Value::as_str).and_then(file_of_at))
                .filter(|file| own.contains(file))
                .count();
            !steps.is_empty() && inside * 2 > steps.len()
        })
        .take(FLOW_LIMIT)
        .collect();

    let mut table_names: HashSet<String> = HashSet::new();
    let mut tables: Vec<Value> = Vec::new();
    for e in entities {
        if table_names.insert(e.table.clone()) {
            tables.push(json!({ "name": e.table, "resolution": "by-name", "source": at_of(&e.source), "ref": encode_ref(&e.source) }));
        }
    }

    // the files of the feature, by repo (a code can name features of several repos: a folder name), in the repo asked
    // about when one is; source files first
    let mut files: Vec<(String, String)> = Vec::new();
    if let Some(p) = super::common::find_project(c, project)? {
        for at in full.feature.repos.iter().filter(|x| repo.is_none_or(|r| x.repo == r)) {
            let attrs: Option<String> = c
                .query_row(
                    "SELECT attrs FROM node WHERE rsk = ?1 AND kind = 'feature' AND key = ?2",
                    rusqlite::params![format!("{}|{}|{}", p.id, at.repo, at.branch), code],
                    |x| x.get(0),
                )
                .optional()?
                .flatten();
            let listed: Vec<String> = attrs
                .and_then(|a| serde_json::from_str::<Value>(&a).ok())
                .and_then(|v| v.get("files").cloned())
                .and_then(|f| serde_json::from_value(f).ok())
                .unwrap_or_default();
            for f in listed {
                let item = (at.repo.clone(), f);
                if !files.contains(&item) {
                    files.push(item);
                }
            }
        }
    }
    files.sort_by_key(|(_, f)| ctxhub_core::features::is_test_path(f));
    let many = files.iter().any(|(r, _)| *r != files[0].0);
    let files_total = files.len();
    let files: Vec<Value> = files
        .into_iter()
        .map(|(r, f)| if many { json!({"repo": r, "path": f}) } else { json!(f) })
        .collect();
    Ok(FeatureViewResult::View(Box::new(FeatureView {
        code,
        name: full.feature.name.clone(),
        endpoints: eps,
        callees,
        flows,
        callees_skipped: skipped,
        graph_absent: absent,
        tables,
        files_total,
        files,
    })))
}
