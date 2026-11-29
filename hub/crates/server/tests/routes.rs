//! The HTTP halves that the earlier ports left for the routes: tests/server-fast-search-ingest.test.ts ("POST /api/submit-discovery refuses BA and ingests
//! Graphify graph.json", "hub_submit kind discovery-graph logs payload byte size only and rejects secrets" over /mcp), server-hint.test.ts ("GET /api/hint", "GET /api/hint kind=file and kind=error"), server-handoff.test.ts (the statuses of GET /api/handoff,
//! max_bytes, self=1, no secret in the packet), server-sessions.test.ts (POST /api/session/records and GET /api/session/<id>: stored, masked, twice, ba, bad
//! records) and server-read-caps.test.ts ("a small state is byte-for-byte what GET /api/state returns"). The masking and timing cases of server-sessions run on
//! the store in tests/sessions.rs; here are the ones that need the routes.
mod common;

use common::{gz_json, mini_his_v1_v2, Http};
use ctxhub_store::auth::user_by_token;
use ctxhub_store::handoff::{build_handoff, render_handoff_default};
use ctxhub_store::knowledge::put_knowledge;
use ctxhub_store::sessions::{ingest_records, now_ms};
use ctxhub_store::submit::{ingest_code_index, CodeIndexSubmission};
use serde_json::{json, Value};
use std::cell::Cell;

fn pair(status: u16, body: Value) -> (u16, Value) {
    (status, body)
}

// ---- POST /api/submit-discovery ----

// tests/server-fast-search-ingest.test.ts, "hub_submit kind discovery-graph logs payload byte size only and rejects secrets": the MCP half, sent over /mcp.
#[tokio::test]
async fn hub_submit_kind_discovery_graph_logs_payload_byte_size_only_and_rejects_secrets() {
    let h = Http::new();
    let payload = json!({ "nodes": [{ "id": "go:main", "label": "StartServer", "source_file": "cmd/main.go", "source_location": "L12" }], "links": [] }).to_string();
    let r = h.mcp_tool(&h.dev, "hub_submit", json!({ "kind": "discovery-graph", "project": "his", "repo": "go-gw", "commit": "g1", "discovery_graph_json": payload })).await;
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        (
            r.data["status"].as_str(),
            r.data["producer"].as_str(),
            r.data["nodes"].as_i64()
        ),
        (Some("created"), Some("graphify-v1"), Some(1))
    );

    let logged: String = h
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT args_json FROM tool_log WHERE tool = 'hub_submit' ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert!(!logged.contains("StartServer"), "{logged}");
    assert_eq!(
        serde_json::from_str::<Value>(&logged).unwrap()["discovery_graph_json"],
        json!({ "bytes": payload.len() })
    );

    let secret = format!("AKIA{}", "1234567890ABCDEF");
    let bad_graph = json!({ "nodes": [{ "id": "x", "label": secret }], "links": [] }).to_string();
    let bad = h.mcp_tool(&h.dev, "hub_submit", json!({ "kind": "discovery-graph", "project": "his", "repo": "go-gw", "discovery_graph_json": bad_graph })).await;
    assert!(bad.is_error);
    assert_eq!(
        (bad.data["error"].as_i64(), bad.data["reason"].as_str()),
        (Some(422), Some("secret_found"))
    );
}

