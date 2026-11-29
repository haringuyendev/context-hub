//! Port of tests/server-hub-overview.test.ts, and "overview_reads_precomputed_summary" (new): the feature summary is one row read.
mod common;

use common::{
    bytes, index_as, mini_his, run_hub, synthetic_graph, synthetic_hub, try_run_hub, Hub,
    HubOptions,
};
use ctxhub_server::mcp::hub_tool::HubMode;
use ctxhub_server::mcp::reply::decode_cursor;
use ctxhub_store::auth::HttpError;
use serde_json::{json, Value};

const SERVICE: &str = "HIS.Server/Service/M02/M02F00720Service.cs";
const COMMANDS: &str = "HIS.Server/Features/Command/M02/M02F00720Commands.cs";

/// The mini-his index, as a JSON value to change before it is submitted.
fn his_json(with_graph: bool, commits: Option<Value>) -> Value {
    let mut v =
        serde_json::to_value(index_as(&mini_his(), "his-server", "main", "abc1234")).unwrap();
    if !with_graph {
        v.as_object_mut().unwrap().remove("graph");
    }
    if let Some(c) = commits {
        v["commits"] = c;
    }
    v
}

fn load(with_graph: bool, commits: Option<Value>) -> Hub {
    let hub = Hub::new(&["his"]);
    hub.submit("his", &his_json(with_graph, commits));
    hub
}

fn ctx() -> Hub {
    load(true, None)
}

fn hubq(h: &Hub, args: Value) -> Value {
    let mut a = json!({ "project": "his" });
    for (k, v) in args.as_object().unwrap() {
        a[k] = v.clone();
    }
    run_hub(h, a)
}

fn names(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap().to_string())
        .collect()
}

fn refusal(r: anyhow::Result<Value>) -> HttpError {
    r.expect_err("expected a refusal")
        .downcast_ref::<HttpError>()
        .expect("HttpError")
        .clone()
}

#[test]
fn a_feature_code_gives_endpoints_with_source_callees_of_handle_by_name_tables_files_and_staleness()
{
    let h = ctx();
    let r = hubq(&h, json!({ "mode": "feature", "q": "M02F00720" }));
    assert_eq!(r["feature"]["code"], "M02F00720");
    assert!(!r["endpoints"].as_array().unwrap().is_empty());
    for e in r["endpoints"].as_array().unwrap() {
        assert!(!e["method"].as_str().unwrap().is_empty());
        assert!(!e["path"].as_str().unwrap().is_empty());
        assert!(e["source"].as_str().unwrap().contains("his-server"));
    }
    assert!(r["endpoints"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["handler"].as_str().is_some_and(|h| h.contains("Handler"))));
    let callees = names(&r["callees"]);
    for want in ["M02F00720Service.Save", "IM02F00720Service.Save"] {
        assert!(callees.contains(&want.to_string()), "{want} in {callees:?}");
    }
    assert!(r.get("callees_skipped").is_none());
    assert!(!r["flows"].as_array().unwrap().is_empty());
    assert!(r["flows"].as_array().unwrap().iter().any(|fl| fl["steps"]
        .as_array()
        .unwrap()
        .iter()
        .any(|st| st["name"] == "Save")));
    for c in r["callees"].as_array().unwrap() {
        assert!(c["source"].as_str().unwrap().contains("his-server"));
    }
    assert!(!r["tables"].as_array().unwrap().is_empty());
    for t in r["tables"].as_array().unwrap() {
        assert_eq!(t["resolution"], "by-name");
    }
    let files = r["files"].as_array().unwrap().len();
    assert!(files > 0 && files <= 5);
    assert!(r.get("graph").is_none());
    assert_eq!(r["staleness"], "unknown");
    assert!(bytes(&r) <= HubMode::Feature.bytes());
    assert_eq!(HubMode::Feature.bytes(), 4096);
}

#[test]
fn the_code_is_accepted_in_lower_case() {
    assert_eq!(
        hubq(&ctx(), json!({ "mode": "feature", "q": "m02f00720" }))["feature"]["code"],
        "M02F00720"
    );
}

