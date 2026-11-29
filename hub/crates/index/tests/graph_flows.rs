//! Port of tests/engine-graph-flows.test.ts
mod common;

use common::{context_of, fixture, fixtures};
use ctxhub_core::format::{GEdge, GEntity, GRoute, GSymbol, Graph};
use ctxhub_index::entities::entity_graph;
use ctxhub_index::flows::{flows, flows_with_calls, module_of, FlowCall};
use ctxhub_index::frameworks::di::Di;
use ctxhub_index::frameworks::mediatr::Mediatr;
use ctxhub_index::frameworks::{all, route_edges, Framework};
use ctxhub_index::resolve::{graph_symbols, resolve, ParsedFiles};

fn his() -> ParsedFiles {
    context_of(
        &fixture(&fixtures().join("mini-his"))
            .into_iter()
            .filter(|(f, _)| f.ends_with(".cs"))
            .collect::<Vec<_>>(),
    )
}

/// The real chain on a C# repo: parsers, resolve, entry extractors, MediatR, DI and entities.
fn real_graph(ctx: &ParsedFiles) -> (Graph, Vec<FlowCall>) {
    let mut routes: Vec<GRoute> = Vec::new();
    for e in all() {
        if e.detect(ctx) {
            routes.extend(e.routes(ctx));
        }
    }
    let (entities, entity_edges) = entity_graph(ctx);
    let mut edges = resolve(ctx).0;
    edges.extend(Mediatr.edges(ctx));
    edges.extend(route_edges(&routes));
    edges.extend(Di.edges(ctx));
    edges.extend(entity_edges);
    let raw = ctx
        .cs
        .iter()
        .flat_map(|f| &f.raw_calls)
        .map(FlowCall::from)
        .collect();
    (
        Graph {
            symbols: graph_symbols(ctx),
            edges,
            routes,
            entities,
            ..empty()
        },
        raw,
    )
}

fn empty() -> Graph {
    Graph {
        files: vec![],
        symbols: vec![],
        edges: vec![],
        routes: vec![],
        entities: vec![],
        flows: vec![],
        unresolved: vec![],
        contracts: vec![],
    }
}

fn sym(name: &str) -> GSymbol {
    GSymbol {
        id: id(name),
        kind: "function".into(),
        name: name.into(),
        qualified: name.into(),
        file: "f.ts".into(),
        line: 1,
        end_line: 1,
        summary: None,
        module: ".".into(),
    }
}

fn id(name: &str) -> String {
    format!("f.ts#{name}")
}

fn call(a: &str, b: &str) -> GEdge {
    call_with(a, b, "high")
}

fn call_with(a: &str, b: &str, confidence: &str) -> GEdge {
    let reason = if confidence == "high" {
        "same-file"
    } else {
        "name-unique-guess"
    };
    GEdge {
        src: id(a),
        dst: id(b),
        kind: "calls".into(),
        confidence: confidence.into(),
        reason: reason.into(),
    }
}

fn names(steps: &[String]) -> Vec<String> {
    steps
        .iter()
        .map(|s| s.split('#').nth(1).unwrap().to_string())
        .collect()
}

fn name1(step: &str) -> String {
    step.split('#').nth(1).unwrap().to_string()
}

/// Symbols named in the edges, plus a route for each entry given.
fn graph_of(edges: Vec<GEdge>, entries: &[&str]) -> Graph {
    let mut all: Vec<String> = entries.iter().map(|s| s.to_string()).collect();
    for e in &edges {
        for n in [&e.src, &e.dst] {
            if let Some(name) = n.strip_prefix("f.ts#") {
                if !all.iter().any(|a| a == name) {
                    all.push(name.to_string());
                }
            }
        }
    }
    Graph {
        symbols: all.iter().map(|n| sym(n)).collect(),
        edges,
        routes: entries
            .iter()
            .map(|n| GRoute {
                verb: "GET".into(),
                path: format!("/{n}"),
                handler: id(n),
                framework: "express".into(),
            })
            .collect(),
        ..empty()
    }
}

fn chains(g: &Graph) -> Vec<Vec<String>> {
    flows(g).iter().map(|f| names(&f.steps)).collect()
}

