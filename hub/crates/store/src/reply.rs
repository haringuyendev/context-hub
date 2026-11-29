//! The cap every read tool's reply must fit in, and the paging that keeps it there (src/reply.ts). A reply that fits is the
//! plain list or object it always was; one that does not becomes `{ items, more }` (or the object plus a `more` key), where
//! `more` is the exact call to make for the next page. Lives in the store because flows, impact and source page their own
//! answers; the server's `Reply` wraps it.
use crate::auth::HttpError;
use crate::queries::r#ref::{base64url_decode, base64url_encode};
use anyhow::Result;
use hmac::{Hmac, Mac};
use serde_json::{json, Map, Value};
use sha2::Sha256;
use std::sync::OnceLock;

pub const MAX_REPLY_BYTES: usize = 4096;

/// Room kept for list items when the base of an object page is too big: the base is cut to leave this much.
const MIN_ITEM_ROOM: usize = 1024;

/// The call that returns the next page: `key` binds the cursor when several calls share one `tool` (the `hub` modes);
/// it defaults to `tool`.
#[derive(Debug, Clone)]
pub struct Call {
    pub tool: String,
    pub args: Map<String, Value>,
    pub key: Option<String>,
}

impl Call {
    pub fn new(tool: &str, args: Value) -> Call {
        Call {
            tool: tool.into(),
            args: args.as_object().cloned().unwrap_or_default(),
            key: None,
        }
    }
    pub fn keyed(tool: &str, key: &str, args: Value) -> Call {
        Call {
            key: Some(key.into()),
            ..Call::new(tool, args)
        }
    }
    fn key(&self) -> &str {
        self.key.as_deref().unwrap_or(&self.tool)
    }
}

fn secret() -> &'static [u8; 32] {
    static SECRET: OnceLock<[u8; 32]> = OnceLock::new();
    SECRET.get_or_init(|| {
        let mut b = [0u8; 32];
        getrandom::fill(&mut b).expect("random source");
        b
    })
}

fn mac(tool: &str, start: usize) -> String {
    let mut m = Hmac::<Sha256>::new_from_slice(secret()).expect("any key length");
    m.update(format!("{tool}\n{start}").as_bytes());
    base64url_encode(&m.finalize().into_bytes())
        .chars()
        .take(16)
        .collect()
}

/// An opaque position in `tool`'s result: bound to the tool and tamper-evident (valid for this process only).
pub fn encode_cursor(tool: &str, start: usize) -> String {
    base64url_encode(
        json!({ "t": tool, "s": start, "h": mac(tool, start) })
            .to_string()
            .as_bytes(),
    )
}

/// The start offset a cursor stands for; `None` is the first page.
pub fn decode_cursor(tool: &str, cursor: Option<&str>) -> Result<usize> {
    let Some(cursor) = cursor else { return Ok(0) };
    let parsed = base64url_decode(cursor).and_then(|b| serde_json::from_slice::<Value>(&b).ok());
    if let Some(c) = parsed {
        let start = c.get("s").and_then(Value::as_u64);
        if c.get("t").and_then(Value::as_str) == Some(tool) {
            if let (Some(s), Some(h)) = (start, c.get("h").and_then(Value::as_str)) {
                if h == mac(tool, s as usize) {
                    return Ok(s as usize);
                }
            }
        }
    }
    Err(HttpError::new(422, "invalid_field:cursor").into())
}

pub fn bytes_of(v: &Value) -> usize {
    serde_json::to_string(v).map(|s| s.len()).unwrap_or(0)
}

/// `text` cut to at most `max_bytes` of UTF-8, on a character boundary.
pub fn cut_text(text: &str, max_bytes: usize) -> String {
    let mut used = 0;
    let mut out = String::new();
    for ch in text.chars() {
        let n = ch.len_utf8();
        if used + n > max_bytes {
            break;
        }
        used += n;
        out.push(ch);
    }
    out
}

/// Pointers to every string leaf of `v`.
fn leaves(v: &Value, path: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                path.push(k.clone());
                if x.is_string() {
                    out.push(path.clone());
                } else {
                    leaves(x, path, out);
                }
                path.pop();
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                path.push(i.to_string());
                if x.is_string() {
                    out.push(path.clone());
                } else {
                    leaves(x, path, out);
                }
                path.pop();
            }
        }
        _ => {}
    }
}

fn at_path<'a>(v: &'a mut Value, path: &[String]) -> &'a mut Value {
    let mut cur = v;
    for p in path {
        cur = match cur {
            Value::Object(m) => m.get_mut(p).expect("path"),
            Value::Array(a) => &mut a[p.parse::<usize>().expect("index")],
            _ => unreachable!(),
        };
    }
    cur
}

/// A copy of `item` whose longest text fields are cut until it is at most `budget` bytes; the flag says whether any was.
pub fn shrink(item: &Value, budget: usize) -> (Value, bool) {
    let mut copy = item.clone();
    let mut all = Vec::new();
    leaves(&copy, &mut Vec::new(), &mut all);
    let mut cut = false;
    loop {
        let size = bytes_of(&copy);
        if size <= budget {
            break;
        }
        let mut longest: Option<&Vec<String>> = None;
        let mut longest_bytes = 0;
        for p in &all {
            let n = at_path(&mut copy, p).as_str().map_or(0, str::len);
            if n > longest_bytes {
                longest = Some(p);
                longest_bytes = n;
            }
        }
        let Some(p) = longest else { break };
        if longest_bytes == 0 {
            break;
        }
        let leaf = at_path(&mut copy, p);
        let cut_to = longest_bytes.saturating_sub(size - budget);
        *leaf = Value::String(cut_text(leaf.as_str().unwrap_or(""), cut_to));
        cut = true;
    }
    (copy, cut)
}