#[tokio::test]
async fn post_api_submit_discovery_refuses_ba_and_ingests_graphify_graph_json_for_a_polyglot_repo()
{
    let h = Http::new();
    let cfg = json!({ "project": "his", "repo": "py-ml", "origin": "git@example.com:org/py-ml.git", "conventions": "generic", "default_branch": "main", "exclude": [], "feature_regex": "" });
    ctxhub_store::repos::enroll_repo(
        &h.store,
        &h.dev_user(),
        &serde_json::from_value(cfg).unwrap(),
        false,
    )
    .unwrap();
    let graph = json!({
        "directed": true,
        "nodes": [
            { "id": "py:train", "label": "train_model", "source_file": "ml/train.py", "source_location": "L10", "file_type": "code" },
            { "id": "py:eval", "label": "evaluate_auc", "source_file": "ml/eval.py", "source_location": "L25", "file_type": "code" },
        ],
        "links": [{ "source": "py:train", "target": "py:eval", "relation": "calls", "confidence": "EXTRACTED" }],
    });
    let post = |token: &str, extra: Value| {
        let mut body = json!({ "project": "his", "repo": "py-ml", "graph": graph });
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        let (h, token) = (&h, token.to_string());
        async move { h.post("/api/submit-discovery", Some(&token), &body).await }
    };
    assert_eq!(post(&h.ba, json!({})).await.status, 403);
    let ok = post(&h.dev, json!({ "commit": "py1" })).await;
    assert_eq!(ok.status, 200);
    let body = ok.json();
    assert_eq!(
        (
            body["status"].clone(),
            body["producer"].clone(),
            body["nodes"].clone()
        ),
        (json!("created"), json!("graphify-v1"), json!(2))
    );
    assert_eq!(
        body.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["id", "status", "producer", "nodes", "edges", "communities"]
    );
    assert_eq!(
        post(&h.dev, json!({ "commit": "py2", "ancestors": ["py1"] }))
            .await
            .json()["status"],
        "replaced"
    );
    // a stale commit is not let overwrite
    assert_eq!(
        post(&h.dev, json!({ "commit": "py1" })).await.json()["status"],
        "stale"
    );
}

#[tokio::test]
async fn post_api_submit_discovery_checks_its_input_in_bun_s_order() {
    let h = Http::new();
    let t = Some(h.dev.as_str());
    let graph = json!({ "nodes": [], "links": [] });
    assert_eq!(
        h.post(
            "/api/submit-discovery",
            t,
            &json!({ "project": "his", "repo": "r" })
        )
        .await
        .pair(),
        pair(
            422,
            json!({ "error": 422, "reason": "missing_field:graph" })
        )
    );
    assert_eq!(
        h.post(
            "/api/submit-discovery",
            t,
            &json!({ "graph": graph, "ancestors": "x" })
        )
        .await
        .json()["reason"],
        "invalid_field:ancestors"
    );
    assert_eq!(
        h.post("/api/submit-discovery", t, &json!({ "graph": graph }))
            .await
            .json()["reason"],
        "missing_field:project"
    );
    assert_eq!(
        h.post(
            "/api/submit-discovery",
            t,
            &json!({ "project": "his", "graph": graph })
        )
        .await
        .json()["reason"],
        "missing_field:repo"
    );
    assert_eq!(
        h.post(
            "/api/submit-discovery",
            t,
            &json!({ "project": "his", "repo": "r", "graph": graph, "ancestors": [1] })
        )
        .await
        .json()["reason"],
        "invalid_field:ancestors"
    );
    assert_eq!(
        h.post(
            "/api/submit-discovery",
            t,
            &json!({ "project": "nope", "repo": "r", "graph": graph })
        )
        .await
        .json()["reason"],
        "project_not_found"
    );
    // the graph may come as discovery_graph, and the body limit is 16 MB, not the 256 KB of the other routes
    let big = json!({ "project": "his", "repo": "r", "discovery_graph": { "nodes": [], "links": [], "pad": "x".repeat(400 * 1024) } });
    assert_ne!(h.post("/api/submit-discovery", t, &big).await.status, 413);
}

// ---- GET /api/hint ----

