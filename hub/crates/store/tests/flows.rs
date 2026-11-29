//! Port of tests/server-flows.test.ts.
mod common;

use common::{mini_his, new_user, store_with_projects, submit};
use ctxhub_core::format::{GFlow, GSymbol, IndexJson};
use ctxhub_store::auth::Role;
use ctxhub_store::queries::common::Answer;
use ctxhub_store::queries::flows::{find_flows, FlowOptions};
use ctxhub_store::queries::r#ref::decode_ref;
use ctxhub_store::queries::source::get_source;
use ctxhub_store::reply::MAX_REPLY_BYTES;
use ctxhub_store::Store;
use serde_json::Value;

struct Hub {
    store: Store,
    dir: tempfile::TempDir,
    user: ctxhub_store::auth::User,
}

fn hub() -> Hub {
    let store = store_with_projects(&[(1, "his")]);
    let user = new_user(&store, "hai", Role::Dev);
    Hub {
        store,
        dir: tempfile::tempdir().unwrap(),
        user,
    }
}

impl Hub {
    fn submit(&self, idx: &IndexJson) {
        submit(&self.store, self.dir.path(), &self.user, "his", idx, "s").unwrap();
    }
    fn flows(&self, q: &str, opts: &FlowOptions) -> Value {
        match self.store.read(|c| find_flows(c, "his", q, opts)).unwrap() {
            Answer::Found(v) => v,
            Answer::Empty(e) => serde_json::to_value(e).unwrap(),
        }
    }
}

fn size(v: &Value) -> usize {
    serde_json::to_string(v).unwrap().len()
}

fn names(steps: &Value) -> Vec<&str> {
    steps
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect()
}

