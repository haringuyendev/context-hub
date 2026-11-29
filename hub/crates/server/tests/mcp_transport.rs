//! The /mcp endpoint itself: Streamable HTTP in the stateless JSON mode (initialize, notifications, tools/list, tools/call), bearer per user, the
//! instructions per role, the tool table against the answer of the Bun hub, the argument check and the body limit per role. The cases of the TS
//! files that read `tools/list` or `initialize` are in http.rs, memory_http.rs, tool_annotations.rs, hub_tool.rs, data_format.rs and fast_search.rs.
mod common;

use common::Http;
use ctxhub_server::mcp::instructions::INSTRUCTIONS;
use ctxhub_server::mcp::tool_calls::TOOL_NAMES;
use ctxhub_server::mcp::tools::TOOLS;
use serde_json::{json, Value};

const INIT: fn() -> Value = || json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } });

#[tokio::test]
async fn initialize_then_list_tools_with_bearer_dev() {
    let h = Http::new();
    let init = h.mcp_result(&h.dev, "initialize", INIT()).await;
    assert_eq!(init["protocolVersion"], "2025-06-18");
    assert_eq!(
        init["serverInfo"],
        json!({ "name": "context-hub", "version": env!("CARGO_PKG_VERSION") })
    );
    assert_eq!(
        init["capabilities"],
        json!({ "tools": { "listChanged": true } })
    );
    // the client then tells it is ready: a notification has no answer
    let note = h
        .request(
            "POST",
            "/mcp",
            Some(&h.dev),
            &[("content-type", "application/json".into())],
            br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.to_vec(),
        )
        .await;
    assert_eq!((note.status, note.bytes.len()), (202, 0));
    let names: Vec<String> = h
        .mcp_tools(&h.dev)
        .await
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(names, TOOL_NAMES);
    assert_eq!(names, TOOLS.iter().map(|t| t.name).collect::<Vec<_>>());
}

#[tokio::test]
async fn without_a_bearer_every_method_is_401() {
    let h = Http::new();
    for method in ["initialize", "tools/list", "tools/call"] {
        let res = h.mcp(None, method, json!({})).await;
        assert_eq!(
            res.pair(),
            (401, json!({ "error": 401, "reason": "unauthorized" })),
            "{method}"
        );
    }
}

