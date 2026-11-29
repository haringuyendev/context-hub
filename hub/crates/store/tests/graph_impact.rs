//! Port of tests/server-graph-impact.test.ts. `g_link` rows are `contract_link` edges and `g_unresolved` rows are the `unresolved`
//! attr of the symbol nodes. The two cases that call the `hub_impact` tool run `impact_reply`, the function behind it.
mod common;

use common::{count, mini_his, mini_ts, new_user, store_with_projects, submit};
use ctxhub_core::format::{GEdge, GSymbol, GUnresolved, Graph, IndexJson, Loc, Symbol};
use ctxhub_store::auth::Role;
use ctxhub_store::queries::graph_impact::{
    graph_impact, risk_of, GraphImpact, GraphImpactResult, ImpactOptions, Risk, RiskInput,
};
use ctxhub_store::queries::impact_reply::{impact_reply, ImpactReplyOptions};
use ctxhub_store::reply::{decode_cursor, Call, MAX_REPLY_BYTES};
use ctxhub_store::Store;
use serde_json::{json, Value};

const SERVICE: &str = "M02F00720Service.Save";

struct Hub {
    store: Store,
    dir: tempfile::TempDir,
    user: ctxhub_store::auth::User,
}

fn hub() -> Hub {
    let store = store_with_projects(&[(1, "his"), (2, "other")]);
    let user = new_user(&store, "hai", Role::Dev);
    Hub {
        store,
        dir: tempfile::tempdir().unwrap(),
        user,
    }
}

impl Hub {
    fn submit(&self, idx: &IndexJson) {
        self.submit_to(idx, "his");
    }
    fn submit_to(&self, idx: &IndexJson, project: &str) {
        submit(&self.store, self.dir.path(), &self.user, project, idx, "s").unwrap();
    }
    fn raw(&self, target: &str, opts: &ImpactOptions, project: &str) -> GraphImpactResult {
        self.store
            .read(|c| graph_impact(c, project, target, opts))
            .unwrap()
    }
    fn impact(&self, target: &str, opts: &ImpactOptions) -> GraphImpact {
        match self.raw(target, opts, "his") {
            GraphImpactResult::Impact(g) => *g,
            GraphImpactResult::Ambiguous(a) => panic!("ambiguous: {a:?}"),
            GraphImpactResult::Empty(e) => panic!("empty: {e:?}"),
            GraphImpactResult::NoGraph => panic!("no graph answer for {target}"),
        }
    }
}

fn depth(d: usize) -> ImpactOptions<'static> {
    ImpactOptions {
        depth: Some(d),
        ..ImpactOptions::default()
    }
}

fn head(h: &str) -> ImpactOptions<'_> {
    ImpactOptions {
        head: Some(h),
        ..ImpactOptions::default()
    }
}

fn gsym(id: &str, name: &str, module: &str) -> GSymbol {
    GSymbol {
        id: id.into(),
        kind: "method".into(),
        name: name.into(),
        qualified: name.into(),
        file: id.split('#').next().unwrap().into(),
        line: 1,
        end_line: 2,
        summary: None,
        module: module.into(),
    }
}

fn call_edge(src: &str, dst: &str) -> GEdge {
    GEdge {
        src: src.into(),
        dst: dst.into(),
        kind: "calls".into(),
        confidence: "high".into(),
        reason: "receiver-type".into(),
    }
}

/// A graph with one target method and `n` callers spread over two modules; nothing is unresolved.
fn synth_graph(n: usize) -> Graph {
    let id = |i: usize| format!("c{i:03}.ts#Caller{i}.Go");
    let mut symbols = vec![gsym("t.ts#Target.Run", "Target.Run", "m0")];
    symbols.extend((0..n).map(|i| gsym(&id(i), &format!("Caller{i}.Go"), &format!("m{}", i % 2))));
    Graph {
        files: vec![],
        routes: vec![],
        entities: vec![],
        flows: vec![],
        unresolved: vec![],
        contracts: vec![],
        symbols,
        edges: (0..n)
            .map(|i| call_edge(&id(i), "t.ts#Target.Run"))
            .collect(),
    }
}

fn with_graph(idx: &IndexJson, g: Graph) -> IndexJson {
    IndexJson {
        graph: Some(g),
        ..idx.clone()
    }
}