fn v(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn the_real_chain_on_mini_his_reaches_m02_prescription_from_the_command_handler_through_high_confidence_calls(
) {
    let ctx = his();
    let (g, _) = real_graph(&ctx);
    let handle = "HIS.Server/Features/Command/M02/M02F00720Commands.cs#M02F00720Commands.CUPrescriptionHandler.Handle";
    let save = "HIS.Server/Service/M02/M02F00720Service.cs#M02F00720Service.Save";
    let want = GEdge {
        src: handle.into(),
        dst: save.into(),
        kind: "calls".into(),
        confidence: "high".into(),
        reason: "interface-fanout".into(),
    };
    assert!(g.edges.contains(&want));
    assert!(g
        .edges
        .iter()
        .any(|e| e.src == save && e.kind == "uses_entity"));
}

#[test]
fn the_prescription_controller_flow_in_mini_his_runs_from_the_endpoint_handler_to_m02_prescription_and_is_a_data_flow(
) {
    let ctx = his();
    let (g, raw) = real_graph(&ctx);
    let found = flows_with_calls(&g, &raw);
    let handler =
        "HIS.API/Controllers/M02/M02F00720Controller.cs#M02F00720Controller.CUPrescription";
    let entity = "HIS.Core/EntityFramework/Entity/M02/M02_Prescription.cs#M02_Prescription";
    assert!(g.routes.iter().any(|r| r.handler == handler));
    let flow = found
        .iter()
        .find(|f| f.entry == handler && f.kind == "data")
        .expect("a data flow");
    assert_eq!(flow.steps[0], handler);
    assert!(g
        .edges
        .iter()
        .any(|e| e.src == flow.terminal && e.dst == entity && e.kind == "uses_entity"));
    assert_eq!(
        flow.terminal,
        "HIS.Server/Service/M02/M02F00720Service.cs#M02F00720Service.Save"
    );
}

#[test]
fn chains_shorter_than_3_steps_are_dropped() {
    assert!(flows(&graph_of(vec![call("a", "b")], &["a"])).is_empty());
    assert_eq!(
        chains(&graph_of(vec![call("a", "b"), call("b", "c")], &["a"])),
        vec![v(&["a", "b", "c"])]
    );
}

#[test]
fn depth_stops_at_10_and_branching_at_4() {
    let chain: Vec<GEdge> = (0..14)
        .map(|i| call(&format!("n{i}"), &format!("n{}", i + 1)))
        .collect();
    let deep = flows(&graph_of(chain, &["n0"]));
    assert_eq!(deep.len(), 1);
    assert_eq!(deep[0].steps.len(), 10);
    assert_eq!(name1(&deep[0].steps[9]), "n9");

    let fan: Vec<GEdge> = ["b1", "b2", "b3", "b4", "b5", "b6"]
        .iter()
        .flat_map(|b| [call("a", b), call(b, &format!("{b}x"))])
        .collect();
    let mut seconds: Vec<String> = flows(&graph_of(fan, &["a"]))
        .iter()
        .map(|f| name1(&f.steps[1]))
        .collect();
    seconds.sort();
    assert_eq!(seconds, v(&["b1", "b2", "b3", "b4"]));
}

#[test]
fn a_low_confidence_edge_is_never_followed() {
    let g = graph_of(
        vec![call("a", "b"), call_with("b", "c", "low"), call("b", "d")],
        &["a"],
    );
    assert_eq!(chains(&g), vec![v(&["a", "b", "d"])]);
}

#[test]
fn a_cycle_does_not_loop() {
    let g = graph_of(
        vec![
            call("a", "b"),
            call("b", "c"),
            call("c", "a"),
            call("c", "d"),
        ],
        &["a"],
    );
    assert_eq!(chains(&g), vec![v(&["a", "b", "c", "d"])]);
}

#[test]
fn a_symbol_with_three_callees_and_no_caller_is_an_entry_a_called_one_is_not() {
    let edges = vec![
        call("hub", "x"),
        call("hub", "y"),
        call("hub", "z"),
        call("x", "x2"),
        call("y", "y2"),
        call("z", "z2"),
    ];
    let entries: std::collections::BTreeSet<String> = flows(&graph_of(edges, &[]))
        .iter()
        .map(|f| name1(&f.entry))
        .collect();
    assert_eq!(
        entries,
        std::collections::BTreeSet::from(["hub".to_string()])
    );
}

#[test]
fn one_utility_called_everywhere_does_not_take_every_slot() {
    let edges: Vec<GEdge> = ["m1", "m2", "m3", "m4"]
        .iter()
        .flat_map(|m| {
            [
                call("a", m),
                call(m, "util"),
                call(m, &format!("{m}p")),
                call(m, &format!("{m}q")),
            ]
        })
        .collect();
    let found = flows(&graph_of(edges, &["a"]));
    assert_eq!(found.len(), 8);
    assert_eq!(
        found
            .iter()
            .filter(|f| name1(&f.terminal) == "util")
            .count(),
        1
    );
}

fn raw(from: &str, callee: &str, receiver: Option<&str>, receiver_type: Option<&str>) -> FlowCall {
    FlowCall {
        from: id(from),
        callee: callee.into(),
        receiver: receiver.map(String::from),
        receiver_type: receiver_type.map(String::from),
    }
}

#[test]
fn data_http_and_queue_flows_come_before_leaf_flows() {
    let edges = vec![
        call("a", "b"),
        call("b", "leaf1"),
        call("b", "ent"),
        call("b", "web"),
        call("b", "q"),
    ];
    let mut g = graph_of(edges, &["a"]);
    g.entities = vec![GEntity {
        id: "e#E".into(),
        name: "E".into(),
        table: None,
        file: "e.cs".into(),
        line: 1,
    }];
    g.edges.push(GEdge {
        src: id("ent"),
        dst: "e#E".into(),
        kind: "uses_entity".into(),
        confidence: "low".into(),
        reason: "name-unique-guess".into(),
    });
    let calls = [
        raw("web", "fetch", None, None),
        raw("q", "publish", Some("this.bus"), Some("IMessageBus")),
        raw("leaf1", "Send", Some("_mediator"), Some("IMediator")),
    ];
    let got: Vec<(String, String)> = flows_with_calls(&g, &calls)
        .iter()
        .map(|f| (name1(&f.terminal), f.kind.clone()))
        .collect();
    let want: Vec<(String, String)> = [
        ("ent", "data"),
        ("web", "http"),
        ("q", "queue"),
        ("leaf1", "leaf"),
    ]
    .iter()
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .collect();
    assert_eq!(got, want);
}

#[test]
fn http_is_recognised_by_the_raw_call_axios_httpclient_and_its_async_methods() {
    let edges = vec![
        call("a", "b"),
        call("b", "c1"),
        call("b", "c2"),
        call("b", "c3"),
    ];
    let calls = [
        raw("c1", "get", Some("axios"), None),
        raw("c2", "GetAsync", Some("_client"), Some("HttpClient")),
        raw("c3", "run", Some("svc"), Some("Runner")),
    ];
    let got: std::collections::BTreeMap<String, String> =
        flows_with_calls(&graph_of(edges, &["a"]), &calls)
            .iter()
            .map(|f| (name1(&f.terminal), f.kind.clone()))
            .collect();
    let want: std::collections::BTreeMap<String, String> =
        [("c1", "http"), ("c2", "http"), ("c3", "leaf")]
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect();
    assert_eq!(got, want);
}

#[test]
fn flow_ids_are_stable_across_two_runs() {
    let g = graph_of(vec![call("a", "b"), call("b", "c"), call("b", "d")], &["a"]);
    let first = flows(&g);
    let mut reversed = g.clone();
    reversed.edges.reverse();
    let second = flows(&reversed);
    let ids = |f: &[ctxhub_core::format::GFlow]| f.iter().map(|x| x.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&first), ids(&second));
    // the id the Bun indexer gives the chain a, b, c from entry a
    assert_eq!(
        first
            .iter()
            .find(|f| names(&f.steps) == v(&["a", "b", "c"]))
            .unwrap()
            .id,
        "6518c705370c"
    );
    assert_eq!(
        first
            .iter()
            .map(|f| f.id.clone())
            .collect::<std::collections::HashSet<_>>()
            .len(),
        first.len()
    );
    assert!(
        first[0].id.len() == 12
            && first[0]
                .id
                .chars()
                .all(|c| matches!(c, '0'..='9' | 'a'..='f'))
    );
}

