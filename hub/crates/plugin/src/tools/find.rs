//! plugin/core/tools/find.ts: hub_find_output. One query answers from the local output store (hits ranked by what the hub says about the code)
//! and from the hub's own index (the `code` part), in a reply of at most 4096 bytes.
use super::{fail, ok, ToolCtx, ToolResult, REPLY_LIMIT};
use crate::clip_window::clip_around;
use crate::output_store::{FindOpts, StoreHit};
use crate::tool_text::utf16_prefix;
use crate::usage::report_usage;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::sync::LazyLock;

const OUTPUT_BUDGET: usize = 2400; // the store part when a code part sits next to it
const OUTPUT_ONLY_BUDGET: usize = 3900; // the store part alone (a call with `id`)
const CODE_BUDGET: usize = 1600;
const LABEL_CHARS: usize = 120;
const RANKED: usize = 100; // how many store hits are ranked; the cursor is a position in this list

static IDENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_.]*$").unwrap());
static FILE_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\S+:\d+$").unwrap());
static PATH_IN_TEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[A-Za-z0-9_@.\-]+(?:/[A-Za-z0-9_@.\-]+)+\.[A-Za-z0-9]{1,6}").unwrap()
});
static NAME_IN_JSON: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""name":"([^"]{3,80})""#).unwrap());
static EXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\.[A-Za-z0-9]{1,6}$").unwrap());

fn is_path_like(t: &str) -> bool {
    t.contains('/') || EXT.is_match(t)
}

/// JSON.stringify's byte length.
fn size(v: &Value) -> usize {
    v.to_string().len()
}

/// Newest first as the store gives them; a chunk naming a file or symbol of the code part moves up, and one with `path:line` of such a file
/// moves up further. The sort is stable, so equal scores keep the store's order.
pub fn rank_hits(hits: Vec<StoreHit>, terms: &[String]) -> Vec<StoreHit> {
    let patterns: Vec<Option<Regex>> = terms
        .iter()
        .map(|t| {
            (!t.is_empty() && is_path_like(t))
                .then(|| Regex::new(&format!(r"{}:\d", regex::escape(t))).unwrap())
        })
        .collect();
    let score = |h: &StoreHit| -> u8 {
        let mut best = 0;
        for (t, pattern) in terms.iter().zip(&patterns) {
            if t.is_empty() {
                continue;
            }
            if pattern.as_ref().is_some_and(|p| p.is_match(&h.text)) {
                return 2;
            }
            if best < 1 && h.text.contains(t.as_str()) {
                best = 1;
            }
        }
        best
    };
    let mut scored: Vec<(u8, StoreHit)> = hits.into_iter().map(|h| (score(&h), h)).collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0)); // stable
    scored.into_iter().map(|(_, h)| h).collect()
}

/// Files and symbol names that `q` itself names.
fn terms_of_query(q: &str) -> Vec<String> {
    q.split(char::is_whitespace)
        .map(|t| {
            t.trim_start_matches(['(', '"', '\'', '`'])
                .trim_end_matches([')', '"', '\'', '`', ',', ';'])
                .to_string()
        })
        .filter(|t| {
            t.encode_utf16().count() >= 3
                && (is_path_like(t)
                    || t.chars()
                        .skip(1)
                        .any(|c| c.is_ascii_uppercase() || c == '_'))
        })
        .collect()
}