fn names(g: &GraphImpact, level: usize) -> Vec<(&str, &str)> {
    g.levels[level]
        .symbols
        .iter()
        .map(|s| (s.step.name.as_str(), s.via.as_str()))
        .collect()
}

#[test]
fn risk_of_hits_each_band_at_its_exact_threshold() {
    let r = |direct, flows, modules, total| {
        risk_of(&RiskInput {
            direct,
            flows,
            modules,
            total,
        })
    };
    assert_eq!(r(0, 0, 0, 0), Risk::Low);
    assert_eq!(r(4, 0, 0, 29), Risk::Low);
    assert_eq!(r(5, 0, 0, 0), Risk::Medium);
    assert_eq!(r(0, 0, 0, 30), Risk::Medium);
    assert_eq!(r(14, 2, 2, 99), Risk::Medium);
    assert_eq!(r(15, 0, 0, 0), Risk::High);
    assert_eq!(r(0, 3, 0, 0), Risk::High);
    assert_eq!(r(0, 0, 3, 0), Risk::High);
    assert_eq!(r(0, 0, 0, 100), Risk::High);
    assert_eq!(r(29, 4, 4, 199), Risk::High);
    assert_eq!(r(30, 0, 0, 0), Risk::Critical);
    assert_eq!(r(0, 5, 0, 0), Risk::Critical);
    assert_eq!(r(0, 0, 5, 0), Risk::Critical);
    assert_eq!(r(0, 0, 0, 200), Risk::Critical);
}

