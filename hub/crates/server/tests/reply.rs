//! Port of tests/server-reply.test.ts
mod common;

use base64::Engine;
use common::{bytes, synthetic_hub, HubOptions};
use ctxhub_server::mcp::reply::{
    cap, cut_text, decode_cursor, encode_cursor, page_items, page_object, Call, MAX_REPLY_BYTES,
};
use ctxhub_server::mcp::tool_calls::result_count;
use ctxhub_store::auth::HttpError;
use serde_json::{json, Value};

fn call_with(extra: Value) -> Call {
    let mut args = json!({ "project": "his" });
    for (k, v) in extra.as_object().into_iter().flatten() {
        args[k] = v.clone();
    }
    Call::new("hub_features", args)
}

fn call() -> Call {
    call_with(json!({}))
}

fn rows(n: usize, text: &str) -> Vec<Value> {
    (0..n).map(|i| json!({ "id": i, "text": text })).collect()
}

fn hundred() -> String {
    "x".repeat(100)
}

fn expect_cursor_error(r: anyhow::Result<usize>) {
    let e = r.expect_err("expected HttpError");
    let h = e.downcast_ref::<HttpError>().expect("HttpError");
    assert_eq!(
        (h.status, h.message.as_str()),
        (422, "invalid_field:cursor")
    );
}

fn items_of(page: &Value) -> Vec<Value> {
    page["items"].as_array().cloned().unwrap_or_default()
}

#[test]
fn a_list_that_fits_is_returned_as_the_plain_list() {
    let list = rows(5, &hundred());
    assert_eq!(
        page_items(&list, &call(), 0, MAX_REPLY_BYTES),
        Value::Array(list)
    );
}

#[test]
fn a_reply_never_exceeds_4096_bytes_of_json() {
    for n in [50, 500, 5000] {
        let r = page_items(&rows(n, &hundred()), &call(), 0, MAX_REPLY_BYTES);
        assert!(!r.is_array());
        assert!(bytes(&r) <= MAX_REPLY_BYTES, "{n}: {}", bytes(&r));
        assert!(r.get("more").is_some());
    }
}

#[test]
fn no_item_is_cut() {
    let list = rows(100, &hundred());
    let r = page_items(&list, &call(), 0, MAX_REPLY_BYTES);
    assert!(r.get("truncated").is_none());
    assert_eq!(items_of(&r), list[..items_of(&r).len()].to_vec());
}

#[test]
fn more_holds_the_same_tool_and_arguments_plus_a_cursor() {
    let r = page_items(
        &rows(100, &hundred()),
        &call_with(json!({ "q": "a" })),
        0,
        MAX_REPLY_BYTES,
    );
    assert_eq!(r["more"]["tool"], "hub_features");
    assert_eq!(r["more"]["args"]["project"], "his");
    assert_eq!(r["more"]["args"]["q"], "a");
    assert!(r["more"]["args"]["cursor"].is_string());
}

#[test]
fn two_pages_in_a_row_neither_repeat_nor_skip_an_item() {
    let list = rows(100, &hundred());
    let mut seen: Vec<i64> = Vec::new();
    let (mut start, mut pages) = (0, 0);
    loop {
        let r = page_items(&list, &call(), start, MAX_REPLY_BYTES);
        pages += 1;
        let items = if r.is_array() {
            r.as_array().unwrap().clone()
        } else {
            items_of(&r)
        };
        seen.extend(items.iter().map(|i| i["id"].as_i64().unwrap()));
        let Some(more) = r.get("more") else { break };
        start = decode_cursor("hub_features", more["args"]["cursor"].as_str()).unwrap();
    }
    assert!(pages > 2);
    assert_eq!(seen, (0..100).collect::<Vec<i64>>());
}

#[test]
fn a_cursor_made_for_another_tool_is_refused_naming_the_field() {
    expect_cursor_error(decode_cursor(
        "hub_search",
        Some(&encode_cursor("hub_features", 3)),
    ));
}

#[test]
fn a_cursor_that_was_tampered_with_is_refused_naming_the_field() {
    let good = encode_cursor("hub_features", 3);
    assert_eq!(decode_cursor("hub_features", Some(&good)).unwrap(), 3);
    let url = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let mut json: Value = serde_json::from_slice(&url.decode(&good).unwrap()).unwrap();
    json["s"] = json!(9);
    let edited = url.encode(serde_json::to_vec(&json).unwrap());
    expect_cursor_error(decode_cursor("hub_features", Some(&edited)));
    expect_cursor_error(decode_cursor("hub_features", Some("not-a-cursor")));
    expect_cursor_error(decode_cursor("hub_features", Some("")));
}

#[test]
fn vietnamese_text_is_counted_in_bytes_not_characters() {
    let vn = rows(60, &"Kê đơn thuốc nội trú ".repeat(5));
    let r = page_items(&vn, &call(), 0, MAX_REPLY_BYTES);
    assert!(bytes(&r) <= MAX_REPLY_BYTES);
    assert!(r.to_string().chars().count() < bytes(&r));
    assert!(items_of(&r).len() < 60);
}

