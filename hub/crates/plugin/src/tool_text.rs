//! The text form of a tool's `tool_response` (plugin/core/tool-text.ts).
use serde_json::Value;

/// JS `s.length`: the number of UTF-16 units.
pub fn len16(s: &str) -> usize {
    s.encode_utf16().count()
}

/// JS `s.slice(0, n)`: the first `n` UTF-16 units. A cut through a surrogate pair leaves half a pair: `drop_split_pair` removes that half
/// (batch replies, SDK messages); without it the half becomes U+FFFD (what the store does to a label).
pub fn utf16_prefix(s: &str, n: usize, drop_split_pair: bool) -> String {
    let mut units: Vec<u16> = s.encode_utf16().take(n).collect();
    if drop_split_pair && units.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
        units.pop();
    }
    String::from_utf16_lossy(&units)
}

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
        let texts: Option<Vec<&str>> = blocks
            .iter()
            .map(|b| {
                if b.get("type").and_then(Value::as_str) == Some("text") {
                    b.get("text").and_then(Value::as_str)
                } else {
                    None
                }
            })
            .collect();
        if let Some(t) = texts {
            return t.join("\n");
        }
    }
    serde_json::to_string(response).unwrap_or_default()
}