fn uses_entity(n: &str) -> GEdge {
    GEdge {
        src: id(n),
        dst: "e.ts#Ent".into(),
        kind: "uses_entity".into(),
        confidence: "high".into(),
        reason: "same-file".into(),
    }
}

#[test]
fn a_data_step_that_calls_further_on_still_gets_a_data_flow() {
    let edges = vec![
        call("ctl", "handler"),
        call("handler", "save"),
        call("save", "toEntity"),
        uses_entity("save"),
    ];
    let found = flows(&graph_of(edges, &["ctl"]));
    let data = found
        .iter()
        .find(|f| f.kind == "data")
        .expect("a data flow");
    assert_eq!(names(&data.steps), v(&["ctl", "handler", "save"]));
    assert!(found
        .iter()
        .any(|f| names(&f.steps).join(",") == "ctl,handler,save,toEntity" && f.kind == "leaf"));
}

#[test]
fn the_branch_cap_ranks_data_http_and_queue_callees_ahead_of_alphabetical_order() {
    let mut edges: Vec<GEdge> = ["audit", "cache", "log", "map", "repoSave"]
        .iter()
        .flat_map(|c| [call("h", c), call(c, &format!("{c}X"))])
        .collect();
    edges.insert(0, call("ctl", "h"));
    edges.push(uses_entity("repoSave"));
    let found = flows(&graph_of(edges, &["ctl"]));
    let second: std::collections::HashSet<String> =
        found.iter().map(|f| name1(&f.steps[2])).collect();
    assert!(second.contains("repoSave"));
    assert_eq!(second.len(), 4);
    assert!(found
        .iter()
        .any(|f| name1(&f.steps[2]) == "repoSave" && f.kind == "data"));
}