#[test]
fn a_name_that_matches_several_features_returns_candidates_not_a_pick() {
    let s = synthetic_hub(HubOptions {
        features: 3,
        ..Default::default()
    });
    let r = run_hub(
        &s,
        json!({ "mode": "feature", "q": "Tính năng", "project": "syn" }),
    );
    assert_eq!(r["reason"], "ambiguous");
    let codes: Vec<&str> = r["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["code"].as_str().unwrap())
        .collect();
    assert_eq!(codes, ["M01F00001", "M01F00002", "M01F00003"]);
    assert!(r.get("feature").is_none());
}

#[test]
fn an_unknown_feature_is_an_empty_answer_with_staleness() {
    let r = hubq(&ctx(), json!({ "mode": "feature", "q": "M99F99999" }));
    assert_eq!(r["reason"], "no_match");
    assert_eq!(r["staleness"], "unknown");
}

fn ingest_as(indexes: Vec<(&str, Value)>) -> Hub {
    let hub = Hub::new(&["his"]);
    for (repo, mut index) in indexes {
        index["repo"] = json!(repo);
        index["branch"] = json!("main");
        index["commit"] = json!("abc1234");
        index["ancestors"] = json!([]);
        hub.submit("his", &index);
    }
    hub
}

#[test]
fn a_handler_name_shared_by_two_repos_resolves_per_endpoint_repo_not_silently_to_nothing() {
    let his = his_json(true, None);
    let h = ingest_as(vec![("his-server", his.clone()), ("his-server-2", his)]);
    let r = hubq(&h, json!({ "mode": "feature", "q": "M02F00720" }));
    assert!(r.get("callees_skipped").is_none());
    assert!(names(&r["callees"]).contains(&"M02F00720Service.Save".to_string()));
}

#[test]
fn a_handler_that_cannot_be_told_apart_inside_its_repo_is_skipped_and_the_answer_says_so() {
    let mut dup = his_json(true, None);
    let copies: Vec<Value> = dup["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["id"].as_str().unwrap().contains("CUPrescriptionHandler"))
        .map(|s| {
            let mut c = s.clone();
            c["id"] = json!(format!(
                "Other/Dup.cs#{}",
                s["id"].as_str().unwrap().split('#').nth(1).unwrap()
            ));
            c["loc"]["file"] = json!("Other/Dup.cs");
            c
        })
        .collect();
    dup["symbols"].as_array_mut().unwrap().extend(copies);
    let h = ingest_as(vec![("his-server", dup)]);
    let r = hubq(&h, json!({ "mode": "feature", "q": "M02F00720" }));
    assert!(r["callees_skipped"].as_i64().unwrap() > 0);
    assert_eq!(
        r["epistemic"],
        json!({ "bound": "lower", "reasons": ["ambiguous"] })
    );
}

#[test]
fn a_repo_without_a_graph_says_graph_absent() {
    let h = load(false, None);
    let r = hubq(&h, json!({ "mode": "feature", "q": "M02F00720" }));
    assert_eq!(r["feature"]["code"], "M02F00720");
    assert_eq!(r["graph"], "absent");
    assert!(!r["endpoints"].as_array().unwrap().is_empty());
}

/// Every page of a hub call, following `more` (at most `limit` pages).
fn pages(h: &Hub, first: Value, limit: usize) -> Vec<Value> {
    let mut out = Vec::new();
    let mut args = first;
    loop {
        let r = run_hub(h, args);
        let more = r.get("more").cloned();
        out.push(r);
        assert!(out.len() < limit, "more than {limit} pages");
        match more {
            Some(m) => {
                assert_eq!(m["tool"], "hub");
                args = m["args"].clone();
            }
            None => return out,
        }
    }
}

fn strings(pages: &[Value], list: &str, field: Option<&str>) -> Vec<String> {
    pages
        .iter()
        .flat_map(|p| {
            p[list]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| {
                    field
                        .map_or(e.as_str(), |f| e[f].as_str())
                        .unwrap()
                        .to_string()
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn a_feature_with_300_endpoints_stays_within_4096_bytes_and_more_continues_without_repeats() {
    let s = synthetic_hub(HubOptions {
        features: 1,
        endpoints_per_feature: 300,
        ..Default::default()
    });
    let ps = pages(
        &s,
        json!({ "mode": "feature", "q": "M01F00001", "project": "syn" }),
        100,
    );
    for p in &ps {
        assert!(bytes(p) <= HubMode::Feature.bytes());
    }
    let seen = strings(&ps, "endpoints", Some("path"));
    assert!(ps.len() > 1);
    assert_eq!(seen.len(), 300);
    let mut unique = seen.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 300);
}

#[test]
fn a_hub_with_two_projects_needs_project_422() {
    let h = ctx();
    h.exec("INSERT INTO projects(slug, name, default_branch) VALUES ('other', 'Other', 'main')");
    let e = refusal(try_run_hub(
        &h,
        json!({ "mode": "feature", "q": "M02F00720" }),
    ));
    assert_eq!(
        (e.status, e.message.as_str()),
        (422, "missing_field:project")
    );
}

// ---- mode overview ----

fn seven() -> Value {
    json!((0..7)
        .map(|i| json!({ "hash": format!("c{i}0000000"), "date": format!("2026-11-0{}T10:00:00+07:00", i + 1), "author": "hai", "message": format!("sửa Save lần {i}"), "files": [SERVICE], "features": [], "jira": [] }))
        .collect::<Vec<_>>())
}

fn with_commits() -> Hub {
    load(true, Some(seven()))
}

#[test]
fn mode_bytes_overview_is_4096() {
    assert_eq!(HubMode::Overview.bytes(), 4096);
}

#[test]
fn a_symbol_gives_callers_full_depth_impact_with_risk_flows_routes_last_5_changes_feature_and_staleness_in_one_answer(
) {
    let h = with_commits();
    let r = hubq(
        &h,
        json!({ "mode": "overview", "q": "M02F00720Service.Save", "head": "abc1234" }),
    );
    let t = &r["target"];
    assert_eq!(
        (
            t["kind"].as_str(),
            t["name"].as_str(),
            t["file"].as_str(),
            t["line"].as_i64()
        ),
        (Some("symbol"), Some("Save"), Some(SERVICE), Some(17))
    );
    assert_eq!(names(&r["callers"]), ["Handle"]);
    assert!(r["callers"][0]["at"]
        .as_str()
        .unwrap()
        .contains("his-server"));
    assert!(!r["callers"][0]["ref"].as_str().unwrap().is_empty());
    assert_eq!(names(&r["depth1"]), ["Handle"]);
    assert_eq!(r["counts"], json!([1, 1]));
    assert_eq!(r["risk"], "low");
    assert!(r["routes"].as_array().unwrap().contains(
        &json!({ "verb": "POST", "path": "/api/m02f00720/cuprescription", "repo": "his-server" })
    ));
    assert!(r["target"]["at"].as_str().unwrap().contains("his-server"));
    assert!(!r["target"]["ref"].as_str().unwrap().is_empty());
    assert_eq!(r["flows"].as_array().unwrap().len(), 2);
    assert_eq!(r["epistemic"]["bound"], "lower");
    assert_eq!(r["changes"].as_array().unwrap().len(), 5);
    for c in r["changes"].as_array().unwrap() {
        let mut keys: Vec<&String> = c.as_object().unwrap().keys().collect();
        keys.sort();
        assert_eq!(keys, ["commit", "date", "message", "source"]);
    }
    assert_eq!(r["features"], json!(["M02F00720"]));
    assert_eq!(r["staleness"], "current");
    assert!(r.get("more").is_none());
    assert!(bytes(&r) <= HubMode::Overview.bytes());
}

#[test]
fn a_controller_action_gives_its_route() {
    let r = hubq(
        &ctx(),
        json!({ "mode": "overview", "q": "M02F00720Controller.CUPrescription" }),
    );
    assert_eq!(
        r["routes"],
        json!([{ "verb": "POST", "path": "/api/m02f00720/cuprescription", "repo": "his-server" }])
    );
    assert_eq!(r["depth1"], json!([]));
    assert_eq!(r["counts"], json!([0]));
}

#[test]
fn overview_and_mode_impact_agree_on_risk_counts_flows_and_routes() {
    let h = ctx();
    for q in [
        "M02F00720Service.Save",
        "CUPrescriptionHandler.Handle",
        "M02F00720Controller.CUPrescription",
    ] {
        let o = hubq(&h, json!({ "mode": "overview", "q": q }));
        let i = hubq(&h, json!({ "mode": "impact", "q": q }));
        assert_eq!((q, &o["risk"]), (q, &i["risk"]));
        assert_eq!(o["counts"], i["counts"]);
        assert_eq!(o["flows"], i["flows"]);
        assert_eq!(o["routes"], i["routes"]);
    }
}

#[test]
fn staleness_is_unknown_without_head() {
    assert_eq!(
        hubq(
            &ctx(),
            json!({ "mode": "overview", "q": "M02F00720Service.Save" })
        )["staleness"],
        "unknown"
    );
}

#[test]
fn a_file_path_gives_the_file_history_and_the_impact_of_up_to_3_of_its_symbols() {
    let h = with_commits();
    let r = hubq(&h, json!({ "mode": "overview", "q": SERVICE }));
    let t = &r["target"];
    assert_eq!(
        (t["kind"].as_str(), t["file"].as_str(), t["repo"].as_str()),
        (Some("file"), Some(SERVICE), Some("his-server"))
    );
    assert_eq!(r["changes"].as_array().unwrap().len(), 5);
    assert_eq!(r["features"], json!(["M02F00720"]));
    assert!(r["notes"].is_array());
    assert!(r["knowledge"].is_array());
    let impacts = r["impacts"].as_array().unwrap();
    assert!(!impacts.is_empty() && impacts.len() <= 3);
    let save = impacts
        .iter()
        .find(|i| i["symbol"] == "M02F00720Service.Save")
        .expect("Save");
    assert_eq!(save["risk"], "low");
    assert_eq!(names(&save["depth1"]), ["Handle"]);
    assert!(impacts
        .iter()
        .any(|i| i["symbol"].as_str().unwrap().ends_with(".Save")
            || i["symbol"].as_str().unwrap().contains("Service")));
    assert!(bytes(&r) <= HubMode::Overview.bytes());
}

#[test]
fn path_line_inside_a_method_gives_that_method() {
    let r = hubq(
        &ctx(),
        json!({ "mode": "overview", "q": format!("{SERVICE}:18") }),
    );
    let t = &r["target"];
    assert_eq!(
        (
            t["kind"].as_str(),
            t["name"].as_str(),
            t["file"].as_str(),
            t["line"].as_i64()
        ),
        (Some("symbol"), Some("Save"), Some(SERVICE), Some(17))
    );
    assert_eq!(names(&r["callers"]), ["Handle"]);
}

#[test]
fn path_line_picks_the_innermost_symbol_handle_not_its_class() {
    let r = hubq(
        &ctx(),
        json!({ "mode": "overview", "q": format!("{COMMANDS}:22") }),
    );
    let t = &r["target"];
    assert_eq!(
        (
            t["kind"].as_str(),
            t["name"].as_str(),
            t["file"].as_str(),
            t["line"].as_i64()
        ),
        (Some("symbol"), Some("Handle"), Some(COMMANDS), Some(20))
    );
    assert_eq!(names(&r["callees"]), ["Save", "Save"]);
}

#[test]
fn a_line_outside_every_symbol_says_why() {
    let r = hubq(
        &ctx(),
        json!({ "mode": "overview", "q": format!("{SERVICE}:1") }),
    );
    assert_eq!(r["reason"], "no_symbol_at_line");
    let t = &r["target"];
    assert_eq!(
        (t["kind"].as_str(), t["file"].as_str(), t["line"].as_i64()),
        (Some("file"), Some(SERVICE), Some(1))
    );
    assert!(r.get("staleness").is_some());
    assert!(t.get("name").is_none());
}

#[test]
fn a_name_shared_by_several_symbols_returns_candidates() {
    let r = hubq(&ctx(), json!({ "mode": "overview", "q": "Handle" }));
    assert_eq!(r["reason"], "ambiguous");
    assert_eq!(r["candidates"].as_array().unwrap().len(), 2);
    assert!(!r["candidates"][0]["ref"].as_str().unwrap().is_empty());
    assert!(r.get("target").is_none());
}

#[test]
fn an_unknown_symbol_is_an_empty_answer_with_staleness() {
    let r = hubq(&ctx(), json!({ "mode": "overview", "q": "NoSuchThing" }));
    assert_eq!(r["reason"], "symbol_not_found");
    assert!(r.get("staleness").is_some());
}

#[test]
fn without_a_graph_the_answer_says_graph_absent_but_keeps_callers() {
    let h = load(false, None);
    let r = hubq(
        &h,
        json!({ "mode": "overview", "q": "M02F00720Service.Save" }),
    );
    assert_eq!(r["graph"], "absent");
    assert_eq!(r["epistemic"]["bound"], "lower");
    assert_eq!(names(&r["callers"]), ["Handle"]);
    assert_eq!(r["depth1"], json!([]));
}

#[test]
fn q_is_required_and_capped() {
    let h = ctx();
    assert_eq!(
        refusal(try_run_hub(
            &h,
            json!({ "mode": "overview", "project": "his" })
        ))
        .message,
        "missing_field:q"
    );
    assert_eq!(
        refusal(try_run_hub(
            &h,
            json!({ "mode": "overview", "project": "his", "q": "x".repeat(501) })
        ))
        .message,
        "invalid_field:q"
    );
}

#[test]
fn a_big_symbol_answer_stays_within_4096_bytes_and_more_continues_without_repeats() {
    let sym = |i: usize| {
        json!({
            "id": format!("Svc{i}.cs#Svc{i}.Call"), "kind": "method", "name": "Call", "container": format!("Svc{i}"), "signature": "void Call()", "attributes": [],
            "loc": { "file": format!("src/Hospital/Modules/Prescription/Services/Implementation/Svc{i}.cs"), "line": 3 },
        })
    };
    let target = json!({ "id": "Target.cs#Target.Run", "kind": "method", "name": "Run", "container": "Target", "signature": "void Run()", "attributes": [], "loc": { "file": "Target.cs", "line": 7, "end_line": 20 } });
    let mut symbols = vec![target.clone()];
    symbols.extend((0..40).map(sym));
    let s = synthetic_hub(HubOptions {
        index: json!({
            "symbols": symbols,
            "calls": (0..40).map(|i| json!({ "from": format!("Svc{i}.cs#Svc{i}.Call"), "to": target["id"], "resolution": "by-name" })).collect::<Vec<_>>(),
            "commits": (0..8).map(|i| json!({ "hash": format!("h{i}"), "date": "2026-11-01", "author": "a", "message": format!("thay đổi lớn {i} {}", "dài ".repeat(150)), "files": ["Target.cs"], "features": [], "jira": [] })).collect::<Vec<_>>(),
            "graph": synthetic_graph(40, 20),
        }),
        ..Default::default()
    });
    let mut args = json!({ "mode": "overview", "q": "Target.Run", "project": "syn" });
    let mut at: Vec<String> = Vec::new();
    let mut depth1_total: Option<i64> = None;
    let mut ps = 0;
    loop {
        let r = run_hub(&s, args);
        assert!(bytes(&r) <= HubMode::Overview.bytes());
        at.extend(
            r["callers"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["at"].as_str().unwrap().to_string()),
        );
        depth1_total = depth1_total.or(r["depth1_total"].as_i64());
        assert!(r["depth1"].as_array().unwrap().len() <= 10);
        ps += 1;
        let Some(more) = r.get("more") else { break };
        assert!(ps < 50);
        assert_eq!(more["tool"], "hub");
        assert!(decode_cursor("hub:overview", more["args"]["cursor"].as_str()).unwrap() > 0);
        args = more["args"].clone();
    }
    assert!(ps > 1);
    let mut unique = at.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), at.len());
    assert_eq!(at.len(), 40); // every caller is reachable through more
    assert_eq!(depth1_total, Some(40)); // the depth-1 list is cut to 10 and says how many there are
}

#[test]
fn a_path_line_whose_file_is_in_no_repo_says_file_not_found_with_the_path() {
    let r = hubq(
        &ctx(),
        json!({ "mode": "overview", "q": "Nope/Missing.cs:18" }),
    );
    assert_eq!(r["reason"], "file_not_found");
    assert_eq!(r["path"], "Nope/Missing.cs");
    assert!(r.get("staleness").is_some());
}

// ---- mode feature: completeness and repo ----

#[test]
fn a_feature_with_15_tables_returns_all_of_them_through_more_with_no_repeats() {
    let body = (0..15)
        .map(|i| format!("db.Tbl{i}.ToList();"))
        .collect::<Vec<_>>()
        .join(" ");
    let s = synthetic_hub(HubOptions {
        features: 1,
        index: json!({
            "symbols": [{ "id": "A.cs#A.Run", "kind": "method", "name": "Run", "container": "A", "signature": "void Run()", "body": body, "feature": "M01F00001", "module": "M01", "attributes": [], "loc": { "file": "A.cs", "line": 1 } }],
            "entities": (0..15).map(|i| json!({ "table": format!("Tbl{i}"), "module": "M01", "props": [], "loc": { "file": format!("E{i}.cs"), "line": 1 } })).collect::<Vec<_>>(),
        }),
        ..Default::default()
    });
    let ps = pages(
        &s,
        json!({ "mode": "feature", "q": "M01F00001", "project": "syn" }),
        50,
    );
    for p in &ps {
        assert!(bytes(p) <= HubMode::Feature.bytes());
    }
    let seen = strings(&ps, "tables", Some("name"));
    let mut unique = seen.clone();
    unique.sort();
    unique.dedup();
    assert_eq!((seen.len(), unique.len()), (15, 15));
}

#[test]
fn a_feature_with_40_callees_returns_all_of_them_through_more() {
    let sym = |i: usize| json!({ "id": format!("C.cs#C.Do{i}"), "kind": "method", "name": format!("Do{i}"), "container": "C", "signature": "void Do()", "attributes": [], "loc": { "file": "C.cs", "line": i + 1 } });
    let run = json!({ "id": "K.cs#K.Action1", "kind": "method", "name": "Action1", "container": "M01F00001Controller", "signature": "void Action1()", "attributes": [], "loc": { "file": "K.cs", "line": 1 } });
    let mut symbols = vec![run.clone()];
    symbols.extend((0..40).map(sym));
    let s = synthetic_hub(HubOptions {
        features: 1,
        index: json!({ "symbols": symbols, "calls": (0..40).map(|i| json!({ "from": run["id"], "to": format!("C.cs#C.Do{i}"), "resolution": "by-name" })).collect::<Vec<_>>() }),
        ..Default::default()
    });
    let ps = pages(
        &s,
        json!({ "mode": "feature", "q": "M01F00001", "project": "syn" }),
        50,
    );
    let seen = strings(&ps, "callees", Some("name"));
    let mut unique = seen.clone();
    unique.sort();
    unique.dedup();
    assert_eq!((seen.len(), unique.len()), (40, 40));
}

#[test]
fn repo_restricts_endpoints_callees_and_tables_to_that_repo() {
    let s = synthetic_hub(HubOptions {
        features: 1,
        repos: 2,
        ..Default::default()
    });
    let all = run_hub(
        &s,
        json!({ "mode": "feature", "q": "M01F00001", "project": "syn" }),
    );
    assert_eq!(all["endpoints"].as_array().unwrap().len(), 4);
    for (repo, other) in [("synthetic", "synthetic-2@"), ("synthetic-2", "synthetic@")] {
        let r = run_hub(
            &s,
            json!({ "mode": "feature", "q": "M01F00001", "project": "syn", "repo": repo }),
        );
        assert_eq!(r["endpoints"].as_array().unwrap().len(), 2);
        for e in r["endpoints"].as_array().unwrap() {
            let src = e["source"].as_str().unwrap();
            assert!(src.starts_with(&format!("{repo}@")));
            assert!(!src.starts_with(other));
        }
    }
}

#[test]
fn overview_reads_precomputed_summary() {
    let h = ctx();
    let with_edges = hubq(&h, json!({ "mode": "overview", "q": "M02F00720" }));
    h.exec("DELETE FROM edge");
    let r = hubq(&h, json!({ "mode": "overview", "q": "M02F00720" }));
    // the main components come from the summary row written at ingest, never from the edges
    assert_eq!(r["feature"]["code"], "M02F00720");
    assert!(!r["top_symbols"].as_array().unwrap().is_empty());
    assert!(!r["routes"].as_array().unwrap().is_empty());
    assert!(r["size"].as_i64().unwrap() > 0);
    assert_eq!(r["staleness"], "unknown");
    // and deleting the edges changed nothing about the answer
    assert_eq!(r, with_edges);
}

#[test]
fn a_feature_summary_with_many_entries_pages_within_4096_bytes_and_more_continues_without_repeats()
{
    let h = ctx();
    // A feature whose summary lists 20 routes, entities, docs and notes, each long: far past one page.
    let long = |p: &str, i: usize| format!("{p}-{i}-{}", "x".repeat(150));
    let body = json!({
        "top_symbols": (0..10).map(|i| json!({ "name": format!("S{i}"), "file": format!("F{i}.cs"), "line": i + 1, "degree": 10 - i })).collect::<Vec<_>>(),
        "routes": (0..20).map(|i| long("route", i)).collect::<Vec<_>>(), "entities": (0..20).map(|i| long("entity", i)).collect::<Vec<_>>(),
        "docs": (0..20).map(|i| long("doc", i)).collect::<Vec<_>>(), "notes": (0..20).map(|i| long("note", i)).collect::<Vec<_>>(), "size": 99,
    });
    h.store
        .write(|c| Ok(c.execute("UPDATE summary SET body = ?1 WHERE scope_kind = 'feature' AND scope_key = 'M02F00720'", [body.to_string()])?))
        .unwrap();
    let ps = pages(
        &h,
        json!({ "mode": "overview", "q": "M02F00720", "project": "his" }),
        50,
    );
    assert!(ps.len() > 1);
    for p in &ps {
        assert!(bytes(p) <= HubMode::Overview.bytes(), "{}", bytes(p));
        assert_eq!(p["feature"]["code"], "M02F00720");
    }
    for list in ["routes", "entities", "docs", "notes"] {
        let seen = strings(&ps, list, None);
        assert_eq!(seen.len(), 20, "{list}");
    }
    let tops = strings(&ps, "top_symbols", Some("name"));
    assert_eq!(tops.len(), 10);
    let first = &ps[0]["top_symbols"][0];
    assert!(first["ref"].is_string() && first["at"].is_string());
}

#[test]
fn a_feature_summary_overview_is_restricted_to_the_repo_asked_for() {
    let h = ctx();
    let r = hubq(
        &h,
        json!({ "mode": "overview", "q": "M02F00720", "repo": "his-server" }),
    );
    assert_eq!(r["feature"]["code"], "M02F00720");
    let none = hubq(
        &h,
        json!({ "mode": "overview", "q": "M02F00720", "repo": "no-such-repo" }),
    );
    assert!(none.get("size").is_none());
}