fn with_prescription(r: &Value) -> &Value {
    r["flows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| names(&f["steps"]).contains(&"M02_Prescription"))
        .expect("a flow through M02_Prescription")
}

#[test]
fn prescription_on_mini_his_returns_the_flow_from_the_endpoint_handler_to_m02_prescription_in_one_call(
) {
    let h = hub();
    let his = mini_his();
    h.submit(&his);
    let r = h.flows("prescription", &FlowOptions::default());
    assert_eq!(r["graph"], "present");
    assert!(!r["flows"].as_array().unwrap().is_empty());
    let hit = with_prescription(&r);
    assert!(hit["hits"].as_u64().unwrap() > 0);
    let g = his.graph.as_ref().unwrap();
    let flow = g
        .flows
        .iter()
        .find(|f| f.id == hit["id"].as_str().unwrap())
        .unwrap();
    let steps = names(&hit["steps"]);
    assert_eq!(steps.len(), flow.steps.len() + 1);
    assert_eq!(
        steps[0],
        g.symbols.iter().find(|s| s.id == flow.entry).unwrap().name
    );
    assert_eq!(*steps.last().unwrap(), "M02_Prescription");
    assert!(size(&r) <= MAX_REPLY_BYTES);
}

#[test]
fn each_step_carries_at_and_a_ref_that_hub_get_resolves() {
    let h = hub();
    h.submit(&mini_his());
    let r = h.flows("prescription", &FlowOptions::default());
    let steps: Vec<&Value> = r["flows"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|f| f["steps"].as_array().unwrap())
        .collect();
    assert!(!steps.is_empty());
    for s in &steps {
        let at = s["at"].as_str().unwrap();
        assert!(
            at.rsplit(':')
                .next()
                .unwrap()
                .bytes()
                .all(|b| b.is_ascii_digit())
                && at.contains(':'),
            "{at}"
        );
        let rf = s["ref"].as_str().unwrap();
        let parts: Vec<&str> = rf.split('.').collect();
        assert!(
            parts[0] == "c" && parts[1].parse::<u64>().is_ok() && parts[2].parse::<u64>().is_ok(),
            "{rf}"
        );
    }
    let read = |s: &Value| {
        h.store
            .read(|c| {
                get_source(
                    c,
                    h.dir.path(),
                    &decode_ref(s["ref"].as_str().unwrap()).unwrap(),
                )
            })
            .unwrap()
    };
    let resolved: Vec<_> = steps.iter().map(|s| read(s)).collect();
    assert!(resolved
        .iter()
        .any(|x| x.clone().found().is_some_and(|t| !t.text.is_empty())));
    for x in resolved.iter().filter_map(|x| x.clone().found()) {
        assert_eq!(serde_json::to_value(x.meta.source.kind).unwrap(), "code");
    }
    let last = with_prescription(&r)["steps"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert!(read(&last).found().is_some_and(|t| !t.text.is_empty()));
}

#[test]
fn a_symbol_outside_any_flow_is_listed_under_symbols() {
    let h = hub();
    let mut idx = mini_his();
    let g = idx.graph.as_mut().unwrap();
    let base = g.symbols[0].clone();
    g.symbols.push(GSymbol {
        id: "loose-1".into(),
        name: "ZebraLoneHelper".into(),
        qualified: "His.ZebraLoneHelper".into(),
        summary: None,
        module: "x".into(),
        ..base
    });
    h.submit(&idx);
    let r = h.flows("zebra", &FlowOptions::default());
    assert_eq!(r["flows"], serde_json::json!([]));
    assert_eq!(names(&r["symbols"]), ["ZebraLoneHelper"]);
    assert!(r["symbols"][0]["ref"].as_str().unwrap().starts_with("c."));
}

#[test]
fn a_project_without_a_graph_answers_with_graph_absent_and_a_reason() {
    let h = hub();
    let mut idx = mini_his();
    idx.graph = None;
    h.submit(&idx);
    let r = h.flows("prescription", &FlowOptions::default());
    assert_eq!(r["graph"], "absent");
    assert_eq!(r["flows"], serde_json::json!([]));
    assert_eq!(r["reason"], "chưa có đồ thị");
}

#[test]
fn the_reply_stays_under_4096_bytes_and_pages_with_more() {
    let h = hub();
    let mut idx = mini_his();
    let g = idx.graph.as_mut().unwrap();
    let base = g.symbols[0].clone();
    for i in 0..55 {
        let ids: Vec<String> = (0..3).map(|k| format!("bulk-{i}-{k}")).collect();
        for (k, id) in ids.iter().enumerate() {
            g.symbols.push(GSymbol {
                id: id.clone(),
                name: format!("BulkPrescription{i}_{k}"),
                qualified: format!("His.Bulk.BulkPrescription{i}_{k}"),
                file: format!("src/Bulk{i}.cs"),
                line: k as u32 + 1,
                end_line: k as u32 + 2,
                ..base.clone()
            });
        }
        g.flows.push(GFlow {
            id: format!("bulk-flow-{i}"),
            label: format!("bulk prescription flow {i}"),
            entry: ids[0].clone(),
            terminal: ids[2].clone(),
            kind: "data".into(),
            steps: ids,
        });
    }
    h.submit(&idx);
    let first = h.flows("bulk prescription", &FlowOptions::default());
    assert!(size(&first) <= MAX_REPLY_BYTES);
    assert!(first.get("more").is_some());
    let mut seen: std::collections::HashSet<String> = first["flows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap().to_string())
        .collect();
    let mut page = first;
    for _ in 0..200 {
        let Some(cursor) = page
            .get("more")
            .map(|m| m["args"]["cursor"].as_str().unwrap().to_string())
        else {
            break;
        };
        page = h.flows(
            "bulk prescription",
            &FlowOptions {
                cursor: Some(&cursor),
                ..FlowOptions::default()
            },
        );
        assert!(size(&page) <= MAX_REPLY_BYTES);
        seen.extend(
            page["flows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| f["id"].as_str().unwrap().to_string()),
        );
    }
    assert_eq!(
        seen.iter()
            .filter(|id| id.starts_with("bulk-flow-"))
            .count(),
        55
    );
}

#[test]
fn fts_special_characters_in_the_query_do_not_break_the_search() {
    let h = hub();
    h.submit(&mini_his());
    for q in [
        "prescription\"",
        "prescription OR",
        "pres* NEAR(",
        "\"",
        "a:b -c",
        "(((",
        "***",
    ] {
        h.store
            .read(|c| find_flows(c, "his", q, &FlowOptions::default()))
            .unwrap_or_else(|e| panic!("{q}: {e}"));
    }
    let r = h.flows("M02_Prescription\" OR (", &FlowOptions::default());
    assert!(!r["flows"].as_array().unwrap().is_empty());
}

#[test]
fn the_appended_entity_step_is_marked_as_a_guess_and_call_steps_are_not_it_adds_nothing_to_hits() {
    let h = hub();
    h.submit(&mini_his());
    let r = h.flows("prescription", &FlowOptions::default());
    let flow = with_prescription(&r);
    let steps = flow["steps"].as_array().unwrap();
    let last = steps.last().unwrap();
    assert_eq!(last["name"], "M02_Prescription");
    assert_eq!(last["confidence"], "low");
    assert_eq!(last["reason"], "name-unique-guess");
    for s in &steps[..steps.len() - 1] {
        assert!(s.get("confidence").is_none() && s.get("reason").is_none());
    }
    assert!((flow["hits"].as_u64().unwrap() as usize) < steps.len());
    // a query matching only the entity still finds the flow, with no score from the guess
    let only = h.flows("PrescriptionID M02_Prescription", &FlowOptions::default());
    assert!(!only["flows"].as_array().unwrap().is_empty());
}

#[test]
fn repos_without_a_graph_are_listed_in_without_graph_and_the_list_is_left_out_when_empty() {
    let h = hub();
    let his = mini_his();
    h.submit(&his);
    let mut bare = his.clone();
    bare.graph = None;
    bare.repo = "bare-repo".into();
    h.submit(&bare);
    let r = h.flows("prescription", &FlowOptions::default());
    assert_eq!(r["graph"], "present");
    assert_eq!(r["without_graph"], serde_json::json!(["bare-repo"]));
    assert!(!r["flows"].as_array().unwrap().is_empty());
    let only = h.flows(
        "prescription",
        &FlowOptions {
            repo: Some(&his.repo),
            ..FlowOptions::default()
        },
    );
    assert!(only.get("without_graph").is_none());
}

#[test]
fn a_match_list_cut_at_the_cap_says_truncated() {
    let h = hub();
    h.submit(&mini_his());
    let cut = h.flows(
        "prescription",
        &FlowOptions {
            limit: Some(2),
            ..FlowOptions::default()
        },
    );
    assert_eq!(cut["truncated"], true);
    let full = h.flows("prescription", &FlowOptions::default());
    assert!(full.get("truncated").is_none());
}