#[test]
fn an_http_client_get_async_call_without_a_receiver_type_is_http() {
    let g = graph_of(vec![call("a", "b"), call("b", "c")], &["a"]);
    let kinds: Vec<String> =
        flows_with_calls(&g, &[raw("c", "GetAsync", Some("_httpClient"), None)])
            .iter()
            .map(|f| f.kind.clone())
            .collect();
    assert_eq!(kinds, v(&["http"]));
}

#[test]
fn the_module_of_a_c_sharp_file_is_its_namespace_and_of_a_ts_file_its_folder() {
    assert_eq!(
        module_of(
            "HIS.API/Controllers/M02/M02F00720Controller.cs",
            Some("HIS.API.Controllers.M02")
        ),
        "HIS.API.Controllers.M02"
    );
    assert_eq!(
        module_of("src/services/order-service.ts", None),
        "src/services"
    );
    assert_eq!(module_of("index.ts", None), ".");
}

fn run(sources: &[(&str, &str)]) -> Vec<GEdge> {
    Mediatr.edges(&context_of(sources))
}

fn caller(arg: &str) -> String {
    format!("class C {{ IMediator _m; void Go() {{ _m.Send({arg}); }} }}")
}

#[test]
fn send_new_outer_req_reaches_the_handle_of_the_class_whose_first_parameter_is_req() {
    let edges = run(&[
        ("c.cs", &caller("new Cmds.Save(1)")),
        (
            "h.cs",
            "static class Cmds {\n  record Save(int Id);\n  class Writer {\n    Task Handle(Save r, CancellationToken ct) { return null; }\n  }\n  class Other {\n    Task Handle(Get r) { return null; }\n  }\n}",
        ),
    ]);
    let want = GEdge {
        src: "c.cs#C.Go".into(),
        dst: "h.cs#Cmds.Writer.Handle".into(),
        kind: "calls".into(),
        confidence: "high".into(),
        reason: "convention".into(),
    };
    assert_eq!(edges, vec![want]);
}

#[test]
fn a_handler_found_only_by_the_name_req_handler_is_the_fallback() {
    let edges = run(&[
        ("c.cs", &caller("new Save(1)")),
        (
            "h.cs",
            "class SaveHandler {\n  Task Handle(object r) { return null; }\n}",
        ),
    ]);
    assert_eq!(
        edges.iter().map(|e| e.dst.clone()).collect::<Vec<_>>(),
        v(&["h.cs#SaveHandler.Handle"])
    );
}

#[test]
fn two_handlers_for_the_same_request_give_no_edge() {
    let edges = run(&[
        ("c.cs", &caller("new Save(1)")),
        ("h.cs", "class A {\n  Task Handle(Save r) { return null; }\n}\nclass B {\n  Task Handle(Save r) { return null; }\n}"),
    ]);
    assert!(edges.is_empty());
}

#[test]
fn an_argument_that_is_not_a_new_expression_gives_no_edge() {
    let edges = run(&[
        ("c.cs", &caller("cmd")),
        (
            "h.cs",
            "class SaveHandler {\n  Task Handle(Save r) { return null; }\n}",
        ),
    ]);
    assert!(edges.is_empty());
}
