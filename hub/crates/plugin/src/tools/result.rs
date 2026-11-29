//! plugin/core/tools/result.ts: what a local tool answers with.
use serde_json::{json, Value};

/// A tool's answer: the text and whether it is an error (`isError`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResult {
    pub text: String,
    pub is_error: bool,
}

impl ToolResult {
    /// The MCP `tools/call` result: `{ content: [{ type: "text", text }] }`, with `isError: true` for an error.
    pub fn to_value(&self) -> Value {
        let mut v = json!({"content": [{"type": "text", "text": self.text}]});
        if self.is_error {
            v["isError"] = Value::Bool(true);
        }
        v
    }
}

pub fn ok(text: impl Into<String>) -> ToolResult {
    ToolResult {
        text: text.into(),
        is_error: false,
    }
}

pub fn fail(text: impl Into<String>) -> ToolResult {
    ToolResult {
        text: text.into(),
        is_error: true,
    }
}

/// `str(v)`: the value when it is a string.
pub fn str_of(v: Option<&Value>) -> Option<&str> {
    v.and_then(Value::as_str)
}