#[tokio::test]
async fn the_instructions_of_a_ba_differ_from_a_devs_by_the_role_line_only() {
    let h = Http::new();
    let said = |token: String| {
        let h = &h;
        async move {
            h.mcp_result(&token, "initialize", INIT()).await["instructions"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };
    let (ba, dev) = (said(h.ba.clone()).await, said(h.dev.clone()).await);
    assert_eq!(ba, format!("{INSTRUCTIONS}\nNgười đang hỏi có vai: ba."));
    assert_eq!(dev, format!("{INSTRUCTIONS}\nNgười đang hỏi có vai: dev."));
    assert_ne!(ba, dev);
}

#[tokio::test]
async fn an_unknown_protocol_version_is_answered_with_the_latest() {
    let h = Http::new();
    let init = h.mcp_result(&h.dev, "initialize", json!({ "protocolVersion": "1999-01-01", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } })).await;
    assert_eq!(init["protocolVersion"], "2025-06-18");
}

/// tests/fixtures/mcp-tools-list.json is the `tools/list` answer of the Bun hub (src/mcp.ts with the zod schemas), name by name.
#[tokio::test]
async fn tools_list_is_what_the_bun_hub_answers() {
    let h = Http::new();
    let golden: Value = serde_json::from_str(include_str!("fixtures/mcp-tools-list.json")).unwrap();
    let want = golden["result"]["tools"].as_array().unwrap().clone();
    let got = h.mcp_tools(&h.ba).await;
    assert_eq!(got.len(), want.len());
    for (g, w) in got.iter().zip(&want) {
        assert_eq!(g, w, "{}", w["name"]);
    }
    // key order too: the descriptions and the schemas are read by agents as text
    assert_eq!(
        serde_json::to_string(&got).unwrap(),
        serde_json::to_string(&want).unwrap()
    );
}

#[tokio::test]
async fn other_methods_and_verbs_are_answered_as_json_rpc_errors() {
    let h = Http::new();
    let res = h.mcp(Some(&h.dev), "resources/list", json!({})).await;
    assert_eq!(
        (res.status, res.json()["error"]["code"].clone()),
        (200, json!(-32601))
    );
    let res = h
        .mcp(
            Some(&h.dev),
            "tools/call",
            json!({ "name": "nope", "arguments": {} }),
        )
        .await;
    assert_eq!(
        (res.status, res.json()["error"]["code"].clone()),
        (200, json!(-32602))
    );
    assert_eq!(h.mcp_result(&h.dev, "ping", json!({})).await, json!({}));
    assert_eq!(h.get("/mcp", Some(&h.dev)).await.status, 405);
    let bad = h.raw_json("POST", "/mcp", Some(&h.dev), "{").await;
    assert_eq!(
        (bad.status, bad.json()["error"]["code"].clone()),
        (400, json!(-32700))
    );
}

#[tokio::test]
async fn a_tool_call_runs_the_tool_as_the_caller() {
    let h = Http::new();
    let projects = h.mcp_tool(&h.ba, "hub_projects", json!({})).await;
    assert!(!projects.is_error, "{}", projects.text);
    assert_eq!(projects.data[0]["slug"], "his");
    let refused = h.mcp_tool(&h.ba, "hub_submit", json!({ "kind": "session-note", "project": "his", "repo": "r", "branch": "main", "commit": "abc", "text": "x" })).await;
    assert!(refused.is_error);
    assert_eq!(
        refused.data,
        json!({ "error": 403, "reason": "role ba không được phép" })
    );
}

#[tokio::test]
async fn arguments_are_checked_against_the_input_schema_before_the_tool_runs() {
    let h = Http::new();
    // a required field missing, a wrong type, an enum and a range that do not hold: refused, and nothing is logged
    for (name, args) in [
        ("hub_features", json!({})),
        ("hub_features", json!({ "project": 3 })),
        ("hub_submit", json!({ "kind": "nope", "project": "his" })),
        ("fast_search", json!({ "query": "x", "depth": 3 })),
        ("fast_search", json!({ "query": "x", "limit": 1.5 })),
        (
            "hub_note",
            json!({ "project": "his", "repo": "r", "branch": "b", "commit": "c", "refs": {}, "sections": { "doing": "-" } }),
        ),
    ] {
        let res = h
            .mcp_result(
                &h.dev,
                "tools/call",
                json!({ "name": name, "arguments": args }),
            )
            .await;
        assert_eq!(res["isError"], true, "{name} {args}");
        let text = res["content"][0]["text"].as_str().unwrap();
        assert!(
            text.starts_with(&format!(
                "MCP error -32602: Input validation error: Invalid arguments for tool {name}: "
            )),
            "{text}"
        );
    }
    assert_eq!(h.count("SELECT count(*) FROM tool_log"), 0);
    // a field the schema does not name is dropped, a whole number written 1.0 is an integer, and no arguments at all is {}
    let r = h
        .mcp_tool(
            &h.dev,
            "fast_search",
            json!({ "query": "x", "limit": 2.0, "zz_unknown": 1 }),
        )
        .await;
    assert!(!r.is_error, "{}", r.text);
    let r = h
        .mcp_result(&h.dev, "tools/call", json!({ "name": "hub_projects" }))
        .await;
    assert!(r.get("isError").is_none(), "{r}");
}

#[tokio::test]
async fn the_log_of_a_call_over_mcp_holds_sizes_never_content() {
    let h = Http::new();
    let secret = "NOIDUNG-KHONG-DUOC-LOG-7731";
    h.mcp_tool(
        &h.dev,
        "hub_search",
        json!({ "query": secret, "project": "his" }),
    )
    .await;
    let logged: String = h
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT args_json FROM tool_log WHERE tool = 'hub_search'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert!(!logged.contains(secret), "{logged}");
    assert_eq!(
        serde_json::from_str::<Value>(&logged).unwrap()["query"],
        json!({ "bytes": secret.len() })
    );
}
