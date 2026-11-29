//! Port of tests/server-read-caps.test.ts. Not here: "a small state is byte-for-byte what GET /api/state returns" (the HTTP route, Task 16). In
//! "every read tool is still marked read-only" the annotations are read from the tool table that /mcp serves (`mcp::tools`, checked against the Bun
//! answer in mcp_transport.rs). The large hubs are shared by the tests that read them, one at a time.
mod common;

use common::{bytes, pages_of, synthetic_graph, synthetic_hub, Hub, HubOptions, SessionOptions};
use ctxhub_server::mcp::hub_tool::HubMode;
use ctxhub_server::mcp::reply::{page_object, Call, MAX_REPLY_BYTES};
use ctxhub_server::mcp::tool_calls::{TOOL_NAMES, WRITING_TOOLS};
use ctxhub_store::queries::code::list_features;
use ctxhub_store::queries::common::Answer;
use ctxhub_store::queries::flows::{find_flows, FlowOptions};
use ctxhub_store::queries::graph_impact::{graph_impact, GraphImpactResult, ImpactOptions};
use ctxhub_store::queries::history::{list_projects, timeline, TimelineFilter};
use ctxhub_store::queries::memory::file_history;
use ctxhub_store::queries::search::{search, SearchKind, SearchOptions};
use ctxhub_store::repos::{enroll_repo, RepoConfig};
use serde_json::{json, Value};
use std::sync::{Mutex, MutexGuard, OnceLock};

const TARGET_ID: &str = "Target.cs#Target.Run";
const BODY: &str = "public void Run() { /* BODY-MARK */ }";

fn target() -> Value {
    json!({ "id": TARGET_ID, "kind": "method", "name": "Run", "container": "Target", "signature": "void Run()", "body": BODY, "attributes": [], "loc": { "file": "Target.cs", "line": 7 } })
}

fn callers(n: usize) -> Vec<Value> {
    (0..n)
        .map(|i| json!({ "id": format!("Svc{i}.cs#Svc{i}.Call"), "kind": "method", "name": "Call", "container": format!("Svc{i}"), "signature": "void Call()", "attributes": [], "loc": { "file": format!("Svc{i}.cs"), "line": 3 } }))
        .collect()
}

fn calls_to(n: usize) -> Vec<Value> {
    (0..n).map(|i| json!({ "from": format!("Svc{i}.cs#Svc{i}.Call"), "to": TARGET_ID, "resolution": "by-name" })).collect()
}

fn endpoints_of(n: usize) -> Vec<Value> {
    (0..n)
        .map(|i| json!({ "verb": "GET", "route": format!("api/svc{i}"), "controller": format!("Svc{i}"), "method": "Call", "feature": "M01F00001", "loc": { "file": format!("Svc{i}.cs"), "line": 3 } }))
        .collect()
}

fn big_file_symbols(n: usize) -> Vec<Value> {
    (0..n)
        .map(|i| json!({ "id": format!("Big.cs#Big.Member{i}"), "kind": "method", "name": format!("Member{i}"), "container": "Big", "signature": format!("void Member{i}()"), "attributes": [], "loc": { "file": "Big.cs", "line": i + 1 } }))
        .collect()
}

fn long_note(tag: &str, size: usize, fill: &str) -> Value {
    json!({
        "project": "syn", "repo": "synthetic", "branch": "main", "commit": "c1", "session_id": format!("s-{tag}"),
        "refs": { "files": ["Big.cs"], "symbols": [], "features": [], "tickets": [] },
        "sections": { "doing": format!("{tag} {}", fill.repeat(size)), "done": "d", "decisions": "d", "abandoned": "a", "pointers": "p", "next": "n" },
    })
}

fn with(mut base: Value, extra: Value) -> Value {
    for (k, v) in extra.as_object().unwrap() {
        base[k] = v.clone();
    }
    base
}

fn items_of(data: &Value, keys: &[&str]) -> Vec<Value> {
    if keys.is_empty() {
        return if data.is_array() {
            data.as_array().unwrap().clone()
        } else {
            data["items"].as_array().cloned().unwrap_or_default()
        };
    }
    keys.iter()
        .flat_map(|k| data[*k].as_array().cloned().unwrap_or_default())
        .collect()
}