#[test]
fn impact_of_the_prescription_service_lists_its_callers_by_depth_up_to_3() {
    let h = hub();
    let his = mini_his();
    h.submit(&his);
    let r = h.impact("M02F00720Service", &ImpactOptions::default());
    assert_eq!(r.target.name, "M02F00720Service");
    assert_eq!(r.counts, [1, 1]);
    assert_eq!(r.levels.iter().map(|l| l.depth).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(names(&r, 0), [("Handle", "calls")]);
    assert_eq!(names(&r, 1), [("CUPrescription", "calls")]);
    for s in r.levels.iter().flat_map(|l| &l.symbols) {
        assert!(s.step.at.contains(".cs"), "{}", s.step.at);
        assert!(!s.step.reference.is_empty());
    }
    assert_eq!(
        serde_json::to_value(&r.routes).unwrap(),
        json!([{ "verb": "POST", "path": "/api/m02f00720/cuprescription", "repo": his.repo }])
    );
    assert!(!r.flows.is_empty());
    assert!(!r.modules.is_empty());
    assert_eq!(
        h.impact("M02F00720Service", &depth(1))
            .levels
            .iter()
            .map(|l| l.depth)
            .collect::<Vec<_>>(),
        [1]
    );
}

#[test]
fn each_level_holds_at_most_30_symbols_and_reports_the_rest_as_truncated() {
    let h = hub();
    h.submit(&with_graph(&mini_his(), synth_graph(40)));
    let r = h.impact("Target.Run", &ImpactOptions::default());
    assert_eq!(r.counts, [40]);
    assert_eq!(r.levels.len(), 1);
    assert_eq!(r.levels[0].symbols.len(), 30);
    assert_eq!(r.levels[0].truncated, 10);
    assert_eq!(r.risk, Risk::Critical);
    assert_eq!((r.epistemic.bound, r.epistemic.reasons.len()), ("exact", 0));
}

#[test]
fn an_interface_target_is_a_lower_bound_with_the_reason_named() {
    let h = hub();
    h.submit(&mini_his());
    let r = h.impact("IM02F00720Service", &ImpactOptions::default());
    assert_eq!(r.epistemic.bound, "lower");
    let has = |w: &str| r.epistemic.reasons.iter().any(|x| x.contains(w));
    assert!(
        has("interface") && has("injects") && has("g_unresolved"),
        "{:?}",
        r.epistemic.reasons
    );
    let mut level: Vec<&str> = r.levels[0]
        .symbols
        .iter()
        .map(|s| s.step.name.as_str())
        .collect();
    level.sort();
    assert_eq!(
        level,
        ["CUPrescriptionHandler", "GetPrescriptionHandler", "Handle"]
    );
}

#[test]
fn a_target_with_no_callers_still_returns_counts_0_and_an_epistemic_field() {
    let h = hub();
    h.submit(&with_graph(&mini_his(), synth_graph(0)));
    let r = h.impact("Target.Run", &ImpactOptions::default());
    assert_eq!(r.counts, [0]);
    assert!(r.levels.is_empty());
    assert_eq!(r.risk, Risk::Low);
    assert_eq!(r.epistemic.bound, "exact");
    let text = serde_json::to_string(&r).unwrap().to_lowercase();
    assert!(!text.contains("an toàn") && !text.contains("safe"));
}

#[test]
fn the_mini_his_provider_route_reaches_the_mini_ts_consumer_across_one_repo_boundary() {
    let h = hub();
    let (his, ts) = (mini_his(), mini_ts());
    h.submit(&his);
    h.submit(&ts);
    let route = "POST /api/m02f00720/cuprescription";
    let want = json!([{ "repo": ts.repo, "route": route, "consumer": "sendPrescription" }]);
    assert_eq!(
        serde_json::to_value(h.impact(SERVICE, &ImpactOptions::default()).cross_repo).unwrap(),
        want
    );
    // The same consumer on a second branch collapses into the default branch's entry.
    h.submit(&IndexJson {
        branch: "feature".into(),
        commit: "feature-1".into(),
        ..ts.clone()
    });
    assert_eq!(
        count(
            &h.store,
            "SELECT count(*) FROM edge WHERE kind = 'contract_link'"
        ),
        2
    );
    assert_eq!(
        serde_json::to_value(h.impact(SERVICE, &ImpactOptions::default()).cross_repo).unwrap(),
        want
    );
    // The consumer's own repo has no provider contract, so nothing crosses back.
    assert!(h
        .impact("OrderService.create", &ImpactOptions::default())
        .cross_repo
        .is_empty());
}

#[test]
fn a_symbol_of_the_same_name_in_another_project_is_not_counted() {
    let h = hub();
    let his = mini_his();
    h.submit(&his);
    let g = his.graph.clone().unwrap();
    let service_id = g
        .symbols
        .iter()
        .find(|s| s.qualified == SERVICE)
        .unwrap()
        .id
        .clone();
    let mut extra = g.clone();
    for reason in ["receiver-type", "same-file"] {
        extra.edges.push(GEdge {
            src: "HIS.Tests/M02/PrescriptionTests.cs#PrescriptionTests.Save_ReturnsId".into(),
            dst: service_id.clone(),
            kind: "calls".into(),
            confidence: "high".into(),
            reason: reason.into(),
        });
    }
    h.submit_to(&with_graph(&his, extra), "other");
    assert_eq!(h.impact(SERVICE, &ImpactOptions::default()).counts, [1, 1]);
    let GraphImpactResult::Impact(other) = h.raw(SERVICE, &ImpactOptions::default(), "other")
    else {
        panic!("expected an impact in project other")
    };
    assert_eq!(other.counts[0], 2);
    assert!(
        matches!(h.raw(SERVICE, &ImpactOptions::default(), "nope"), GraphImpactResult::Empty(e) if e.reason == "project_not_found")
    );
}

#[test]
fn staleness_is_current_behind_diverged_or_unknown_for_the_four_head_cases() {
    let h = hub();
    let his = mini_his();
    let on = |branch: &str, commit: &str, ancestors: &[&str]| IndexJson {
        branch: branch.into(),
        commit: commit.into(),
        ancestors: ancestors.iter().map(|a| a.to_string()).collect(),
        ..his.clone()
    };
    h.submit(&on("main", "base", &[]));
    h.submit(&on("feature", "newer", &["base"]));
    assert_eq!(
        h.impact(SERVICE, &ImpactOptions::default()).staleness,
        "unknown"
    );
    assert_eq!(h.impact(SERVICE, &head("base")).staleness, "current");
    assert_eq!(h.impact(SERVICE, &head("newer")).staleness, "behind");
    // A head the hub never received (local commits) is unknown, not diverged.
    assert_eq!(h.impact(SERVICE, &head("elsewhere")).staleness, "unknown");
    // A known head whose ancestors lack the indexed commit has diverged.
    h.submit(&on("other-line", "side", &["unrelated"]));
    assert_eq!(h.impact(SERVICE, &head("side")).staleness, "diverged");
}

#[test]
fn a_repo_without_a_graph_makes_the_answer_a_lower_bound_and_is_named() {
    let h = hub();
    let ts = mini_ts();
    h.submit(&with_graph(&mini_his(), synth_graph(2)));
    h.submit(&IndexJson {
        graph: None,
        ..ts.clone()
    });
    let r = h.impact("Target.Run", &ImpactOptions::default());
    assert_eq!(r.counts, [2]);
    assert_eq!(r.epistemic.bound, "lower");
    assert!(r.epistemic.reasons.iter().any(|x| x.contains(&ts.repo)));
}

#[test]
fn a_target_that_lives_only_in_a_repo_without_a_graph_is_left_to_the_old_answer() {
    let h = hub();
    h.submit(&with_graph(&mini_his(), synth_graph(2)));
    h.submit(&IndexJson {
        graph: None,
        ..mini_ts()
    });
    assert!(matches!(
        h.raw("OrderService.create", &ImpactOptions::default(), "his"),
        GraphImpactResult::NoGraph
    ));
    assert!(matches!(
        h.raw("Nothing.Here", &ImpactOptions::default(), "his"),
        GraphImpactResult::NoGraph
    ));
}

#[test]
fn depth_0_is_read_as_1() {
    let h = hub();
    h.submit(&with_graph(&mini_his(), synth_graph(2)));
    assert_eq!(h.impact("Target.Run", &depth(0)).counts, [2]);
}

fn page_of(h: &Hub, target: &str, opts: ImpactReplyOptions, cursor: Option<&str>) -> Value {
    let call = Call::new("hub_impact", json!({ "project": "syn", "target": target }));
    let start = decode_cursor("hub_impact", cursor).unwrap();
    h.store
        .read(|c| impact_reply(c, "syn", target, opts, &call, start, MAX_REPLY_BYTES))
        .unwrap()
}

fn syn_hub(idx: &IndexJson) -> Hub {
    let store = store_with_projects(&[(1, "syn")]);
    let user = new_user(&store, "dev1", Role::Dev);
    let h = Hub {
        store,
        dir: tempfile::tempdir().unwrap(),
        user,
    };
    h.submit_to(idx, "syn");
    h
}

#[test]
fn a_reply_with_three_full_levels_long_names_and_every_reason_pages_under_4096_bytes_and_covers_each_symbol_once(
) {
    let long = |x: &str| format!("{x}_{}", "VeryLongSegment".repeat(4));
    let mut symbols = vec![GSymbol {
        kind: "interface".into(),
        ..gsym("t.ts#Target", "Target", "m0")
    }];
    let mut edges: Vec<GEdge> = Vec::new();
    let mut prev: Vec<String> = vec!["t.ts#Target".into()];
    for lv in 1..=3usize {
        let mut ids = Vec::new();
        for i in 0..30usize {
            let id = format!(
                "{}{i}.ts#{}.Go",
                long(&format!("l{lv}")),
                long(&format!("C{lv}x{i}"))
            );
            ids.push(id.clone());
            symbols.push(GSymbol {
                id: id.clone(),
                kind: "method".into(),
                name: format!("Go{lv}x{i}"),
                qualified: format!("{}.Go", long(&format!("C{lv}x{i}"))),
                file: id.split('#').next().unwrap().into(),
                line: 1,
                end_line: 2,
                summary: None,
                module: format!("m{}", i % 4),
            });
            let dst = &prev[if lv == 1 { 0 } else { i }];
            edges.push(GEdge {
                kind: if lv == 1 && i == 0 {
                    "injects".into()
                } else {
                    "calls".into()
                },
                ..call_edge(&id, dst)
            });
        }
        prev = ids;
    }
    let graph = Graph {
        files: vec![],
        routes: vec![],
        entities: vec![],
        flows: vec![],
        contracts: vec![],
        symbols,
        edges,
        unresolved: vec![GUnresolved {
            symbol: "t.ts#Target".into(),
            cause: "external".into(),
            count: 1,
        }],
    };
    let mut idx = common::synthetic_index();
    idx.graph = Some(graph);
    let h = syn_hub(&idx);
    let mut pages: Vec<Value> = Vec::new();
    let mut cursor: Option<String> = None;
    while pages.len() < 100 {
        let p = page_of(
            &h,
            "Target",
            ImpactReplyOptions::default(),
            cursor.as_deref(),
        );
        cursor = p
            .get("more")
            .map(|m| m["args"]["cursor"].as_str().unwrap().to_string());
        pages.push(p);
        if cursor.is_none() {
            break;
        }
    }
    assert!(pages.len() > 1);
    for p in &pages {
        assert!(serde_json::to_string(p).unwrap().len() <= 4096);
    }
    assert_eq!(
        pages[0]["epistemic"]["reasons"].as_array().unwrap().len(),
        3
    );
    let ids: Vec<&str> = pages
        .iter()
        .flat_map(|p| {
            p["levels"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|l| l["symbols"].as_array().unwrap())
        })
        .map(|s| s["ref"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 90);
    assert_eq!(
        ids.iter().collect::<std::collections::HashSet<_>>().len(),
        90
    );
}

fn plain_target() -> IndexJson {
    let mut idx = common::synthetic_index();
    idx.symbols = vec![Symbol {
        id: "T.cs#Target.Run".into(),
        kind: "method".into(),
        name: "Run".into(),
        container: Some("Target".into()),
        signature: "void Run()".into(),
        body: None,
        attributes: vec![],
        attr_args: None,
        feature: None,
        module: None,
        loc: Loc {
            file: "T.cs".into(),
            line: 1,
            end_line: None,
        },
    }];
    idx
}

#[test]
fn hub_impact_falls_back_to_the_old_answer_for_a_submission_without_a_graph() {
    let plain = syn_hub(&plain_target());
    let old = page_of(&plain, "Target.Run", ImpactReplyOptions::default(), None);
    assert!(old.get("resolution").is_some());
    assert_eq!(old["epistemic"]["bound"], "lower");
    assert!(old["levels"][0].get("endpoints").is_some());

    let mut idx = common::synthetic_index();
    idx.graph = Some(synth_graph(3));
    let graphed = syn_hub(&idx);
    let r = page_of(
        &graphed,
        "Target.Run",
        ImpactReplyOptions {
            head: Some("c1"),
            ..ImpactReplyOptions::default()
        },
        None,
    );
    assert_eq!(r["counts"], json!([3]));
    assert_eq!(r["resolution"], "by-name");
    assert_eq!(r["epistemic"]["bound"], "exact");
    assert_eq!(r["staleness"], "current");
    assert_eq!(r["levels"][0]["symbols"].as_array().unwrap().len(), 3);
    assert!(serde_json::to_string(&r).unwrap().len() <= 4096);
}

#[test]
fn hub_impact_fallback_marks_the_answer_as_not_graph_based() {
    let hub = syn_hub(&plain_target());
    let a = page_of(&hub, "Target.Run", ImpactReplyOptions::default(), None);
    assert_eq!(a["resolution"], "by-name");
    assert!(a["levels"][0].get("endpoints").is_some());
    assert_eq!(a["graph"], "absent");
    assert_eq!(a["reason"], "chưa có đồ thị");
    assert_eq!(a["epistemic"]["bound"], "lower");
    assert!(a["epistemic"]["reasons"][0]
        .as_str()
        .unwrap()
        .contains("repo chưa có đồ thị"));
    assert_eq!(a["staleness"], "unknown");
    assert!(serde_json::to_string(&a).unwrap().len() <= 4096);
    let commit: String = hub
        .store
        .read(|c| {
            Ok(
                c.query_row("SELECT \"commit\" FROM submissions LIMIT 1", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    let b = page_of(
        &hub,
        "Target.Run",
        ImpactReplyOptions {
            head: Some(&commit),
            ..ImpactReplyOptions::default()
        },
        None,
    );
    assert_eq!(b["staleness"], "current");
    assert!(serde_json::to_string(&b).unwrap().len() <= 4096);
}

#[test]
fn the_unresolved_reason_is_repo_wide_and_worded_so_absent_without_unresolved_rows() {
    let h = hub();
    h.submit(&mini_his());
    let r = h.impact(SERVICE, &ImpactOptions::default());
    assert!(r
        .epistemic
        .reasons
        .iter()
        .any(|x| x.starts_with("repo có lời gọi chưa phân giải")));
    h.store
        .write(|c| {
            Ok(c.execute(
                "UPDATE node SET attrs = json_remove(attrs, '$.unresolved')",
                [],
            )
            .map(|_| ())?)
        })
        .unwrap();
    assert!(!h
        .impact(SERVICE, &ImpactOptions::default())
        .epistemic
        .reasons
        .iter()
        .any(|x| x.contains("chưa phân giải")));
}
