//! Port of tests/server-tool-annotations.test.ts. An agent without a person at the keyboard refuses an MCP tool that needs approval; a tool marked read-only
//! is let through. The annotations (`readOnlyHint`, `destructiveHint`, `openWorldHint`) are in the `tools/list` answer of the /mcp endpoint (Task 17), so the two
//! cases with the TS names are ignored until then; the tests that run now only check the 15 tool names and the three that write.
use ctxhub_server::mcp::tool_calls::{TOOL_NAMES, WRITING_TOOLS};

#[test]
#[ignore = "annotations asserted in Task 17 via tools/list"]
fn every_tool_that_only_reads_says_so_and_none_reaches_outside_the_hub() {
    unimplemented!("readOnlyHint true and openWorldHint false on 12 readers, openWorldHint false on all 15, read from tools/list");
}

#[test]
#[ignore = "annotations asserted in Task 17 via tools/list"]
fn the_three_tools_that_write_are_not_marked_read_only() {
    unimplemented!("readOnlyHint false and destructiveHint false on hub_note, hub_submit, hub_submit_document, read from tools/list");
}

#[test]
fn the_hub_has_15_tools_and_12_of_them_only_read() {
    assert_eq!(TOOL_NAMES.len(), 15);
    let readers: Vec<&str> = TOOL_NAMES.iter().copied().filter(|t| !WRITING_TOOLS.contains(t)).collect();
    assert_eq!(readers.len(), 12);
    // the entry tool `hub` only reads (notes go to hub_note), so it is a reader too
    assert!(readers.contains(&"hub"));
    assert!(readers.contains(&"fast_search"));
}

#[test]
fn the_tools_that_write_are_hub_note_hub_submit_and_hub_submit_document() {
    let mut writers: Vec<&str> = TOOL_NAMES.iter().copied().filter(|t| WRITING_TOOLS.contains(t)).collect();
    writers.sort();
    assert_eq!(writers, ["hub_note", "hub_submit", "hub_submit_document"]);
}
