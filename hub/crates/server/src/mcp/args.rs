//! The check the MCP SDK runs on the arguments of `tools/call` before a handler sees them: the input schema of the tool (the zod schema of
//! src/mcp.ts). A missing required field, a value of the wrong type, an enum or a range that does not hold is refused; a field the schema does
//! not name is dropped, and a field with a default gets it.
use serde_json::{Map, Value};

/// The arguments as the handler reads them, or why the schema refuses them (`path: message`).
pub fn check_args(schema: &Value, args: &Value) -> Result<Value, String> {
    check(schema, args, "")
}

fn at(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_string()
    } else {
        format!("{path}.{key}")
    }
}

fn fail<T>(path: &str, message: &str) -> Result<T, String> {
    Err(format!(
        "{}: {message}",
        if path.is_empty() { "(root)" } else { path }
    ))
}

fn check(schema: &Value, v: &Value, path: &str) -> Result<Value, String> {
    match schema.get("type").and_then(Value::as_str) {
        Some("object") => {
            let Some(given) = v.as_object() else {
                return fail(path, "Expected object");
            };
            let required: Vec<&str> = schema
                .get("required")
                .and_then(Value::as_array)
                .map(|r| r.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let mut out = Map::new();
            for (key, sub) in schema
                .get("properties")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
            {
                match given.get(key) {
                    Some(x) => {
                        out.insert(key.clone(), check(sub, x, &at(path, key))?);
                    }
                    None if sub.get("default").is_some() => {
                        out.insert(key.clone(), sub["default"].clone());
                    }
                    None if required.contains(&key.as_str()) => {
                        return fail(&at(path, key), "Required")
                    }
                    None => {}
                }
            }
            Ok(Value::Object(out))
        }
        Some("array") => {
            let Some(items) = v.as_array() else {
                return fail(path, "Expected array");
            };
            let item = schema.get("items").cloned().unwrap_or(Value::Null);
            let mut out = Vec::new();
            for (i, x) in items.iter().enumerate() {
                out.push(check(&item, x, &at(path, &i.to_string()))?);
            }
            Ok(Value::Array(out))
        }
        Some("string") => {
            let Some(s) = v.as_str() else {
                return fail(path, "Expected string");
            };
            if let Some(options) = schema.get("enum").and_then(Value::as_array) {
                if !options.iter().any(|o| o.as_str() == Some(s)) {
                    return fail(path, "Invalid enum value");
                }
            }
            Ok(v.clone())
        }
        Some("boolean") => {
            if v.is_boolean() {
                Ok(v.clone())
            } else {
                fail(path, "Expected boolean")
            }
        }
        Some(kind @ ("integer" | "number")) => {
            let Some(n) = v.as_f64() else {
                return fail(path, &format!("Expected {kind}"));
            };
            if kind == "integer" && n.fract() != 0.0 {
                return fail(path, "Expected integer, received float");
            }
            let bound = |k: &str| schema.get(k).and_then(Value::as_f64);
            if bound("minimum").is_some_and(|m| n < m)
                || bound("exclusiveMinimum").is_some_and(|m| n <= m)
            {
                return fail(path, "Number is too small");
            }
            if bound("maximum").is_some_and(|m| n > m) {
                return fail(path, "Number is too big");
            }
            // JavaScript has one number type: 3.0 is 3.
            Ok(if kind == "integer" && !v.is_i64() && !v.is_u64() {
                Value::from(n as i64)
            } else {
                v.clone()
            })
        }
        _ => Ok(v.clone()),
    }
}