/// Files and symbol names that the code part mentions.
fn terms_of_code(items: &[Value]) -> Vec<String> {
    let json = Value::Array(items.to_vec()).to_string();
    let mut out: Vec<String> = vec![];
    for t in PATH_IN_TEXT
        .find_iter(&json)
        .map(|m| m.as_str().to_string())
        .chain(NAME_IN_JSON.captures_iter(&json).map(|c| c[1].to_string()))
    {
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

/// One item cut to scalar fields with short strings, for an item that alone is over the budget.
fn slim(item: &Value, budget: usize) -> Value {
    let Some(obj) = item.as_object() else {
        return item.clone();
    };
    let mut cut = 120;
    while cut >= 8 {
        let flat: Map<String, Value> = obj
            .iter()
            .filter(|(_, v)| !(v.is_object() || v.is_array()))
            .map(|(k, v)| {
                (
                    k.clone(),
                    if let Some(s) = v.as_str() {
                        Value::String(utf16_prefix(s, cut, false))
                    } else {
                        v.clone()
                    },
                )
            })
            .collect();
        if size(&json!({"items": [Value::Object(flat.clone())]})) <= budget {
            return Value::Object(flat);
        }
        cut /= 2;
    }
    json!({})
}

/// `{ reason?, items }`: the items that fit CODE_BUDGET (the first one slimmed when it alone is too big).
fn code_part(items: Vec<Value>, reason: Option<&str>) -> Value {
    let head = |items: &[Value]| {
        let mut o = Map::new();
        if let Some(r) = reason {
            o.insert("reason".into(), json!(r));
        }
        o.insert("items".into(), Value::Array(items.to_vec()));
        Value::Object(o)
    };
    let mut out: Vec<Value> = vec![];
    for item in items {
        let mut with = out.clone();
        with.push(item.clone());
        if size(&head(&with)) <= CODE_BUDGET {
            out.push(item);
            continue;
        }
        if out.is_empty() {
            let own = reason.map_or(json!({}), |r| json!({"reason": r}));
            out.push(slim(&item, CODE_BUDGET.saturating_sub(size(&own))));
        }
        break;
    }
    head(&out)
}

/// Each entry of an array as an object with its `type` first (an entry's own `type` wins); anything else is a `value`.
fn objs(v: Option<&Value>, kind: &str) -> Vec<Value> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|x| {
                    let mut o = Map::new();
                    o.insert("type".into(), json!(kind));
                    match x.as_object() {
                        Some(m) => o.extend(m.clone()),
                        None => {
                            o.insert("value".into(), x.clone());
                        }
                    }
                    Value::Object(o)
                })
                .collect()
        })
        .unwrap_or_default()
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(_) => true,
    }
}

fn reason_only(reason: impl Into<String>) -> Value {
    json!({"reason": reason.into()})
}

/// What the hub's `tools/call` result says, as the `code` key. Anything unreadable is a reason, never an error.
fn code_from(result: Option<&Value>) -> Value {
    let Some(result) = result.filter(|r| !r.is_null()) else {
        return reason_only("hub không phản hồi trong 1,2 giây hoặc chưa cấu hình");
    };
    let refused =
        |text: &str| reason_only(format!("hub từ chối: {}", utf16_prefix(text, 120, false)));
    if !truthy(result.get("content")) {
        if let Some(e) = result.get("error").and_then(Value::as_str) {
            return refused(e);
        }
    }
    let raw = result
        .get("content")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if result.get("isError").is_some_and(|e| truthy(Some(e))) {
        return refused(raw);
    }
    let unreadable = || reason_only("hub trả lời không đọc được");
    let Ok(body) = serde_json::from_str::<Value>(raw) else {
        return unreadable();
    };
    let Some(o) = body.as_object() else {
        return unreadable();
    };
    let reason = o.get("reason").and_then(Value::as_str);
    if let Some(items) = o.get("items").and_then(Value::as_array) {
        return if items.is_empty() {
            reason_only(reason.unwrap_or("no_match"))
        } else {
            code_part(items.clone(), None)
        };
    }
    if let Some(candidates) = o.get("candidates").and_then(Value::as_array) {
        return if candidates.is_empty() {
            reason_only(reason.unwrap_or("no_match"))
        } else {
            code_part(
                objs(o.get("candidates"), "candidate"),
                Some(reason.unwrap_or("ambiguous")),
            )
        };
    }
    if o.get("symbol")
        .is_some_and(|s| s.is_object() || s.is_array())
    {
        // symbol first, then callers and callees in turn, so both show before either gets a second entry
        let (callers, callees) = (
            objs(o.get("callers"), "caller"),
            objs(o.get("callees"), "callee"),
        );
        let mut mixed: Vec<Value> = vec![];
        for i in 0..callers.len().max(callees.len()) {
            mixed.extend(callers.get(i).cloned());
            mixed.extend(callees.get(i).cloned());
        }
        let mut items = objs(Some(&json!([o["symbol"].clone()])), "symbol");
        if truthy(o.get("feature")) {
            items.extend(objs(Some(&json!([o["feature"].clone()])), "feature"));
        }
        items.extend(mixed);
        items.extend(objs(o.get("notes"), "note"));
        return code_part(items, None);
    }
    if let Some(r) = reason {
        return reason_only(r);
    }
    let mut rest = o.clone();
    rest.shift_remove("more");
    code_part(vec![Value::Object(rest)], None)
}