pub fn more_for(call: &Call, next: usize) -> Value {
    let mut args = call.args.clone();
    args.insert(
        "cursor".into(),
        Value::String(encode_cursor(call.key(), next)),
    );
    json!({ "tool": call.tool, "args": args })
}

/// How many of `sizes` (in order) fit in `room` bytes, each costing its size plus a comma. At least one item is always
/// taken, so a page never stalls; `alone` says that one did not fit by itself.
fn take(sizes: &[usize], room: usize) -> (usize, bool) {
    let (mut used, mut count) = (0usize, 0usize);
    while count < sizes.len() && used + sizes[count] + usize::from(count > 0) <= room {
        used += sizes[count] + usize::from(count > 0);
        count += 1;
    }
    if count == 0 {
        (1, true)
    } else {
        (count, false)
    }
}

/// `items` from `start` on, as the plain list if all of it fits, else one page `{ items, more }`.
pub fn page_items(items: &[Value], call: &Call, start: usize, cap: usize) -> Value {
    let rest = &items[start.min(items.len())..];
    let full = bytes_of(&Value::Array(items.to_vec()));
    if start == 0 && full <= cap {
        return Value::Array(rest.to_vec());
    }
    if rest.is_empty() || bytes_of(&json!({ "items": rest })) <= cap {
        return json!({ "items": rest });
    }
    let envelope =
        bytes_of(&json!({ "items": [], "more": more_for(call, items.len()), "truncated": true }));
    let room = cap.saturating_sub(envelope);
    let sizes: Vec<usize> = rest.iter().map(bytes_of).collect();
    let (count, alone) = take(&sizes, room);
    let next = start + count;
    let more = (next < items.len()).then(|| more_for(call, next));
    let mut page = Map::new();
    if alone {
        let (item, cut) = shrink(&rest[0], room);
        page.insert("items".into(), json!([item]));
        if let Some(m) = more {
            page.insert("more".into(), m);
        }
        if cut {
            page.insert("truncated".into(), Value::Bool(true));
        }
    } else {
        page.insert("items".into(), Value::Array(rest[..count].to_vec()));
        if let Some(m) = more {
            page.insert("more".into(), m);
        }
    }
    Value::Object(page)
}

/// An object whose `lists` (key -> its full array) are paged as one run, in key order, from `start`. It is returned as is
/// if it fits; otherwise each list holds only its share of the page and `more` says how to fetch the next one. Lists wholly
/// before `start` come back empty.
pub fn page_object(
    base: &Value,
    lists: &[(String, Vec<Value>)],
    call: &Call,
    start: usize,
    cap: usize,
) -> Value {
    let base_map = base.as_object().cloned().unwrap_or_default();
    let mut full = base_map.clone();
    for (k, l) in lists {
        full.insert(k.clone(), Value::Array(l.clone()));
    }
    let full_bytes = bytes_of(&Value::Object(full.clone()));
    if start == 0 && full_bytes <= cap {
        return Value::Object(full);
    }
    let flat: Vec<(usize, &Value)> = lists
        .iter()
        .enumerate()
        .flat_map(|(i, (_, l))| l.iter().map(move |x| (i, x)))
        .collect();
    let shell_of = |b: &Map<String, Value>, extra: Vec<(&str, Value)>| {
        let mut m = b.clone();
        for (k, _) in lists {
            m.insert(k.clone(), Value::Array(Vec::new()));
        }
        for (k, v) in extra {
            m.insert(k.into(), v);
        }
        Value::Object(m)
    };
    // A base that alone leaves no room for a list item has its text cut first, so a page never passes the cap.
    let reserve = bytes_of(&shell_of(
        &base_map,
        vec![
            ("more", more_for(call, flat.len())),
            ("truncated", Value::Bool(true)),
        ],
    ));
    let mut fitted: Option<(Map<String, Value>, bool)> = None;
    if reserve > cap.saturating_sub(MIN_ITEM_ROOM) {
        let budget = cap
            .saturating_sub(MIN_ITEM_ROOM)
            .saturating_sub(reserve - bytes_of(base));
        let (v, cut) = shrink(base, budget);
        fitted = Some((v.as_object().cloned().unwrap_or_default(), cut));
    }
    let shell_base = fitted.as_ref().map_or(&base_map, |f| &f.0);
    let room = cap.saturating_sub(bytes_of(&shell_of(
        shell_base,
        vec![
            ("more", more_for(call, flat.len())),
            ("truncated", Value::Bool(true)),
        ],
    )));
    let rest = &flat[start.min(flat.len())..];
    let sizes: Vec<usize> = rest.iter().map(|e| bytes_of(e.1)).collect();
    let (count, alone) = take(&sizes, room);
    let taken = &rest[..count.min(rest.len())];
    let next = start + taken.len();

    let mut truncated = fitted.as_ref().is_some_and(|f| f.1);
    let mut page: Vec<Vec<Value>> = vec![Vec::new(); lists.len()];
    for (i, item) in taken {
        if alone {
            let (s, cut) = shrink(item, room);
            truncated |= cut;
            page[*i].push(s);
        } else {
            page[*i].push((*item).clone());
        }
    }
    let mut extra: Vec<(&str, Value)> = Vec::new();
    let mut shell = shell_of(shell_base, Vec::new());
    if let Value::Object(m) = &mut shell {
        for ((k, _), items) in lists.iter().zip(page) {
            m.insert(k.clone(), Value::Array(items));
        }
    }
    if next < flat.len() {
        extra.push(("more", more_for(call, next)));
    }
    if truncated {
        extra.push(("truncated", Value::Bool(true)));
    }
    if let Value::Object(m) = &mut shell {
        for (k, v) in extra {
            m.insert(k.into(), v);
        }
    }
    shell
}
