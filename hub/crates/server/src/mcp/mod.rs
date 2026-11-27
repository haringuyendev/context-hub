//! The MCP side of the server. `hub_tool` is the `hub` entry tool, `tool_calls` runs every tool by name over the store (transport and
//! schemas come with the /mcp endpoint), `reply` is the cap every reply fits in.
pub mod hub_tool;
pub mod reply;
pub mod tool_calls;
