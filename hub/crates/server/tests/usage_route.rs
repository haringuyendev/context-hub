//! Port of tests/server-usage-route.test.ts.
mod common;

use common::Http;
use serde_json::{json, Value};

async fn post(h: &Http, body: Value, token: Option<&str>) -> common::Resp {
    h.post("/api/usage", token, &body).await
}

#[tokio::test]
async fn records_sizes_for_the_caller() {
    let h = Http::new();
    let r = post(
        &h,
        json!({ "tool": "hub_exec", "served": 900, "source": 120000 }),
        Some(&h.dev),
    )
    .await;
    assert_eq!(r.pair(), (200, json!({ "ok": true })));
    let rows: Vec<(String, i64, i64, i64)> = h
        .store
        .read(|c| {
            let mut st =
                c.prepare("SELECT tool, served_bytes, source_bytes, user_id FROM usage")?;
            let rows = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .unwrap();
    assert_eq!(
        rows,
        vec![("hub_exec".to_string(), 900, 120000, h.dev_user().id)]
    );
}

#[tokio::test]
async fn rejects_unknown_tool_names_and_non_integer_sizes_with_400() {
    let h = Http::new();
    let t = Some(h.dev.as_str());
    for body in [
        json!({ "tool": "x", "served": 1, "source": 1 }),
        json!({ "tool": "hub_exec", "served": -1, "source": 1 }),
        json!({ "tool": "hub_exec", "served": 1.5, "source": 1 }),
        json!({ "tool": "hub_exec", "served": "1", "source": 1 }),
        json!({ "tool": "hub_exec", "served": 1 }),
        json!({ "served": 1, "source": 1 }),
    ] {
        assert_eq!(post(&h, body.clone(), t).await.status, 400, "{body}");
    }
    assert_eq!(h.count("SELECT count(*) FROM usage"), 0);
}

#[tokio::test]
async fn accepts_every_allowed_tool_name() {
    let h = Http::new();
    for tool in [
        "hub_exec",
        "hub_batch",
        "hub_index",
        "hub_fetch",
        "hub_find_output",
        "hub_resume",
        "hub_stats",
        "hub_doctor",
        "hub_purge",
        "hook_deny",
        "hook_replace",
    ] {
        assert_eq!(
            post(
                &h,
                json!({ "tool": tool, "served": 0, "source": 0 }),
                Some(&h.dev)
            )
            .await
            .status,
            200,
            "{tool}"
        );
    }
}

#[tokio::test]
async fn still_accepts_hub_run_from_plugins_up_to_0_3_0() {
    let h = Http::new();
    assert_eq!(
        post(
            &h,
            json!({ "tool": "hub_exec", "served": 1, "source": 2 }),
            Some(&h.dev)
        )
        .await
        .status,
        200
    );
    assert_eq!(
        post(
            &h,
            json!({ "tool": "hub_run", "served": 1, "source": 2 }),
            Some(&h.dev)
        )
        .await
        .status,
        200
    );
}

#[tokio::test]
async fn an_integer_written_with_a_fraction_part_counts_as_in_javascript() {
    let h = Http::new();
    let raw = r#"{"tool":"hub_exec","served":2.0,"source":3.0}"#;
    assert_eq!(
        h.raw_json("POST", "/api/usage", Some(&h.dev), raw)
            .await
            .status,
        200
    );
    assert_eq!(
        h.count("SELECT served_bytes * 10 + source_bytes FROM usage"),
        23
    );
}

#[tokio::test]
async fn extra_fields_such_as_text_are_never_stored() {
    let h = Http::new();
    post(
        &h,
        json!({ "tool": "hub_exec", "served": 1, "source": 2, "text": "SECRET" }),
        Some(&h.dev),
    )
    .await;
    let all: String = h
        .store
        .read(|c| {
            let mut st = c.prepare("SELECT * FROM usage")?;
            let n = st.column_count();
            let rows = st
                .query_map([], |r| {
                    Ok((0..n)
                        .map(|i| format!("{:?}", r.get_ref(i).unwrap()))
                        .collect::<Vec<_>>()
                        .join(","))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows.join("\n"))
        })
        .unwrap();
    assert!(!all.contains("SECRET"));
    assert_eq!(h.count("SELECT count(*) FROM usage"), 1);
}

#[tokio::test]
async fn needs_a_token() {
    let h = Http::new();
    assert_eq!(
        post(
            &h,
            json!({ "tool": "hub_exec", "served": 1, "source": 1 }),
            None
        )
        .await
        .status,
        401
    );
}