fn wrap(hits: &[StoreHit], at: usize, total: usize) -> Value {
    let mut o = Map::new();
    o.insert(
        "hits".into(),
        serde_json::to_value(hits).unwrap_or_default(),
    );
    if at < total {
        o.insert("next".into(), json!(at.to_string()));
    }
    Value::Object(o)
}

/// The first hits of `ranked` from `start` that fit `budget` with their cursor; the first one is cut when it alone is too big.
fn page(ranked: &[StoreHit], start: usize, budget: usize, q: &str) -> Value {
    let total = ranked.len();
    let mut hits: Vec<StoreHit> = vec![];
    let mut at = start;
    while at < total {
        let hit = StoreHit {
            label: utf16_prefix(&ranked[at].label, LABEL_CHARS, false),
            ..ranked[at].clone()
        };
        let mut with = hits.clone();
        with.push(hit.clone());
        if size(&wrap(&with, at + 1, total)) <= budget {
            hits.push(hit);
            at += 1;
            continue;
        }
        if hits.is_empty() {
            let blank = StoreHit {
                text: String::new(),
                ..hit.clone()
            };
            let room = budget as i64 - size(&wrap(&[blank], at + 1, total)) as i64;
            let text = clip_around(&hit.text, q, room, |t| {
                size(&wrap(
                    &[StoreHit {
                        text: t.to_string(),
                        ..hit.clone()
                    }],
                    at + 1,
                    total,
                )) <= budget
            });
            hits.push(StoreHit { text, ..hit });
            at += 1;
        }
        break;
    }
    wrap(&hits, at, total)
}

/// Store hits (ranked by what the hub says about the code) and the hub's own answer, in one reply.
pub fn find_tool(args: &Value, ctx: &ToolCtx) -> ToolResult {
    let Some(s) = (ctx.store)() else {
        return fail("không mở được kho output cục bộ");
    };
    let q = args.get("q").and_then(Value::as_str).unwrap_or("");
    if q.trim().is_empty() {
        return fail("thiếu q");
    }
    let id = args.get("id").and_then(Value::as_str);
    let limit = ctx.reply_limit.unwrap_or(REPLY_LIMIT);
    let opts = FindOpts {
        id: id.map(String::from),
        limit: Some(RANKED),
        max_bytes: Some(i64::MAX as usize),
        ..Default::default()
    };
    let t = q.trim();
    let mode = if (IDENT.is_match(t)
        && q.contains(|c: char| c.is_ascii_uppercase() || c == '_' || c == '.'))
        || FILE_LINE.is_match(t)
    {
        "symbol"
    } else {
        "find"
    };
    // the hub call starts first and runs while the store answers
    let (found, hub_answer) = std::thread::scope(|scope| {
        let asking = match (id, ctx.call_hub) {
            (None, Some(call_hub)) => {
                Some(scope.spawn(move || call_hub(&json!({"mode": mode, "q": t}))))
            }
            _ => None,
        };
        let found = s.search(q, &opts);
        (found, asking.and_then(|h| h.join().ok()).flatten())
    });
    let Ok(found) = found else {
        return fail("tìm trong kho output lỗi");
    };
    let code = if id.is_some() {
        None
    } else {
        Some(code_from(hub_answer.as_ref()))
    };
    let mut terms = terms_of_query(q);
    if let Some(items) = code
        .as_ref()
        .and_then(|c| c.get("items"))
        .and_then(Value::as_array)
    {
        terms.extend(terms_of_code(items));
    }
    let ranked = rank_hits(found.hits, &terms);
    let start = args
        .get("cursor")
        .and_then(Value::as_str)
        .and_then(|c| c.trim().parse::<f64>().ok())
        .filter(|c| c.fract() == 0.0 && *c > 0.0)
        .map_or(0, |c| c as usize);
    let output = page(
        &ranked,
        start,
        if code.is_some() {
            OUTPUT_BUDGET
        } else {
            OUTPUT_ONLY_BUDGET
        },
        q,
    );
    let reply = match code {
        Some(code) => json!({"output": output, "code": code}),
        None => json!({"output": output}),
    }
    .to_string();
    if reply.len() > limit {
        return fail("kết quả vượt giới hạn trả lời");
    }
    let source: usize = output["hits"].as_array().map_or(0, |h| {
        h.iter()
            .map(|x| x["text"].as_str().map_or(0, str::len))
            .sum()
    });
    report_usage("hub_find_output", reply.len() as u64, source as u64);
    let _ = s.record_usage(
        &ctx.session,
        "hub_find_output",
        reply.len() as i64,
        source as i64,
    ); // best effort
    ok(reply)
}