fn hint_hub() -> (Http, String) {
    let h = Http::new();
    let (v1, _) = mini_his_v1_v2();
    ingest_code_index(
        &h.store,
        h.dir.path(),
        &CodeIndexSubmission {
            user_id: h.dev_user().id,
            project: "his",
            index_gz: &gz_json(&serde_json::to_value(&v1).unwrap()),
            summary: "s",
        },
    )
    .unwrap();
    (h, v1.repo)
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else if b == b' ' {
                "+".to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

#[tokio::test]
async fn the_hint_endpoint_needs_a_token() {
    let (h, repo) = hint_hub();
    let q = |name: &str| {
        format!(
            "/api/hint?kind=name&project=his&repo={}&q={}",
            urlencode(&repo),
            urlencode(name)
        )
    };
    assert_eq!(h.get(&q("CUPrescription"), None).await.status, 401);
    let res = h.get(&q("CUPrescription"), Some(&h.ba)).await; // any signed-in role, a BA too
    assert_eq!(res.status, 200);
    assert_eq!(res.json()["name"], "CUPrescription");
    assert_eq!(h.get(&q("NoSuchThing"), Some(&h.ba)).await.status, 404);
    assert_eq!(
        h.get(
            &q("CUPrescription").replace("kind=name", "kind=x"),
            Some(&h.ba)
        )
        .await
        .status,
        422
    );
}

#[tokio::test]
async fn the_hint_routes_check_their_parameters() {
    let (h, repo) = hint_hub();
    let t = Some(h.dev.as_str());
    assert_eq!(
        h.get("/api/hint?project=his&repo=x", t).await.json()["reason"],
        "missing_field:kind"
    );
    assert_eq!(
        h.get(&format!("/api/hint?kind=name&project=his&repo={repo}"), t)
            .await
            .json()["reason"],
        "missing_field:q"
    );
    assert_eq!(
        h.get(
            &format!(
                "/api/hint?kind=name&project=his&repo={repo}&q={}",
                "q".repeat(201)
            ),
            t
        )
        .await
        .json()["reason"],
        "invalid_field:q"
    );
    assert_eq!(
        h.get(
            &format!(
                "/api/hint?kind=file&project=his&repo={repo}&path={}",
                "p".repeat(501)
            ),
            t
        )
        .await
        .json()["reason"],
        "invalid_field:path"
    );
    assert_eq!(
        h.get("/api/hint?kind=name&repo=x&q=a", t).await.json()["reason"],
        "missing_field:project"
    );
}

#[tokio::test]
async fn the_hint_routes_answer_200_with_the_line_404_with_none_422_for_a_long_error_line() {
    let h = Http::new();
    put_knowledge(&h.store, h.dir.path(), &h.dev_user(), &json!({ "project": "his", "kind": "decision", "title": "Giữ Save", "body": "b", "refs": { "files": ["src/A.cs"] } }), None).unwrap();
    let t = Some(h.dev.as_str());
    let ok = h
        .get(
            "/api/hint?kind=file&project=his&repo=his&path=src%2FA.cs",
            t,
        )
        .await;
    assert_eq!(ok.status, 200);
    assert!(ok.json()["line"].as_str().unwrap().contains("Giữ Save"));
    assert_eq!(
        h.get(
            "/api/hint?kind=file&project=his&repo=his&path=src%2FZ.cs",
            t
        )
        .await
        .status,
        404
    );
    assert_eq!(
        h.get(
            "/api/hint?kind=error&project=his&repo=his&error_line=error%3A+x+y+z",
            t
        )
        .await
        .status,
        404
    );
    assert_eq!(
        h.get(
            &format!(
                "/api/hint?kind=error&project=his&repo=his&error_line={}",
                "e".repeat(600)
            ),
            t
        )
        .await
        .status,
        422
    );
}

// ---- POST /api/session/records, GET /api/session/<id>, GET /api/handoff ----

thread_local! {
    static SEQ: Cell<i64> = const { Cell::new(0) };
}

fn sess_hub() -> Http {
    SEQ.with(|s| s.set(0));
    Http::with_projects(&[("medviet", "M")])
}

fn rec(seq: i64, over: Value) -> Value {
    let mut r = json!({ "seq": seq, "kind": "user", "label": "human", "text": format!("record {seq}"), "at": ctxhub_store::queries::history::iso_of(now_ms()) });
    for (k, v) in over.as_object().unwrap() {
        if v.is_null() {
            r.as_object_mut().unwrap().remove(k);
        } else {
            r[k] = v.clone();
        }
    }
    r
}

fn batch(records: Vec<Value>, over: Value) -> Value {
    let mut b = json!({ "agent": "claude-code", "session": "sess-1", "project": "medviet", "repo": "his", "branch": "main", "head": "abc123", "records": records });
    for (k, v) in over.as_object().unwrap() {
        b[k] = v.clone();
    }
    b
}

#[tokio::test]
async fn a_batch_is_stored_with_secrets_masked() {
    let h = sess_hub();
    let res = h
        .post(
            "/api/session/records",
            Some(&h.dev),
            &batch(
                vec![
                    rec(1, json!({ "text": "dùng cấu hình sau\npassword = hunter2hunter2\nxong" })),
                    rec(2, json!({ "kind": "edit", "label": "tool", "text": null, "file": "src/a.cs", "line": 3, "end_line": 9 })),
                ],
                json!({}),
            ),
        )
        .await;
    assert_eq!(
        res.pair(),
        pair(200, json!({ "stored": 2, "duplicates": 0, "rejected": 0 }))
    );
    let view = h.get("/api/session/1", Some(&h.dev)).await.json();
    assert_eq!(view["agent"], "claude-code");
    assert_eq!(view["records"].as_array().unwrap().len(), 2);
    assert_eq!(
        view["records"][0]["text"],
        "dùng cấu hình sau\n[ctxhub: redacted password_assign]\nxong"
    );
    let edit = &view["records"][1];
    assert_eq!(
        (
            edit["kind"].clone(),
            edit["file"].clone(),
            edit["line"].clone(),
            edit["end_line"].clone()
        ),
        (json!("edit"), json!("src/a.cs"), json!(3), json!(9))
    );
}

#[tokio::test]
async fn sending_the_same_batch_twice_stores_it_once() {
    let h = sess_hub();
    let body = batch(
        vec![rec(1, json!({})), rec(2, json!({})), rec(3, json!({}))],
        json!({}),
    );
    assert_eq!(
        h.post("/api/session/records", Some(&h.dev), &body)
            .await
            .json(),
        json!({ "stored": 3, "duplicates": 0, "rejected": 0 })
    );
    assert_eq!(
        h.post("/api/session/records", Some(&h.dev), &body)
            .await
            .json(),
        json!({ "stored": 0, "duplicates": 3, "rejected": 0 })
    );
    assert_eq!(h.count("SELECT COUNT(*) FROM session_record"), 3);
    assert_eq!(h.count("SELECT COUNT(*) FROM session"), 1);
}

#[tokio::test]
async fn a_ba_user_cannot_post_or_read_session_records() {
    let h = sess_hub();
    h.post(
        "/api/session/records",
        Some(&h.dev),
        &batch(vec![rec(1, json!({}))], json!({})),
    )
    .await;
    assert_eq!(
        h.post(
            "/api/session/records",
            Some(&h.ba),
            &batch(vec![rec(2, json!({}))], json!({}))
        )
        .await
        .status,
        403
    );
    assert_eq!(h.get("/api/session/1", Some(&h.ba)).await.status, 403);
    assert_eq!(h.get("/api/session/1", Some(&h.dev)).await.status, 200);
    assert_eq!(h.count("SELECT COUNT(*) FROM session_record"), 1);
}

#[tokio::test]
async fn a_batch_with_bad_records_stores_the_good_ones_and_counts_the_rest() {
    let h = sess_hub();
    let records = vec![
        rec(1, json!({})),
        rec(2, json!({ "kind": "nonsense" })),
        rec(3, json!({ "at": "not a date" })),
        rec(4, json!({ "seq": -1 })),
        rec(5, json!({ "label": 7 })),
        rec(6, json!({})),
    ];
    let res = h
        .post(
            "/api/session/records",
            Some(&h.dev),
            &batch(records, json!({})),
        )
        .await;
    assert_eq!(
        res.pair(),
        pair(200, json!({ "stored": 2, "duplicates": 0, "rejected": 4 }))
    );
    let seqs: Vec<i64> = h
        .store
        .read(|c| {
            let mut st = c.prepare("SELECT seq FROM session_record ORDER BY seq")?;
            let rows = st
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<i64>>>()?;
            Ok(rows)
        })
        .unwrap();
    assert_eq!(seqs, [1, 6]);
}

#[tokio::test]
async fn the_session_routes_check_their_input() {
    let h = sess_hub();
    let t = Some(h.dev.as_str());
    assert_eq!(
        h.get("/api/session/0", t).await.pair(),
        pair(422, json!({ "error": 422, "reason": "invalid_field:id" }))
    );
    assert_eq!(
        h.get("/api/session/abc", t).await.json()["reason"],
        "invalid_field:id"
    );
    assert_eq!(
        h.get("/api/session/1.5", t).await.json()["reason"],
        "invalid_field:id"
    );
    assert_eq!(
        h.get("/api/session/9", t).await.pair(),
        pair(404, json!({ "error": 404, "reason": "session_not_found" }))
    );
    h.post(
        "/api/session/records",
        t,
        &batch(
            vec![rec(1, json!({})), rec(2, json!({})), rec(3, json!({}))],
            json!({}),
        ),
    )
    .await;
    // JavaScript's Number: "1.0" is session 1, and from skips the records up to that seq
    assert_eq!(
        h.get("/api/session/1.0?from=1", t).await.json()["records"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        h.get("/api/session/1?from=abc", t).await.json()["records"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        h.get("/api/session/1?from=-4", t).await.json()["records"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        h.raw_json("POST", "/api/session/records", t, "[]")
            .await
            .json()["reason"],
        "invalid_json"
    );
    let big = h
        .raw_json(
            "POST",
            "/api/session/records",
            t,
            &json!({ "x": "a".repeat(4 * 1024 * 1024 + 1) }).to_string(),
        )
        .await;
    assert_eq!(
        big.pair(),
        pair(413, json!({ "error": 413, "reason": "too_large" }))
    );
}

fn put(h: &Http, records: Vec<Value>, over: Value) {
    let body = batch(records, over);
    ingest_records(&h.store, &h.dev_user(), &body, now_ms()).unwrap();
}

fn r(over: Value) -> Value {
    let n = SEQ.with(|s| {
        s.set(s.get() + 1);
        s.get()
    });
    rec(n, over)
}

fn full_session(h: &Http) {
    let mut records = vec![
        r(json!({ "text": "Hãy sửa lỗi kê đơn thuốc ở màn hình M02." })),
        r(json!({ "text": "Từ giờ luôn chạy bun test trước khi commit. Cảm ơn nhé." })),
        r(
            json!({ "kind": "conclusion", "label": "agent", "text": "Tôi quyết định chọn cách thêm cột mới. Sau đó sẽ chạy test." }),
        ),
        r(
            json!({ "kind": "command", "label": "tool", "text": "bun test tests/a.test.ts", "exit_code": 1 }),
        ),
        r(
            json!({ "kind": "command", "label": "tool", "text": "bunx tsc --noEmit", "exit_code": 0 }),
        ),
    ];
    for n in ["a", "b", "c", "d", "e", "f"] {
        records.push(r(json!({ "kind": "edit", "label": "tool", "file": format!("src/{n}.cs"), "line": 1, "end_line": 2 })));
    }
    records.push(r(json!({ "kind": "command", "label": "tool", "text": "bun run build\nerror TS2304: Cannot find name 'x'\n", "exit_code": 2 })));
    records.push(r(json!({ "text": "Bước tiếp theo là sửa lỗi build." })));
    records.push(r(
        json!({ "kind": "conclusion", "label": "agent", "text": "Đã xong phần cột mới." }),
    ));
    put(h, records, json!({}));
}

const HANDOFF: &str = "/api/handoff?project=medviet&repo=his&branch=main";

#[tokio::test]
async fn a_ba_user_gets_no_handoff() {
    let h = sess_hub();
    full_session(&h);
    let ba = user_by_token(&h.store, &h.ba).unwrap().unwrap();
    assert_eq!(
        ctxhub_store::handoff::latest_handoff(
            &h.store,
            &ba,
            &ctxhub_store::handoff::LatestQuery {
                project: "medviet",
                repo: "his",
                branch: "main",
                ..Default::default()
            },
            now_ms()
        )
        .unwrap(),
        None
    );
    assert_eq!(h.get(HANDOFF, Some(&h.ba)).await.status, 403);
    let dev = h.get(&format!("{HANDOFF}&head=zzz"), Some(&h.dev)).await;
    assert_eq!(dev.status, 200);
    assert_eq!(dev.json()["fresh"], "changed");
    assert_eq!(
        h.get(
            "/api/handoff?project=medviet&repo=his&branch=nope",
            Some(&h.dev)
        )
        .await
        .pair(),
        pair(404, json!({ "error": 404, "reason": "no_handoff" }))
    );
    assert_eq!(
        h.get("/api/handoff?project=medviet&repo=his", Some(&h.dev))
            .await
            .json()["reason"],
        "missing_field:branch"
    );
}

#[tokio::test]
async fn no_secret_from_a_record_appears_in_the_packet() {
    let h = sess_hub();
    put(
        &h,
        vec![
            r(json!({ "text": "luôn dùng password=S3cretPassw0rd! cho máy chủ" })),
            r(
                json!({ "kind": "command", "label": "tool", "text": "curl https://h?api_key=AbCdEf1234567890 && bun test", "exit_code": 1 }),
            ),
            r(
                json!({ "kind": "conclusion", "label": "agent", "text": "quyết định dùng Server=db1;Database=his;User Id=sa;Password=Sup3rSecret;" }),
            ),
            r(json!({ "kind": "edit", "label": "tool", "file": "config/token=ZZZZZZZZZZZZ.json" })),
        ],
        json!({}),
    );
    let g = h
        .store
        .read(|c| build_handoff(c, 1, None))
        .unwrap()
        .unwrap();
    let all = format!(
        "{}{}",
        serde_json::to_string(&g).unwrap(),
        render_handoff_default(&g)
    );
    let body = h.get(HANDOFF, Some(&h.dev)).await.text();
    for secret in [
        "S3cretPassw0rd",
        "AbCdEf1234567890",
        "Sup3rSecret",
        "ZZZZZZZZZZZZ",
    ] {
        assert!(!all.contains(secret), "{secret}");
        assert!(!body.contains(secret), "{secret}");
    }
}

#[tokio::test]
async fn max_bytes_shortens_the_rendered_text_and_the_text_keeps_more_last() {
    let h = sess_hub();
    full_session(&h);
    let small = h
        .get(&format!("{HANDOFF}&max_bytes=2048"), Some(&h.dev))
        .await
        .json();
    let full = h.get(HANDOFF, Some(&h.dev)).await.json();
    assert!(small["text"].as_str().unwrap().len() <= 2048);
    assert!(full["text"].as_str().unwrap().len() <= 4096);
    assert_eq!(
        small["text"].as_str().unwrap().rsplit('\n').next().unwrap(),
        small["more"].as_str().unwrap()
    );
    let id: i64 = full["session"].as_str().unwrap().parse().unwrap();
    let built = h
        .store
        .read(|c| build_handoff(c, id, None))
        .unwrap()
        .unwrap();
    assert_eq!(
        full["text"].as_str().unwrap(),
        render_handoff_default(&built)
    );
    // JavaScript's Number: a size that is not an integer is the default, one below the minimum is the minimum
    assert_eq!(
        h.get(&format!("{HANDOFF}&max_bytes=abc"), Some(&h.dev))
            .await
            .json()["text"],
        full["text"]
    );
    assert!(
        h.get(&format!("{HANDOFF}&max_bytes=1"), Some(&h.dev))
            .await
            .json()["text"]
            .as_str()
            .unwrap()
            .len()
            <= 256
    );
}

#[tokio::test]
async fn self_1_returns_the_packet_of_the_session_named_by_agent_session_not_the_latest_other_one()
{
    let h = sess_hub();
    put(
        &h,
        vec![r(json!({ "text": "phiên cũ" }))],
        json!({ "session": "old" }),
    );
    put(
        &h,
        vec![r(json!({ "text": "phiên đang chạy" }))],
        json!({ "session": "running" }),
    );
    let other = h
        .get(&format!("{HANDOFF}&agent_session=running"), Some(&h.dev))
        .await
        .json();
    assert_eq!(other["first_request"], "phiên cũ");
    let own = h
        .get(
            &format!("{HANDOFF}&agent_session=running&agent=claude-code&self=1"),
            Some(&h.dev),
        )
        .await
        .json();
    assert_eq!(own["first_request"], "phiên đang chạy");
    assert!(own["text"].as_str().unwrap().contains("phiên đang chạy"));
    assert_eq!(
        h.get(
            &format!("{HANDOFF}&agent_session=missing&self=1"),
            Some(&h.dev)
        )
        .await
        .status,
        404
    );
    assert_eq!(
        h.get(&format!("{HANDOFF}&self=1"), Some(&h.dev))
            .await
            .status,
        404
    ); // self without a session name has no packet
}

// ---- GET /api/state against hub_state ----

#[tokio::test]
async fn a_small_state_is_byte_for_byte_what_get_api_state_returns() {
    let h = Http::with_projects(&[("syn", "SYN")]);
    let index = json!({
        "engine_version": ctxhub_store::submit::SERVER_VERSION, "repo": "synthetic", "branch": "main", "commit": "c1", "ancestors": [],
        "indexed_at": "2026-10-27T00:00:00Z", "conventions": "his-server", "files": [], "features": [], "endpoints": [], "handlers": [], "services": [],
        "entities": [], "migrations": [], "reports": [], "tests": [], "symbols": [], "calls": [], "commits": [], "docs": [], "warnings": [],
    });
    ingest_code_index(
        &h.store,
        h.dir.path(),
        &CodeIndexSubmission {
            user_id: h.dev_user().id,
            project: "syn",
            index_gz: &gz_json(&index),
            summary: "s",
        },
    )
    .unwrap();
    let note = json!({
        "project": "syn", "repo": "synthetic", "branch": "main", "commit": "c1", "session_id": "s-a",
        "refs": { "files": ["Big.cs"], "symbols": [], "features": [], "tickets": [] },
        "sections": { "doing": format!("a {}", "x".repeat(20)), "done": "d", "decisions": "d", "abandoned": "a", "pointers": "p", "next": "n" },
    });
    assert!(!h.tool_as(&h.dev_user(), "hub_note", note).is_error);
    let via_mcp = h.tool_as(
        &h.dev_user(),
        "hub_state",
        json!({ "project": "syn", "repo": "synthetic", "branch": "main" }),
    );
    let http = h
        .get(
            "/api/state?project=syn&repo=synthetic&branch=main",
            Some(&h.dev),
        )
        .await;
    assert_eq!(via_mcp.text, http.text());
    assert!(via_mcp.data.get("more").is_none());
}