fn ids_of(pages: &[common::Out], list: &str, field: &str) -> Vec<String> {
    pages
        .iter()
        .flat_map(|p| {
            p.data[list]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c[field].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn unique(v: &[String]) -> usize {
    let mut u = v.to_vec();
    u.sort();
    u.dedup();
    u.len()
}

// ---- hub_symbol and hub_impact reply cap ----

#[test]
fn a_symbol_with_200_callers_is_answered_in_pages_under_4096_bytes_that_cover_each_caller_once() {
    let mut symbols = vec![target()];
    symbols.extend(callers(200));
    let hub = synthetic_hub(HubOptions {
        index: json!({ "symbols": symbols, "calls": calls_to(200) }),
        ..Default::default()
    });
    let pages = pages_of(
        &hub,
        "hub_symbol",
        json!({ "project": "syn", "name": "Target.Run" }),
    );
    assert!(pages.len() > 1);
    for p in &pages {
        assert!(p.text.len() <= MAX_REPLY_BYTES);
        assert_eq!(p.data["symbol"]["name"], "Run");
    }
    let ids = ids_of(&pages, "callers", "id");
    assert_eq!(ids.len(), 200);
    assert_eq!(unique(&ids), 200);
    for c in pages
        .iter()
        .flat_map(|p| p.data["callers"].as_array().unwrap().clone())
    {
        assert!(c["ref"].is_string());
        assert!(c["at"].is_string());
        assert!(c.get("source").is_none());
    }
}

#[test]
fn an_ambiguous_name_with_many_candidates_is_paged_and_keeps_reason_ambiguous_on_each_page() {
    let dups: Vec<Value> = (0..120)
        .map(|i| json!({ "id": format!("Dup{i}.cs#Dup{i}.Same"), "kind": "method", "name": "Same", "container": format!("Dup{i}"), "signature": "void Same()", "attributes": [], "loc": { "file": format!("Dup{i}.cs"), "line": 2 } }))
        .collect();
    let hub = synthetic_hub(HubOptions {
        index: json!({ "symbols": dups }),
        ..Default::default()
    });
    let pages = pages_of(
        &hub,
        "hub_symbol",
        json!({ "project": "syn", "name": "Same" }),
    );
    assert!(pages.len() > 1);
    for p in &pages {
        assert_eq!(p.data["reason"], "ambiguous");
        assert!(p.text.len() <= MAX_REPLY_BYTES);
    }
    let ids = ids_of(&pages, "candidates", "id");
    assert_eq!((unique(&ids), ids.len()), (120, 120));
    assert!(pages[0].data["candidates"][0]["ref"].is_string());
}

#[test]
fn impact_pages_keep_target_and_resolution_and_cover_each_levels_symbols_once() {
    let mut symbols = vec![target()];
    symbols.extend(callers(150));
    let hub = synthetic_hub(HubOptions {
        index: json!({ "symbols": symbols, "calls": calls_to(150), "endpoints": endpoints_of(150) }),
        ..Default::default()
    });
    let pages = pages_of(
        &hub,
        "hub_impact",
        json!({ "project": "syn", "target": "Target.Run", "depth": 1 }),
    );
    assert!(pages.len() > 1);
    for p in &pages {
        assert_eq!(p.data["target"], "Target.Run");
        assert_eq!(p.data["resolution"], "by-name");
        assert!(p.text.len() <= MAX_REPLY_BYTES);
        let depths: Vec<i64> = p.data["levels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["depth"].as_i64().unwrap())
            .collect();
        assert_eq!(depths, [0, 1]);
    }
    let at = |depth: usize, key: &str| -> Vec<Value> {
        pages
            .iter()
            .flat_map(|p| p.data["levels"][depth][key].as_array().unwrap().clone())
            .collect()
    };
    assert_eq!(
        at(0, "symbols")
            .iter()
            .map(|s| s["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [TARGET_ID]
    );
    let ids: Vec<String> = at(1, "symbols")
        .iter()
        .map(|s| s["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!((ids.len(), unique(&ids)), (150, 150));
    let routes: Vec<String> = at(1, "endpoints")
        .iter()
        .map(|e| e["route"].as_str().unwrap().to_string())
        .collect();
    assert_eq!((routes.len(), unique(&routes)), (150, 150));
    for e in at(1, "endpoints") {
        assert!(e["ref"].is_string() && e["at"].is_string());
        assert!(e.get("source").is_none());
    }
}

#[test]
fn a_small_answer_has_no_more_key() {
    let mut symbols = vec![target()];
    symbols.extend(callers(3));
    let hub = synthetic_hub(HubOptions {
        index: json!({ "symbols": symbols, "calls": calls_to(3) }),
        ..Default::default()
    });
    let s = hub.call(
        "hub_symbol",
        json!({ "project": "syn", "name": "Target.Run" }),
    );
    assert!(s.data.get("more").is_none());
    assert_eq!(s.data["callers"].as_array().unwrap().len(), 3);
    let i = hub.call(
        "hub_impact",
        json!({ "project": "syn", "target": "Target.Run", "depth": 1 }),
    );
    assert!(i.data.get("more").is_none());
    assert_eq!(i.data["levels"][1]["symbols"].as_array().unwrap().len(), 3);
}

#[test]
fn the_symbol_body_is_fetched_with_hub_get_by_its_ref() {
    let hub = synthetic_hub(HubOptions {
        index: json!({ "symbols": [target()] }),
        ..Default::default()
    });
    let s = hub.call(
        "hub_symbol",
        json!({ "project": "syn", "name": "Target.Run" }),
    );
    assert!(!s.text.contains("BODY-MARK"));
    assert!(s.data.get("source").is_none());
    assert!(s.data["symbol"].get("source").is_none());
    let got = hub.call("hub_get", json!({ "ref": s.data["symbol"]["ref"] }));
    assert!(!got.is_error);
    assert!(got.data["text"].as_str().unwrap().contains("BODY-MARK"));
}

// ---- hub_timeline, hub_state and hub_file reply cap ----

#[test]
fn a_state_with_three_long_notes_comes_in_pages_and_no_note_is_cut_unless_it_alone_exceeds_the_cap()
{
    let hub = synthetic_hub(HubOptions::default());
    for t in ["a", "b", "c"] {
        hub.call("hub_note", long_note(t, 1500, "x"));
    }
    let pages = pages_of(
        &hub,
        "hub_state",
        json!({ "project": "syn", "repo": "synthetic", "branch": "main" }),
    );
    assert!(pages.len() > 1);
    for p in &pages {
        assert!(p.text.len() <= MAX_REPLY_BYTES);
        assert!(p.data.get("truncated").is_none());
        assert_eq!(p.data["repo"], "synthetic");
    }
    let notes: Vec<Value> = pages
        .iter()
        .flat_map(|p| p.data["notes"].as_array().unwrap().clone())
        .collect();
    assert_eq!(notes.len(), 3);
    let mut ids: Vec<i64> = notes.iter().map(|n| n["id"].as_i64().unwrap()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 3);
    for n in &notes {
        assert!(n["sections"]["doing"].as_str().unwrap().chars().count() > 1500);
    }
}

#[test]
fn one_note_larger_than_the_cap_comes_alone_marked_truncated() {
    let hub = synthetic_hub(HubOptions::default());
    hub.call("hub_note", long_note("huge", 1900, "ế"));
    let r = hub.call(
        "hub_state",
        json!({ "project": "syn", "repo": "synthetic", "branch": "main" }),
    );
    assert!(r.text.len() <= MAX_REPLY_BYTES);
    assert_eq!(r.data["truncated"], true);
    assert_eq!(r.data["notes"].as_array().unwrap().len(), 1);
    assert!(r.data["notes"][0]["sections"]["doing"]
        .as_str()
        .unwrap()
        .starts_with("huge ế"));
}

#[test]
fn a_timeline_cursor_continues_from_submissions_into_commits_without_repeating() {
    let commits: Vec<Value> = (0..40)
        .map(|i| json!({ "hash": format!("h{i:03}"), "date": format!("2026-10-{:02}T00:00:00Z", (i % 28) + 1), "author": "An", "message": format!("commit message number {i} with some padding text"), "features": [], "jira": [], "files": ["Big.cs"] }))
        .collect();
    let hub = synthetic_hub(HubOptions {
        index: json!({ "commits": commits }),
        ..Default::default()
    });
    for i in 0..30 {
        hub.call(
            "hub_note",
            with(
                long_note(&format!("n{i}"), 60, "x"),
                json!({ "session_id": format!("sess-{i}") }),
            ),
        );
    }
    let pages = pages_of(&hub, "hub_timeline", json!({ "project": "syn" }));
    assert!(pages.len() > 1);
    for p in &pages {
        assert!(p.text.len() <= MAX_REPLY_BYTES);
    }
    let subs: Vec<String> = pages
        .iter()
        .flat_map(|p| {
            p.data["submissions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s["id"].to_string())
                .collect::<Vec<_>>()
        })
        .collect();
    let hashes = ids_of(&pages, "commits", "hash");
    assert_eq!(subs.len(), 31); // 30 notes and the code index
    assert_eq!(unique(&subs), subs.len());
    assert_eq!(hashes.len(), 40);
    assert_eq!(unique(&hashes), 40);
    assert!(pages
        .iter()
        .any(|p| !p.data["submissions"].as_array().unwrap().is_empty()
            && !p.data["commits"].as_array().unwrap().is_empty()));
}

#[test]
fn hub_file_pages_its_commits_and_symbols() {
    let commits: Vec<Value> = (0..10)
        .map(|i| json!({ "hash": format!("f{i}"), "date": format!("2026-10-0{i}T00:00:00Z"), "author": "An", "message": "m".repeat(200), "features": [], "jira": [], "files": ["Big.cs"] }))
        .collect();
    let hub = synthetic_hub(HubOptions {
        index: json!({ "commits": commits, "symbols": big_file_symbols(150) }),
        ..Default::default()
    });
    let pages = pages_of(
        &hub,
        "hub_file",
        json!({ "project": "syn", "repo": "synthetic", "path": "Big.cs" }),
    );
    assert!(pages.len() > 1);
    for p in &pages {
        assert!(p.text.len() <= MAX_REPLY_BYTES);
        assert_eq!(p.data["path"], "Big.cs");
    }
    assert_eq!(
        pages
            .iter()
            .map(|p| p.data["commits"].as_array().unwrap().len())
            .sum::<usize>(),
        10
    );
    let names = ids_of(&pages, "symbols", "name");
    assert_eq!((names.len(), unique(&names)), (150, 150));
}

#[test]
fn every_page_of_the_three_tools_is_at_most_4096_bytes() {
    let hub = synthetic_hub(HubOptions {
        index: json!({ "symbols": big_file_symbols(200) }),
        ..Default::default()
    });
    for i in 0..40 {
        hub.call(
            "hub_note",
            with(
                long_note(&format!("e{i}"), 1900, "x"),
                json!({ "session_id": format!("e-{i}") }),
            ),
        );
    }
    let runs = [
        ("hub_timeline", json!({ "project": "syn" })),
        (
            "hub_state",
            json!({ "project": "syn", "repo": "synthetic", "branch": "main" }),
        ),
        (
            "hub_file",
            json!({ "project": "syn", "repo": "synthetic", "path": "Big.cs" }),
        ),
    ];
    for (name, args) in runs {
        let pages = pages_of(&hub, name, args);
        assert!(pages.len() > 1, "{name}");
        for p in &pages {
            assert!(p.text.len() <= MAX_REPLY_BYTES, "{name}");
        }
    }
}

// ---- Cross-tool checks on one large hub ----

const OLD_TOOLS: [&str; 13] = [
    "hub_projects",
    "hub_features",
    "hub_search",
    "hub_feature",
    "hub_symbol",
    "hub_impact",
    "hub_timeline",
    "hub_get",
    "hub_state",
    "hub_file",
    "hub_note",
    "hub_submit",
    "hub_submit_document",
];
const LONG_BODY_FILE: &str = "Long.cs";

fn long_body() -> String {
    (0..300)
        .map(|i| format!("    var line{i} = Compute({i}); // LONGBODY-LINE-{i}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn long_symbols() -> Vec<Value> {
    vec![
        json!({ "id": "Long.cs#Long.Body", "kind": "method", "name": "Body", "container": "Long", "signature": "void Body()", "body": long_body(), "attributes": [], "loc": { "file": LONG_BODY_FILE, "line": 1 } }),
        json!({ "id": "Wide.cs#Wide.Line", "kind": "method", "name": "Line", "container": "Wide", "signature": "void Line()", "body": "w".repeat(9000), "attributes": [], "loc": { "file": "Wide.cs", "line": 1 } }),
    ]
}

fn docs() -> Vec<Value> {
    (0..60)
        .map(|i| {
            json!({
                "file": format!("docs/spec{i}.md"), "heading": format!("Kê đơn thuốc phần {i}"),
                "text": format!("Quy trình kê đơn thuốc ngoại trú bước {i}. {}", "Bác sĩ chọn thuốc và liều dùng. ".repeat(20)),
                "features": ["M01F00001"], "loc": { "file": format!("docs/spec{i}.md"), "line": 1 },
            })
        })
        .collect()
}

fn hub_commits() -> Vec<Value> {
    (0..60)
        .map(|i| {
            json!({
                "hash": format!("c{i:03}"), "date": format!("2026-10-{:02}T00:00:00Z", (i % 28) + 1), "author": "An",
                "message": format!("commit {i} kê đơn {}", "m".repeat(120)), "features": ["M01F00001"], "jira": [], "files": ["Big.cs"],
            })
        })
        .collect()
}

fn named_features(n: usize) -> Vec<Value> {
    (0..n).map(|i| json!({ "code": format!("M01F{:05}", i + 1), "module": "M01", "name": format!("Tính năng kê đơn {}", i + 1), "files": [format!("F{}.cs", i + 1)] })).collect()
}

/// Many features, repos, branches, projects, notes, a symbol with 150 callers and 150 endpoints: every list is longer than one page.
fn build_large() -> Hub {
    let mut symbols = vec![target()];
    symbols.extend(callers(150));
    symbols.extend(big_file_symbols(80));
    symbols.extend(long_symbols());
    let hub = synthetic_hub(HubOptions {
        features: 120,
        endpoints_per_feature: 2,
        repos: 1,
        branches_per_repo: 25,
        index: json!({ "symbols": symbols, "calls": calls_to(150), "endpoints": endpoints_of(150), "docs": docs(), "commits": hub_commits(), "features": named_features(120) }),
        sessions: None,
    });
    for p in 0..150 {
        hub.store
            .write(|c| {
                Ok(c.execute(
                    "INSERT INTO projects(slug, name, default_branch) VALUES (?1, ?2, 'main')",
                    rusqlite::params![format!("proj-{p:03}"), format!("Dự án số {p}")],
                )?)
            })
            .unwrap();
    }
    for i in 0..12 {
        hub.call(
            "hub_note",
            with(
                long_note(&format!("big{i}"), 1500, "x"),
                json!({ "session_id": format!("big-{i}") }),
            ),
        );
    }
    hub
}

/// The large hub, shared; the guard keeps one test at a time on it (a test that clears the tool log must not see another's calls).
fn large() -> MutexGuard<'static, Hub> {
    static LARGE: OnceLock<Mutex<Hub>> = OnceLock::new();
    LARGE
        .get_or_init(|| Mutex::new(build_large()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

struct ListCase {
    name: &'static str,
    args: Value,
    keys: Vec<&'static str>,
}

fn list_cases() -> Vec<ListCase> {
    let case = |name, args, keys: Vec<&'static str>| ListCase { name, args, keys };
    vec![
        case("hub_projects", json!({}), vec![]),
        case("hub_projects", json!({ "repo": "synthetic" }), vec![]),
        case("hub_features", json!({ "project": "syn" }), vec![]),
        case(
            "hub_search",
            json!({ "project": "syn", "query": "kê đơn thuốc" }),
            vec![],
        ),
        case(
            "hub_feature",
            json!({ "project": "syn", "code": "M01F00001" }),
            vec!["endpoints"],
        ),
        case(
            "hub_feature",
            json!({ "project": "syn", "code": "M01F00001", "section": "docs" }),
            vec![],
        ),
        case(
            "hub_symbol",
            json!({ "project": "syn", "name": "Target.Run" }),
            vec!["callers"],
        ),
        case(
            "hub_timeline",
            json!({ "project": "syn" }),
            vec!["submissions", "commits"],
        ),
        case(
            "hub_state",
            json!({ "project": "syn", "repo": "synthetic", "branch": "main" }),
            vec!["notes"],
        ),
        case(
            "hub_file",
            json!({ "project": "syn", "repo": "synthetic", "path": "Big.cs" }),
            vec!["commits", "symbols"],
        ),
    ]
}

/// How many items the whole answer of a list case holds, when the test knows it.
fn expected_items(hub: &Hub, c: &ListCase) -> Option<usize> {
    hub.store
        .read(|cn| {
            Ok(
                match (
                    c.name,
                    c.args.get("repo").is_some(),
                    c.args.get("path").is_some(),
                ) {
                    ("hub_projects", false, _) => Some(list_projects(cn)?.len()),
                    ("hub_features", ..) => match list_features(cn, "syn", None, None, None)? {
                        Answer::Found(l) => Some(l.len()),
                        Answer::Empty(_) => None,
                    },
                    ("hub_symbol", ..) => Some(150),
                    ("hub_state", ..) => Some(3),
                    ("hub_file", ..) => match file_history(cn, "syn", "synthetic", "Big.cs")? {
                        Answer::Found(v) => Some(v.commits.len() + v.symbols.len()),
                        Answer::Empty(_) => None,
                    },
                    _ => None,
                },
            )
        })
        .unwrap()
}

#[test]
fn every_read_tool_on_a_large_synthetic_hub_answers_within_4096_bytes_first_page_and_following_pages(
) {
    let hub = large();
    let mut cases: Vec<(&str, Value)> =
        list_cases().into_iter().map(|c| (c.name, c.args)).collect();
    cases.push((
        "hub_impact",
        json!({ "project": "syn", "target": "Target.Run", "depth": 2 }),
    ));
    cases.push((
        "hub_symbol",
        json!({ "project": "syn", "name": "Big.Member1" }),
    ));
    for (name, args) in cases {
        let pages = pages_of(&hub, name, args);
        assert!(!pages.is_empty(), "{name}");
        for p in &pages {
            assert!(p.text.len() <= MAX_REPLY_BYTES, "{name}: {}", p.text.len());
        }
    }
    // hub_get: a symbol body of 300 lines and a single 9000-byte line
    for symbol_name in ["Long.Body", "Wide.Line"] {
        let sym = hub.call(
            "hub_symbol",
            json!({ "project": "syn", "name": symbol_name }),
        );
        let pages = pages_of(&hub, "hub_get", json!({ "ref": sym.data["symbol"]["ref"] }));
        assert!(pages.len() >= if symbol_name == "Long.Body" { 2 } else { 1 });
        for p in &pages {
            assert!(p.text.len() <= MAX_REPLY_BYTES);
        }
    }
    // an unknown reference answers small too
    let missing = hub.call("hub_get", json!({ "ref": "c.1.0.AAAA" }));
    assert!(missing.text.len() <= MAX_REPLY_BYTES);
}

#[test]
fn following_more_from_the_first_page_to_the_last_visits_every_item_once() {
    let hub = large();
    for c in list_cases() {
        let label = format!("{} {}", c.name, c.args);
        let pages = pages_of(&hub, c.name, c.args.clone());
        let items: Vec<Value> = pages
            .iter()
            .flat_map(|p| items_of(&p.data, &c.keys))
            .collect();
        let keys: Vec<String> = items.iter().map(Value::to_string).collect();
        assert_eq!(unique(&keys), keys.len(), "{label}");
        assert!(!items.is_empty(), "{label}");
        if let Some(n) = expected_items(&hub, &c) {
            assert_eq!(items.len(), n, "{label}");
        }
        // each page but the last carries more, the last does not
        for (i, p) in pages.iter().enumerate() {
            assert_eq!(
                p.data.get("more").is_none(),
                i == pages.len() - 1,
                "{label} page {i}"
            );
        }
    }
}

#[test]
fn hub_get_from_page_one_to_the_last_line_returns_the_body_once_line_by_line() {
    let hub = large();
    let sym = hub.call(
        "hub_symbol",
        json!({ "project": "syn", "name": "Long.Body" }),
    );
    let pages = pages_of(&hub, "hub_get", json!({ "ref": sym.data["symbol"]["ref"] }));
    assert!(pages.len() > 1);
    assert_eq!(
        pages
            .iter()
            .map(|p| p.data["text"].as_str().unwrap())
            .collect::<Vec<_>>()
            .join("\n"),
        long_body()
    );
    let mut next = 1;
    for p in &pages {
        assert_eq!(p.data["range"]["from_line"], next);
        next = p.data["range"]["to_line"].as_i64().unwrap() + 1;
    }
    assert_eq!(next, 301);
}

#[test]
fn the_tool_log_stores_sizes_not_the_cursor_or_ref_contents_beyond_their_bytes() {
    let hub = large();
    hub.exec("DELETE FROM tool_log");
    let sym = hub.call(
        "hub_symbol",
        json!({ "project": "syn", "name": "Long.Body" }),
    );
    let mut sent: Vec<(String, Value)> = vec![(
        "hub_symbol".into(),
        json!({ "project": "syn", "name": "Long.Body" }),
    )];
    let mut next = Some((
        "hub_get".to_string(),
        json!({ "ref": sym.data["symbol"]["ref"] }),
    ));
    while let Some((tool, args)) = next {
        sent.push((tool.clone(), args.clone()));
        next = hub
            .call(&tool, args)
            .data
            .get("more")
            .map(|m| (m["tool"].as_str().unwrap().to_string(), m["args"].clone()));
    }
    hub.call(
        "hub_note",
        with(
            long_note("SECRET-NOTE-TEXT", 400, "x"),
            json!({ "session_id": "log-check" }),
        ),
    );
    let rows: Vec<(String, String)> = hub
        .store
        .read(|c| {
            let mut st = c.prepare("SELECT tool, args_json FROM tool_log ORDER BY id")?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .unwrap();
    assert_eq!(rows.len(), sent.len() + 1);
    for (i, (tool, args)) in sent.iter().enumerate() {
        assert_eq!(&rows[i].0, tool);
        assert_eq!(&serde_json::from_str::<Value>(&rows[i].1).unwrap(), args); // exactly what the caller sent: no part of the reply
        assert!(rows[i].1.len() < 1024);
    }
    let all = rows
        .iter()
        .map(|r| r.1.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!all.contains("LONGBODY-LINE"));
    assert!(!all.contains("SECRET-NOTE-TEXT"));
    let last: Value = serde_json::from_str(&rows.last().unwrap().1).unwrap();
    assert!(last["sections"]["bytes"].is_number());
    assert_eq!(last["sections"].as_object().unwrap().len(), 1);
}

#[test]
fn every_read_tool_is_still_a_known_tool_the_writing_ones_are_the_three_that_write_and_the_13_old_tools_are_present(
) {
    for name in OLD_TOOLS {
        assert!(TOOL_NAMES.contains(&name), "{name}");
    }
    assert_eq!(
        WRITING_TOOLS,
        ["hub_note", "hub_submit", "hub_submit_document"]
    );
    for name in WRITING_TOOLS {
        assert!(OLD_TOOLS.contains(&name));
    }
    for name in OLD_TOOLS {
        let listed = ctxhub_server::mcp::tools::tool(name).unwrap().listed();
        assert_eq!(
            (name, listed["annotations"]["readOnlyHint"].as_bool()),
            (name, Some(!WRITING_TOOLS.contains(&name)))
        );
        assert_eq!(listed["annotations"]["openWorldHint"], false, "{name}");
    }
}

#[test]
fn a_source_whose_head_leaves_no_room_for_text_still_answers_promptly() {
    let huge_file = format!(
        "{}Huge.cs",
        "ddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd/".repeat(70)
    ); // ~4.3 KB path: meta alone passes the cap
    let body = (0..40)
        .map(|i| format!("line {i} {}", "x".repeat(80)))
        .collect::<Vec<_>>()
        .join("\n");
    let hub = synthetic_hub(HubOptions {
        index: json!({ "symbols": [{ "id": format!("{huge_file}#Huge.Run"), "kind": "method", "name": "Run", "container": "Huge", "signature": "void Run()", "body": body, "attributes": [], "loc": { "file": huge_file, "line": 1 } }] }),
        ..Default::default()
    });
    let submission: i64 = hub.count("SELECT id FROM submissions ORDER BY id LIMIT 1");
    let r = hub.call("hub_get", json!({ "source": { "submission_id": submission, "file": huge_file, "line": 1, "kind": "code" } }));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(r.data["range"]["from_line"], 1);
    assert_eq!(r.data["truncated"], true);
    assert_eq!(r.data["text"], "");
}

// ---- hub_feature summary and hub_get versions stay within the cap ----

fn hub_with_knowledge_names(opts: HubOptions) -> Hub {
    let hub = synthetic_hub(opts);
    enroll_repo(
        &hub.store,
        &hub.dev,
        &RepoConfig {
            project: "syn".into(),
            repo: "synthetic".into(),
            origin: "git@example.com:org/synthetic.git".into(),
            local_path: None,
            conventions: ctxhub_core::config::Conventions::Generic,
            default_branch: "main".into(),
            exclude: vec![],
            feature_regex: String::new(),
        },
        false,
    )
    .unwrap();
    hub
}

fn put(hub: &Hub, input: Value) {
    ctxhub_store::knowledge::put_knowledge(
        &hub.store,
        hub.data_dir(),
        &hub.dev,
        &with(json!({ "project": "syn", "repo": "synthetic" }), input),
        None,
    )
    .unwrap();
}

#[test]
fn a_feature_with_100_names_and_100_branches_is_summarised_under_4096_bytes_and_its_endpoints_are_still_reachable(
) {
    let hub = hub_with_knowledge_names(HubOptions {
        features: 1,
        endpoints_per_feature: 17,
        branches_per_repo: 100,
        ..Default::default()
    });
    for i in 0..100 {
        put(
            &hub,
            json!({ "kind": "fact", "title": format!("Tên gọi thứ {i} của tính năng kê đơn thuốc ngoại trú"), "body": "b", "key": format!("ten-{i}"), "refs": { "features": ["M01F00001"] } }),
        );
    }
    let pages = pages_of(
        &hub,
        "hub_feature",
        json!({ "project": "syn", "code": "M01F00001" }),
    );
    for p in &pages {
        assert!(p.text.len() <= MAX_REPLY_BYTES);
    }
    let first = &pages[0].data;
    assert_eq!(first["feature"]["names"].as_array().unwrap().len(), 5);
    assert!(first["feature"]["names"][4]
        .as_str()
        .unwrap()
        .contains("thứ 99 "));
    assert_eq!(first["feature"]["names_total"], 100);
    assert_eq!(
        first["repos"][0]["other_branches"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
    assert_eq!(first["repos"][0]["other_branches_total"], 99);
    assert_eq!(
        pages
            .iter()
            .map(|p| p.data["endpoints"].as_array().unwrap().len())
            .sum::<usize>(),
        17
    );
}

#[test]
fn a_small_feature_carries_no_names_total_or_other_branches_total() {
    let hub = synthetic_hub(HubOptions {
        features: 1,
        endpoints_per_feature: 2,
        ..Default::default()
    });
    let r = hub.call(
        "hub_feature",
        json!({ "project": "syn", "code": "M01F00001" }),
    );
    assert!(r.data["feature"].get("names_total").is_none());
    assert!(r.data["repos"][0].get("other_branches_total").is_none());
}

#[test]
fn page_object_shrinks_a_base_that_leaves_no_room_instead_of_overflowing() {
    let out = page_object(
        &json!({ "title": "x".repeat(6000) }),
        &[(
            "rows".to_string(),
            vec![json!({ "n": 1 }), json!({ "n": 2 })],
        )],
        &Call::new("t", json!({})),
        0,
        MAX_REPLY_BYTES,
    );
    assert!(bytes(&out) <= MAX_REPLY_BYTES);
    assert_eq!(out["truncated"], true);
}

#[test]
fn hub_get_on_a_knowledge_item_with_60_versions_answers_under_4096_bytes_with_the_newest_10_and_versions_total(
) {
    let hub = hub_with_knowledge_names(HubOptions {
        features: 1,
        ..Default::default()
    });
    for v in 1..=60 {
        put(
            &hub,
            json!({ "kind": "decision", "title": "Dùng PostgreSQL", "body": format!("bản {v}"), "key": "dung-postgres", "refs": {} }),
        );
    }
    let sub: i64 =
        hub.count("SELECT id FROM submissions WHERE kind = 'knowledge' ORDER BY id DESC LIMIT 1");
    let r = hub.call(
        "hub_get",
        json!({ "source": { "submission_id": sub, "file": "dung-postgres", "kind": "knowledge" } }),
    );
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.len() <= MAX_REPLY_BYTES);
    let versions: Vec<i64> = r.data["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["version"].as_i64().unwrap())
        .collect();
    assert_eq!(versions, (51..=60).collect::<Vec<i64>>());
    assert_eq!(r.data["versions_total"], 60);
}

#[test]
fn a_hub_search_query_over_500_characters_is_refused_naming_the_field() {
    let hub = synthetic_hub(HubOptions {
        features: 2,
        ..Default::default()
    });
    let r = hub.call(
        "hub_search",
        json!({ "query": "q".repeat(501), "project": "syn" }),
    );
    assert!(r.is_error);
    assert!(r.text.contains("invalid_field:query"));
    assert!(
        !hub.call(
            "hub_search",
            json!({ "query": "q".repeat(500), "project": "syn" })
        )
        .is_error
    );
}

#[test]
fn a_hub_features_query_of_5000_characters_pages_under_4096_bytes_with_a_short_query_in_more_args()
{
    let hub = synthetic_hub(HubOptions {
        features: 300,
        ..Default::default()
    });
    let query = format!("action1{}", " action1".repeat(1000)); // the same word, so the keyword search sees one term
    let pages = pages_of(
        &hub,
        "hub_features",
        json!({ "project": "syn", "query": query }),
    );
    assert!(pages.len() > 1);
    for p in &pages {
        assert!(p.text.len() <= MAX_REPLY_BYTES);
    }
    assert!(pages[0].data["more"]["args"]["query"].to_string().len() <= 502);
}

// ---- every mode of the hub tool on one large hub that has a graph and session records ----

const MARK_RECORDS: usize = 20;

fn build_graphed() -> Hub {
    let mut symbols = vec![target()];
    symbols.extend(callers(150));
    symbols.extend(long_symbols());
    synthetic_hub(HubOptions {
        features: 60,
        endpoints_per_feature: 2,
        index: json!({
            "symbols": symbols, "calls": calls_to(150), "endpoints": endpoints_of(100), "docs": docs(), "commits": hub_commits(),
            "features": named_features(60), "graph": synthetic_graph(150, 120),
        }),
        sessions: Some(SessionOptions {
            sessions: 2,
            records_per_session: 120,
            text: Box::new(|s, i| {
                let marked = s == 0 && i < MARK_RECORDS;
                format!(
                    "bản ghi {s}.{i} {}{}",
                    if marked { "ZEBRAMARK " } else { "" },
                    "nội dung dài ".repeat(if marked { 40 } else { 10 })
                )
            }),
        }),
        ..Default::default()
    })
}

fn graphed() -> MutexGuard<'static, Hub> {
    static GRAPHED: OnceLock<Mutex<Hub>> = OnceLock::new();
    GRAPHED
        .get_or_init(|| Mutex::new(build_graphed()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn mode_bytes(mode: &str) -> usize {
    match mode {
        "recall" | "get" => 8192,
        _ => 4096,
    }
}

#[test]
fn every_mode_of_hub_answers_within_its_byte_cap_on_a_large_synthetic_hub() {
    let hub = graphed();
    assert!(hub.count("SELECT count(*) FROM node WHERE kind = 'symbol' AND substr(key, 1, 10) <> 'discovery:'") > 100);
    assert_eq!(hub.count("SELECT count(*) FROM session_record"), 240);
    let sym = hub.call(
        "hub_symbol",
        json!({ "project": "syn", "name": "Long.Body" }),
    );
    let calls = vec![
        (
            "find",
            json!({ "mode": "find", "q": "kê đơn thuốc", "project": "syn" }),
        ),
        (
            "symbol",
            json!({ "mode": "symbol", "q": "Target.Run", "project": "syn" }),
        ),
        (
            "impact",
            json!({ "mode": "impact", "q": "Target.Run", "project": "syn", "head": "c1" }),
        ),
        ("changes", json!({ "mode": "changes", "project": "syn" })),
        ("recall", json!({ "mode": "recall", "q": "1" })),
        (
            "recall",
            json!({ "mode": "recall", "q": "ZEBRAMARK", "project": "syn", "repo": "synthetic" }),
        ),
        (
            "get",
            json!({ "mode": "get", "ref": sym.data["symbol"]["ref"] }),
        ),
        (
            "feature",
            json!({ "mode": "feature", "q": "M01F00001", "project": "syn" }),
        ),
        (
            "overview",
            json!({ "mode": "overview", "q": "Target.Run", "project": "syn", "head": "c1" }),
        ),
        (
            "overview",
            json!({ "mode": "overview", "q": "Target.cs", "project": "syn" }),
        ),
    ];
    for (mode, args) in calls {
        let mut next = Some(("hub".to_string(), args));
        let mut pages = 0;
        while let (Some((tool, args)), true) = (next.take(), pages < 100) {
            let r = hub.call(&tool, args);
            assert!(!r.is_error, "{mode}: {}", r.text);
            assert!(
                r.text.len() <= mode_bytes(mode),
                "{mode} page {pages}: {}",
                r.text.len()
            );
            pages += 1;
            next = r
                .data
                .get("more")
                .map(|m| (m["tool"].as_str().unwrap().to_string(), m["args"].clone()));
        }
        assert!(pages > 0);
    }
    // the caps are the ones the tool declares
    for (m, mode) in [
        ("find", HubMode::Find),
        ("symbol", HubMode::Symbol),
        ("impact", HubMode::Impact),
        ("changes", HubMode::Changes),
        ("recall", HubMode::Recall),
        ("get", HubMode::Get),
        ("feature", HubMode::Feature),
        ("overview", HubMode::Overview),
    ] {
        assert_eq!(mode.bytes(), mode_bytes(m));
    }
}

fn p95(mut times: Vec<u128>) -> u128 {
    times.sort();
    times[(times.len() as f64 * 0.95).ceil() as usize - 1]
}

#[test]
fn a_file_mode_overview_call_has_p95_under_1000_ms_over_10_calls_on_the_large_hub() {
    let hub = graphed();
    for q in ["Target.cs", "Big.cs"] {
        let mut times = Vec::new();
        for _ in 0..10 {
            let t0 = std::time::Instant::now();
            let r = hub.call(
                "hub",
                json!({ "mode": "overview", "q": q, "project": "syn", "head": "c1" }),
            );
            times.push(t0.elapsed().as_millis());
            assert!(!r.is_error, "{}", r.text);
            assert_eq!(r.data["target"]["kind"], "file");
        }
        assert!(p95(times.clone()) < common::budget_ms(1000), "{times:?}");
    }
}

#[test]
fn feature_and_symbol_overview_have_p95_under_1000_ms_over_20_calls_on_the_large_hub() {
    let hub = graphed();
    for (what, q, kind) in [
        ("feature", "M01F00001", None),
        ("overview", "Target.Run", Some("symbol")),
    ] {
        let mut times = Vec::new();
        for _ in 0..20 {
            let t0 = std::time::Instant::now();
            let r = hub.call(
                "hub",
                json!({ "mode": what, "q": q, "project": "syn", "head": "c1" }),
            );
            times.push(t0.elapsed().as_millis());
            assert!(!r.is_error, "{}", r.text);
            match kind {
                Some(k) => assert_eq!(r.data["target"]["kind"], k),
                None => assert!(
                    r.data["endpoints"].as_array().map_or(0, Vec::len)
                        + r.data["files"].as_array().map_or(0, Vec::len)
                        > 0
                ),
            }
        }
        assert!(
            p95(times.clone()) < common::budget_ms(1000),
            "{what}: {times:?}"
        );
    }
}

#[test]
fn mode_feature_on_a_feature_with_130_endpoints_and_distinct_handlers_has_p95_under_1000_ms_and_a_complete_callee_list(
) {
    let mk = |id: String, container: String, name: &str| json!({ "id": id, "kind": "method", "name": name, "container": container, "signature": format!("void {name}()"), "attributes": [], "loc": { "file": format!("{container}.cs"), "line": 1 } });
    let actions: Vec<Value> = (0..130)
        .map(|i| {
            mk(
                format!("A.cs#Action{}", i + 1),
                "M01F00001Controller".into(),
                &format!("Action{}", i + 1),
            )
        })
        .collect();
    let callees: Vec<Value> = (0..130)
        .flat_map(|i| {
            [
                mk(format!("S{i}a.cs#Run"), format!("Sa{i}"), "Run"),
                mk(format!("S{i}b.cs#Run"), format!("Sb{i}"), "Run"),
            ]
        })
        .collect();
    let calls: Vec<Value> = actions
        .iter()
        .enumerate()
        .flat_map(|(i, a)| {
            [
                json!({ "from": a["id"], "to": format!("S{i}a.cs#Run"), "resolution": "by-name" }),
                json!({ "from": a["id"], "to": format!("S{i}b.cs#Run"), "resolution": "by-name" }),
            ]
        })
        .collect();
    let hub = synthetic_hub(HubOptions {
        features: 1,
        endpoints_per_feature: 130,
        index: json!({ "symbols": actions.into_iter().chain(callees).collect::<Vec<_>>(), "calls": calls }),
        ..Default::default()
    });
    let mut times = Vec::new();
    for _ in 0..10 {
        let t0 = std::time::Instant::now();
        let r = hub.call(
            "hub",
            json!({ "mode": "feature", "q": "M01F00001", "project": "syn" }),
        );
        times.push(t0.elapsed().as_millis());
        assert!(!r.is_error);
    }
    assert!(p95(times.clone()) < common::budget_ms(1000), "{times:?}");
    let mut seen: Vec<String> = Vec::new();
    let mut next = Some((
        "hub".to_string(),
        json!({ "mode": "feature", "q": "M01F00001", "project": "syn" }),
    ));
    let mut pages = 0;
    while let (Some((tool, args)), true) = (next.take(), pages < 200) {
        let r = hub.call(&tool, args);
        seen.extend(
            r.data["callees"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["name"].as_str().unwrap().to_string()),
        );
        next = r
            .data
            .get("more")
            .map(|m| (m["tool"].as_str().unwrap().to_string(), m["args"].clone()));
        pages += 1;
    }
    assert_eq!((seen.len(), unique(&seen)), (260, 260));
}

#[test]
fn following_more_visits_every_item_once_for_each_paged_mode() {
    let hub = graphed();
    let hub_pages = |args: Value| -> Vec<Value> {
        let mut pages: Vec<Value> = Vec::new();
        let mut next = Some(("hub".to_string(), args));
        while let (Some((tool, args)), true) = (next.take(), pages.len() < 200) {
            let r = hub.call(&tool, args);
            assert!(!r.is_error, "{}", r.text);
            next = r
                .data
                .get("more")
                .map(|m| (m["tool"].as_str().unwrap().to_string(), m["args"].clone()));
            pages.push(r.data);
        }
        pages
    };
    let once = |items: &[Value], expected: usize, what: &str| {
        let keys: Vec<String> = items.iter().map(Value::to_string).collect();
        assert_eq!(
            (what, unique(&keys), keys.len()),
            (what, expected, expected)
        );
    };
    let gather = |pages: &[Value], keys: &[&str]| -> Vec<Value> {
        pages
            .iter()
            .flat_map(|p| {
                keys.iter()
                    .flat_map(|k| p[*k].as_array().cloned().unwrap_or_default())
            })
            .collect()
    };

    // find: flows, features, hits and symbols together
    let q = "kê đơn thuốc";
    let (flows, symbols, listed, found) = hub
        .store
        .read(|c| {
            let f = match find_flows(
                c,
                "syn",
                q,
                &FlowOptions {
                    max_bytes: Some(usize::MAX),
                    ..Default::default()
                },
            )? {
                Answer::Found(v) => v,
                Answer::Empty(_) => json!({}),
            };
            let listed = match list_features(c, "syn", None, Some(q), None)? {
                Answer::Found(l) => l.len(),
                Answer::Empty(_) => 0,
            };
            let found = match search(
                c,
                q,
                &SearchOptions {
                    project: Some("syn"),
                    limit: Some(10),
                    ..Default::default()
                },
            )? {
                Answer::Found(h) => h.iter().filter(|h| h.kind != SearchKind::Feature).count(),
                Answer::Empty(_) => 0,
            };
            Ok((
                f["flows"].as_array().map_or(0, Vec::len),
                f["symbols"].as_array().map_or(0, Vec::len),
                listed,
                found,
            ))
        })
        .unwrap();
    let find = hub_pages(json!({ "mode": "find", "q": q, "project": "syn" }));
    assert!(find.len() > 1);
    once(
        &gather(&find, &["items"]),
        flows + symbols + listed + found,
        "find",
    );

    // symbol: callers, callees, notes
    let symbol = hub_pages(json!({ "mode": "symbol", "q": "Target.Run", "project": "syn" }));
    assert!(symbol.len() > 1);
    once(
        &gather(&symbol, &["callers", "callees", "notes"]),
        150,
        "symbol",
    );

    // impact: the symbols of every level, routes, cross_repo, flows, modules
    let want_impact = hub
        .store
        .read(|c| {
            match graph_impact(
                c,
                "syn",
                "Target.Run",
                &ImpactOptions {
                    head: Some("c1"),
                    ..Default::default()
                },
            )? {
                GraphImpactResult::Impact(g) => {
                    Ok(g.levels.iter().map(|l| l.symbols.len()).sum::<usize>()
                        + g.routes.len()
                        + g.cross_repo.len()
                        + g.flows.len()
                        + g.modules.len())
                }
                _ => panic!("no graph impact"),
            }
        })
        .unwrap();
    let impact_pages =
        hub_pages(json!({ "mode": "impact", "q": "Target.Run", "project": "syn", "head": "c1" }));
    let mut impact_items: Vec<Value> = Vec::new();
    for p in &impact_pages {
        for l in p["levels"].as_array().unwrap() {
            impact_items.extend(l["symbols"].as_array().unwrap().clone());
        }
        for k in ["routes", "cross_repo", "flows", "modules"] {
            impact_items.extend(
                p.get(k)
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
            );
        }
    }
    assert!(impact_pages.len() > 1);
    once(&impact_items, want_impact, "impact");

    // changes: submissions and commits
    let tl = hub
        .store
        .read(|c| match timeline(c, "syn", &TimelineFilter::default())? {
            Answer::Found(t) => Ok(t.submissions.len() + t.commits.len()),
            Answer::Empty(_) => Ok(0),
        })
        .unwrap();
    let changes = hub_pages(json!({ "mode": "changes", "project": "syn" }));
    assert!(changes.len() > 1);
    once(
        &gather(&changes, &["submissions", "commits"]),
        tl,
        "changes",
    );

    // recall: the records of session 1, and the hits of a text search
    let rows = hub.count("SELECT count(*) FROM session_record WHERE session_id = 1") as usize;
    let recs = hub_pages(json!({ "mode": "recall", "q": "1" }));
    assert!(recs.len() > 1);
    let records = gather(&recs, &["records"]);
    once(&records, rows, "recall records");
    let mut seqs: Vec<i64> = records.iter().map(|r| r["seq"].as_i64().unwrap()).collect();
    seqs.sort();
    seqs.dedup();
    assert_eq!(seqs.len(), rows);
    let hits = hub_pages(
        json!({ "mode": "recall", "q": "ZEBRAMARK", "project": "syn", "repo": "synthetic" }),
    );
    assert!(hits.len() > 1);
    once(&gather(&hits, &["hits"]), MARK_RECORDS, "recall hits");

    // get: the lines of one body, once each
    let sym = hub.call(
        "hub_symbol",
        json!({ "project": "syn", "name": "Long.Body" }),
    );
    let get = hub_pages(json!({ "mode": "get", "ref": sym.data["symbol"]["ref"] }));
    assert!(get.len() > 1);
    assert_eq!(
        get.iter()
            .map(|p| p["text"].as_str().unwrap())
            .collect::<Vec<_>>()
            .join("\n"),
        long_body()
    );
}
