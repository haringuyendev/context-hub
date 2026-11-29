//! Port of tests/server-tool-annotations.test.ts. An agent without a person at the keyboard refuses an MCP tool that needs approval; a tool marked read-only
//! is let through. The annotations (`readOnlyHint`, `destructiveHint`, `openWorldHint`) are read from the `tools/list` answer of /mcp.
mod common;

use common::Http;
use ctxhub_server::mcp::tool_calls::{TOOL_NAMES, WRITING_TOOLS};
use serde_json::Value;

const WRITERS: [&str; 3] = ["hub_note", "hub_submit", "hub_submit_document"];

async fn tools() -> Vec<Value> {
    let h = Http::new();
    h.mcp_tools(&h.dev).await
}

fn name(t: &Value) -> &str {
    t["name"].as_str().unwrap()
}

#[tokio::test]
async fn every_tool_that_only_reads_says_so_and_none_reaches_outside_the_hub() {
    let list = tools().await;
    assert_eq!(list.len(), 15);
    // the entry tool `hub` only reads (notes go to hub_note), so it is a reader too
    let readers: Vec<&Value> = list
        .iter()
        .filter(|t| !WRITERS.contains(&name(t)))
        .collect();
    assert_eq!(readers.len(), 12);
    for t in readers {
        assert_eq!(
            (name(t), &t["annotations"]["readOnlyHint"]),
            (name(t), &Value::Bool(true))
        );
    }
    for t in &list {
        assert_eq!(
            (name(t), &t["annotations"]["openWorldHint"]),
            (name(t), &Value::Bool(false))
        );
    }
}

#[tokio::test]
async fn the_three_tools_that_write_are_not_marked_read_only() {
    let list = tools().await;
    let mut writers: Vec<&str> = list
        .iter()
        .map(name)
        .filter(|n| WRITERS.contains(n))
        .collect();
    writers.sort();
    assert_eq!(writers, WRITERS);
    for t in list.iter().filter(|t| WRITERS.contains(&name(t))) {
        assert_eq!(
            t["annotations"]["readOnlyHint"],
            Value::Bool(false),
            "{}",
            name(t)
        );
        assert_eq!(
            t["annotations"]["destructiveHint"],
            Value::Bool(false),
            "{}",
            name(t)
        );
    }
}

#[test]
fn the_hub_has_15_tools_and_12_of_them_only_read() {
    assert_eq!(TOOL_NAMES.len(), 15);
    let readers: Vec<&str> = TOOL_NAMES
        .iter()
        .copied()
        .filter(|t| !WRITING_TOOLS.contains(t))
        .collect();
    assert_eq!(readers.len(), 12);
    // the entry tool `hub` only reads (notes go to hub_note), so it is a reader too
    assert!(readers.contains(&"hub"));
    assert!(readers.contains(&"fast_search"));
}

#[test]
fn the_tools_that_write_are_hub_note_hub_submit_and_hub_submit_document() {
    let mut writers: Vec<&str> = TOOL_NAMES
        .iter()
        .copied()
        .filter(|t| WRITING_TOOLS.contains(t))
        .collect();
    writers.sort();
    assert_eq!(writers, ["hub_note", "hub_submit", "hub_submit_document"]);
}
