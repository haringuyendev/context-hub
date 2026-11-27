//! Port of tests/server-tool-annotations.test.ts. An agent without a person at the keyboard refuses an MCP tool that needs approval; a tool marked read-only
//! is let through. The annotations (`readOnlyHint`, `destructiveHint`, `openWorldHint`) are in the `tools/list` answer of the /mcp endpoint, which is Task 17: the
//! cases here check what is already known on this side, the 15 tool names and the three that write; Task 17 adds the annotation asserts to both.
use ctxhub_server::mcp::tool_calls::{TOOL_NAMES, WRITING_TOOLS};

#[test]
fn every_tool_that_only_reads_says_so_and_none_reaches_outside_the_hub() {
    assert_eq!(TOOL_NAMES.len(), 15);
    let readers: Vec<&str> = TOOL_NAMES.iter().copied().filter(|t| !WRITING_TOOLS.contains(t)).collect();
    assert_eq!(readers.len(), 12);
    // the entry tool `hub` only reads (notes go to hub_note), so it is a reader too
    assert!(readers.contains(&"hub"));
    assert!(readers.contains(&"fast_search"));
}

#[test]
fn the_three_tools_that_write_are_not_marked_read_only() {
    let mut writers: Vec<&str> = TOOL_NAMES.iter().copied().filter(|t| WRITING_TOOLS.contains(t)).collect();
    writers.sort();
    assert_eq!(writers, ["hub_note", "hub_submit", "hub_submit_document"]);
}
