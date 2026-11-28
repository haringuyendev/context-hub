//! The text form of a tool's `tool_response` (plugin/core/tool-text.ts).
use serde_json::Value;

/// A string as is, MCP content blocks joined, anything else as JSON.
pub fn response_text(response: &Value) -> String {
    match response {
        Value::String(s) => return s.clone(),
        Value::Null => return String::new(),
        _ => {}
    }
    let blocks = match response {
        Value::Array(a) => Some(a),
        other => other.get("content").and_then(Value::as_array),
    };
    if let Some(blocks) = blocks {
        let texts: Option<Vec<&str>> = blocks.iter().map(|b| if b.get("type").and_then(Value::as_str) == Some("text") { b.get("text").and_then(Value::as_str) } else { None }).collect();
        if let Some(t) = texts {
            return t.join("\n");
        }
    }
    serde_json::to_string(response).unwrap_or_default()
}