#[test]
fn one_item_larger_than_the_cap_comes_alone_cut_on_a_character_boundary_marked_truncated() {
    let big = json!({ "id": 1, "text": "Ệ".repeat(5000) });
    let r = page_items(
        &[big, json!({ "id": 2, "text": "next" })],
        &call(),
        0,
        MAX_REPLY_BYTES,
    );
    assert_eq!(items_of(&r).len(), 1);
    assert_eq!(r["truncated"], true);
    assert!(r.get("more").is_some());
    assert!(bytes(&r) <= MAX_REPLY_BYTES);
    let text = items_of(&r)[0]["text"].as_str().unwrap().to_string();
    assert!(!text.is_empty());
    assert!(text.chars().all(|c| c == 'Ệ'));
    assert_eq!(
        decode_cursor("hub_features", r["more"]["args"]["cursor"].as_str()).unwrap(),
        1
    );
}

#[test]
fn cut_text_cuts_by_character_and_never_splits_one() {
    assert_eq!(cut_text("abc", 10), "abc");
    assert_eq!(cut_text(&"Ệ".repeat(10), 7), "ỆỆ");
    assert_eq!(cut_text("😀😀", 5), "😀");
}

#[test]
fn cap_cuts_a_text_to_the_byte_cap_and_returns_the_cursor_of_the_cut() {
    let (same, none) = cap("abc".to_string(), 10);
    assert_eq!((same.as_str(), none), ("abc", None));
    let (cut, cursor) = cap("Ệ".repeat(10), 7);
    assert_eq!(cut, "ỆỆ");
    assert_eq!(
        decode_cursor("cap", Some(&cursor.expect("a cut text has a cursor").0)).unwrap(),
        6
    );
}

#[test]
fn an_object_that_fits_gains_no_key() {
    let endpoints = vec![json!({ "a": 1 })];
    let base = json!({ "code": "A01F00001", "name": "x", "endpoints": endpoints, "entities": [] });
    let r = page_object(
        &json!({ "code": "A01F00001", "name": "x" }),
        &[("endpoints".into(), endpoints), ("entities".into(), vec![])],
        &call(),
        0,
        MAX_REPLY_BYTES,
    );
    assert_eq!(r, base);
    assert_eq!(
        r.as_object().unwrap().keys().collect::<Vec<_>>(),
        base.as_object().unwrap().keys().collect::<Vec<_>>()
    );
}

#[test]
fn an_object_that_does_not_fit_gains_more_and_stays_within_the_cap() {
    let eps = rows(100, &hundred());
    let lists = [
        ("endpoints".to_string(), eps.clone()),
        ("entities".to_string(), rows(3, &hundred())),
    ];
    let base = json!({ "code": "A01F00001" });
    let r = page_object(&base, &lists, &call(), 0, MAX_REPLY_BYTES);
    assert!(bytes(&r) <= MAX_REPLY_BYTES);
    assert_eq!(r["code"], "A01F00001");
    assert!(r.get("more").is_some());
    let start = decode_cursor("hub_features", r["more"]["args"]["cursor"].as_str()).unwrap();
    let next = page_object(&base, &lists, &call(), start, MAX_REPLY_BYTES);
    assert_eq!(
        next["endpoints"][0],
        eps[r["endpoints"].as_array().unwrap().len()]
    );
}

#[test]
fn page_object_shrinks_a_base_that_leaves_no_room_instead_of_overflowing() {
    let out = page_object(
        &json!({ "title": "x".repeat(6000) }),
        &[(
            "rows".to_string(),
            vec![json!({ "n": 1 }), json!({ "n": 2 })],
        )],
        &Call::new("t", json!({})),
        0,
        MAX_REPLY_BYTES,
    );
    assert!(bytes(&out) <= MAX_REPLY_BYTES);
    assert_eq!(out["truncated"], true);
}

#[test]
fn result_count_counts_the_items_of_a_paged_reply() {
    assert_eq!(
        result_count(&json!({ "items": [1, 2, 3], "more": { "tool": "t", "args": {} } })),
        3
    );
    assert_eq!(result_count(&json!([1, 2])), 2);
    assert_eq!(result_count(&json!({ "items": [], "reason": "none" })), 0);
    assert_eq!(result_count(&json!({ "a": 1 })), 1);
}

#[test]
fn synthetic_hub_serves_a_built_hub_through_the_mcp_tools() {
    let hub = synthetic_hub(HubOptions {
        features: 4,
        endpoints_per_feature: 2,
        repos: 2,
        branches_per_repo: 2,
        ..Default::default()
    });
    let r = hub.call("hub_projects", json!({}));
    assert!(!r.is_error);
    assert!(r.text.len() > 2);
}
