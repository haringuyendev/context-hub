//! Port of tests/server-http.test.ts. The cases that send `tools/call` run the tool through `Http::tool_as` (call_tool); the transport itself is
//! covered by the cases "initialize: instructions carry the product rules and the caller's role", "tools/list has the old hub tools plus hub and
//! fast_search" and "/mcp: a body over the ba limit" here, and by mcp_transport.rs.
mod common;

use common::{gz, mini_his_v1_v2, Http, Part};
use ctxhub_core::format::IndexJson;
use serde_json::{json, Value};

fn gz_of(idx: &IndexJson) -> Vec<u8> {
    gz(idx)
}

fn unauthorized() -> (u16, Value) {
    (401, json!({ "error": 401, "reason": "unauthorized" }))
}

async fn submit_index(
    h: &Http,
    token: Option<&str>,
    project: Option<&str>,
    summary: Option<&str>,
    index: Option<&[u8]>,
) -> common::Resp {
    let mut fields: Vec<(&str, Part)> = vec![("kind", Part::Text("code-index"))];
    if let Some(p) = project {
        fields.push(("project", Part::Text(p)));
    }
    if let Some(s) = summary {
        fields.push(("summary", Part::Text(s)));
    }
    if let Some(i) = index {
        fields.push(("index", Part::File(i)));
    }
    h.submit(token, &fields).await
}

#[tokio::test]
async fn get_health_answers_without_a_token() {
    let res = Http::new().get("/health", None).await;
    assert_eq!(res.pair(), (200, json!({ "ok": true })));
}

#[tokio::test]
async fn mcp_without_a_token_401() {
    let h = Http::new();
    assert_eq!(
        h.post(
            "/mcp",
            None,
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} })
        )
        .await
        .pair(),
        unauthorized()
    );
}

#[tokio::test]
async fn mcp_with_an_unknown_or_revoked_token_401() {
    let h = Http::new();
    for token in [format!("ch_{}", "x".repeat(32)), h.gone.clone()] {
        let res = h
            .post(
                "/mcp",
                Some(&token),
                &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} }),
            )
            .await;
        assert_eq!(res.pair(), unauthorized());
    }
}

#[tokio::test]
async fn mcp_a_body_over_the_ba_limit_413_for_ba_accepted_for_dev() {
    let h = Http::new();
    let ba_limit = (10usize * 1024 * 1024 * 4).div_ceil(3) + 1024 * 1024;
    assert_eq!(
        ctxhub_server::rate::mcp_max_bytes(ctxhub_store::auth::Role::Ba),
        ba_limit
    );
    let list =
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} }).to_string();
    let sized = |token: String| {
        let (h, list) = (&h, list.clone());
        async move {
            let headers = [
                ("content-type", "application/json".to_string()),
                ("content-length", (ba_limit + 1).to_string()),
                ("accept", "application/json, text/event-stream".to_string()),
            ];
            h.request("POST", "/mcp", Some(&token), &headers, list.into_bytes())
                .await
        }
    };
    assert_eq!(
        sized(h.ba.clone()).await.pair(),
        (413, json!({ "error": 413, "reason": "too_large" }))
    );
    assert_eq!(sized(h.dev.clone()).await.status, 200);
}

#[tokio::test]
async fn initialize_instructions_carry_the_product_rules_and_the_callers_role() {
    use ctxhub_server::mcp::instructions::INSTRUCTIONS;
    let h = Http::new();
    assert_eq!(INSTRUCTIONS.split('\n').count(), 11);
    for (role, token) in [("ba", &h.ba), ("dev", &h.dev)] {
        let init = h.mcp_result(token, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } })).await;
        let instructions = init["instructions"].as_str().unwrap();
        assert_eq!(
            instructions,
            format!("{INSTRUCTIONS}\nThe current user's role is: {role}.")
        );
        for phrase in [
            "the hub has no information on this yet",
            "Suggested tasks for developers",
            "by-name resolution",
            "possible",
            "hub_features",
        ] {
            assert!(instructions.contains(phrase), "{role}: {phrase}");
        }
    }
}

#[tokio::test]
async fn tools_list_has_the_old_hub_tools_plus_hub_and_fast_search() {
    use ctxhub_server::mcp::tool_calls::TOOL_NAMES;
    let h = Http::new();
    let tools = h.mcp_tools(&h.ba).await;
    let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort();
    let mut want = TOOL_NAMES.to_vec();
    want.sort();
    assert_eq!(names, want);
    let symbol = tools.iter().find(|t| t["name"] == "hub_symbol").unwrap();
    assert!(symbol["description"]
        .as_str()
        .unwrap()
        .contains("ambiguous"));
    assert!(symbol["description"]
        .as_str()
        .unwrap()
        .contains("candidates"));
    let reads: Vec<&Value> = tools
        .iter()
        .filter(|t| {
            !t["name"].as_str().unwrap().starts_with("hub_submit")
                && t["name"] != "hub_note"
                && t["name"] != "hub"
        })
        .collect();
    assert_eq!(reads.len(), 11);
    for t in reads {
        assert!(
            t["description"]
                .as_str()
                .unwrap()
                .contains("hub chưa có thông tin này"),
            "{}",
            t["name"]
        );
    }
}

#[tokio::test]
async fn wrong_token_body_matches_bun() {
    let h = Http::new();
    let res = h
        .get("/api/format", Some(&format!("ch_{}", "x".repeat(32))))
        .await;
    assert_eq!(res.status, 401);
    // the bytes of Hono's c.json({ error: 401, reason: "unauthorized" })
    assert_eq!(res.text(), r#"{"error":401,"reason":"unauthorized"}"#);
    assert_eq!(
        h.get("/api/format", Some(&h.gone)).await.text(),
        r#"{"error":401,"reason":"unauthorized"}"#
    );
    // a token of the wrong shape and a header that is not a bearer at all
    assert_eq!(
        h.get("/api/format", Some("nope")).await.text(),
        r#"{"error":401,"reason":"unauthorized"}"#
    );
    assert_eq!(
        h.request(
            "GET",
            "/api/format",
            None,
            &[("authorization", "Basic abc".into())],
            vec![]
        )
        .await
        .text(),
        r#"{"error":401,"reason":"unauthorized"}"#
    );
}

#[tokio::test]
async fn an_unknown_api_path_needs_a_token_first_then_is_404() {
    let h = Http::new();
    assert_eq!(h.get("/api/nope", None).await.pair(), unauthorized());
    assert_eq!(h.get("/api/nope", Some(&h.dev)).await.status, 404);
    assert_eq!(h.get("/nope", None).await.status, 404);
    // a known path with another method is not found either
    assert_eq!(h.get("/api/submit", Some(&h.dev)).await.status, 404);
}

#[tokio::test]
async fn api_submit_without_a_token_401() {
    let h = Http::new();
    let (v1, _) = mini_his_v1_v2();
    let res = submit_index(&h, None, Some("his"), Some("s"), Some(&gz_of(&v1))).await;
    assert_eq!(res.pair(), unauthorized());
}

#[tokio::test]
async fn submit_ba_403_role_ba_khong_duoc_phep() {
    let h = Http::new();
    let (v1, _) = mini_his_v1_v2();
    let res = submit_index(&h, Some(&h.ba), Some("his"), Some("s"), Some(&gz_of(&v1))).await;
    assert_eq!(
        res.pair(),
        (
            403,
            json!({ "error": 403, "reason": "role ba không được phép" })
        )
    );
}

#[tokio::test]
async fn submit_dev_submits_the_fixture_index_200_replaced() {
    let h = Http::new();
    let (v1, _) = mini_his_v1_v2();
    let res = submit_index(
        &h,
        Some(&h.dev),
        Some("his"),
        Some("Kê đơn M02F00720"),
        Some(&gz_of(&v1)),
    )
    .await;
    assert_eq!(res.status, 200);
    let body = res.json();
    assert_eq!(body["status"], "replaced");
    assert!(body["id"].as_i64().unwrap() > 0);
    assert_eq!(
        res.text(),
        format!(r#"{{"id":{},"status":"replaced"}}"#, body["id"])
    );
}

#[tokio::test]
async fn submit_newer_commit_replaced_then_the_older_one_again_409_stale() {
    let h = Http::new();
    let (v1, v2) = mini_his_v1_v2();
    assert_eq!(
        submit_index(&h, Some(&h.dev), Some("his"), Some("v1"), Some(&gz_of(&v1)))
            .await
            .status,
        200
    );
    let newer = submit_index(&h, Some(&h.dev), Some("his"), Some("v2"), Some(&gz_of(&v2))).await;
    assert_eq!(newer.status, 200);
    assert_eq!(newer.json()["status"], "replaced");
    let old = submit_index(&h, Some(&h.dev), Some("his"), Some("cũ"), Some(&gz_of(&v1))).await;
    assert_eq!(old.status, 409);
    let body = old.json();
    assert!(body["id"].is_i64());
    assert_eq!(body["status"], "stale");
    assert_eq!(body.as_object().unwrap().len(), 2);
}

#[tokio::test]
async fn submit_a_commit_outside_the_known_history_200_divergent() {
    let h = Http::new();
    let (v1, v2) = mini_his_v1_v2();
    assert_eq!(
        submit_index(&h, Some(&h.dev), Some("his"), Some("v1"), Some(&gz_of(&v1)))
            .await
            .status,
        200
    );
    let mut other = v2.clone();
    other.commit = "f".repeat(40);
    other.ancestors = vec![];
    let res = submit_index(
        &h,
        Some(&h.dev),
        Some("his"),
        Some("nhánh lạ"),
        Some(&gz_of(&other)),
    )
    .await;
    assert_eq!(res.status, 200);
    assert_eq!(res.json()["status"], "divergent");
}

#[tokio::test]
async fn submit_missing_summary_422_missing_field_summary() {
    let h = Http::new();
    let (v1, _) = mini_his_v1_v2();
    let res = submit_index(&h, Some(&h.dev), Some("his"), None, Some(&gz_of(&v1))).await;
    assert_eq!(
        res.pair(),
        (
            422,
            json!({ "error": 422, "reason": "missing_field:summary" })
        )
    );
}

#[tokio::test]
async fn submit_unknown_project_404_project_not_found() {
    let h = Http::new();
    let (v1, _) = mini_his_v1_v2();
    let res = submit_index(&h, Some(&h.dev), Some("nope"), Some("s"), Some(&gz_of(&v1))).await;
    assert_eq!(
        res.pair(),
        (404, json!({ "error": 404, "reason": "project_not_found" }))
    );
}

#[tokio::test]
async fn submit_refuses_a_kind_other_than_code_index_and_a_missing_or_text_index() {
    let h = Http::new();
    let res = h
        .submit(Some(&h.dev), &[("kind", Part::Text("document"))])
        .await;
    assert_eq!(
        res.pair(),
        (422, json!({ "error": 422, "reason": "unsupported_kind" }))
    );
    let res = h.submit(Some(&h.dev), &[]).await;
    assert_eq!(
        res.pair(),
        (422, json!({ "error": 422, "reason": "missing_field:kind" }))
    );
    let res = h
        .submit(
            Some(&h.dev),
            &[
                ("kind", Part::Text("code-index")),
                ("project", Part::Text("his")),
                ("summary", Part::Text("s")),
            ],
        )
        .await;
    assert_eq!(
        res.pair(),
        (
            422,
            json!({ "error": 422, "reason": "missing_field:index" })
        )
    );
    let res = h
        .submit(
            Some(&h.dev),
            &[
                ("kind", Part::Text("code-index")),
                ("project", Part::Text("his")),
                ("summary", Part::Text("s")),
                ("index", Part::Text("plain text")),
            ],
        )
        .await;
    assert_eq!(
        res.pair(),
        (
            422,
            json!({ "error": 422, "reason": "missing_field:index" })
        )
    );
}

#[tokio::test]
async fn submit_a_form_larger_than_axums_default_limit_is_read_whole() {
    let h = Http::new();
    let (v1, _) = mini_his_v1_v2();
    let summary = "a".repeat(3 * 1024 * 1024);
    let res = submit_index(
        &h,
        Some(&h.dev),
        Some("his"),
        Some(&summary),
        Some(&gz_of(&v1)),
    )
    .await;
    assert_eq!(res.status, 200, "{}", res.text());
}

#[tokio::test]
async fn request_size_limits_api_submit_a_body_over_50mb_413_too_large() {
    let h = Http::new();
    let res = h
        .request(
            "POST",
            "/api/submit",
            Some(&h.dev),
            &[
                ("content-type", "multipart/form-data; boundary=b".into()),
                ("content-length", (50 * 1024 * 1024 + 1).to_string()),
            ],
            b"x".to_vec(),
        )
        .await;
    assert_eq!(
        res.pair(),
        (413, json!({ "error": 413, "reason": "too_large" }))
    );
    // the role is checked before the size
    let res = h
        .request(
            "POST",
            "/api/submit",
            Some(&h.ba),
            &[
                ("content-type", "multipart/form-data; boundary=b".into()),
                ("content-length", (50 * 1024 * 1024 + 1).to_string()),
            ],
            b"x".to_vec(),
        )
        .await;
    assert_eq!(res.status, 403);
}

#[tokio::test]
async fn request_size_limits_api_submit_a_malformed_multipart_body_422_invalid_multipart() {
    let h = Http::new();
    let res = h
        .request(
            "POST",
            "/api/submit",
            Some(&h.dev),
            &[
                ("content-type", "multipart/form-data; boundary=b".into()),
                ("content-length", "7".into()),
            ],
            b"garbage".to_vec(),
        )
        .await;
    assert_eq!(
        res.pair(),
        (422, json!({ "error": 422, "reason": "invalid_multipart" }))
    );
    // not multipart at all, and multipart without a boundary
    let res = h
        .request(
            "POST",
            "/api/submit",
            Some(&h.dev),
            &[("content-type", "application/json".into())],
            b"{}".to_vec(),
        )
        .await;
    assert_eq!(
        res.pair(),
        (422, json!({ "error": 422, "reason": "invalid_multipart" }))
    );
    let res = h
        .request(
            "POST",
            "/api/submit",
            Some(&h.dev),
            &[("content-type", "multipart/form-data".into())],
            b"x".to_vec(),
        )
        .await;
    assert_eq!(
        res.pair(),
        (422, json!({ "error": 422, "reason": "invalid_multipart" }))
    );
}

// ---- tools/call cases of "MCP over /mcp", through call_tool ----

mod tools {
    use super::*;
    use ctxhub_store::auth::user_by_token;
    use serde_json::json;

    const SPEC: &str = "# Kê đơn\n\nNội dung bí mật-không-log M02F00720: bác sĩ chỉ định thuốc.\n";

    struct Tools {
        h: Http,
        ba: ctxhub_store::auth::User,
        dev: ctxhub_store::auth::User,
        calls: std::cell::Cell<usize>,
    }

    impl Tools {
        fn new() -> Tools {
            let h = Http::new();
            let (v1, _) = mini_his_v1_v2();
            ctxhub_store::submit::ingest_code_index(
                &h.store,
                h.dir.path(),
                &ctxhub_store::submit::CodeIndexSubmission {
                    user_id: h.dev_user().id,
                    project: "his",
                    index_gz: &gz_of(&v1),
                    summary: "Kê đơn M02F00720",
                },
            )
            .unwrap();
            let ba = user_by_token(&h.store, &h.ba).unwrap().unwrap();
            let dev = h.dev_user();
            Tools {
                h,
                ba,
                dev,
                calls: std::cell::Cell::new(0),
            }
        }

        fn tool(&self, user: &ctxhub_store::auth::User, name: &str, args: Value) -> common::Out {
            self.calls.set(self.calls.get() + 1);
            self.h.tool_as(user, name, args)
        }
    }

    #[test]
    fn hub_feature_json_with_endpoints_and_hub_get_reads_one_of_their_sources() {
        let t = Tools::new();
        let r = t.tool(
            &t.ba,
            "hub_feature",
            json!({ "project": "his", "code": "M02F00720" }),
        );
        assert!(!r.is_error);
        assert!(!r.data["endpoints"].as_array().unwrap().is_empty());
        let rows = t.tool(
            &t.ba,
            "hub_feature",
            json!({ "project": "his", "code": "M02F00720", "section": "endpoints" }),
        );
        let first = rows.data.get("items").unwrap_or(&rows.data)[0]["ref"].clone();
        let src = t.tool(&t.ba, "hub_get", json!({ "ref": first }));
        assert!(!src.is_error);
        assert!(src.data["text"]
            .as_str()
            .unwrap()
            .contains("CUPrescription"));
    }

    #[test]
    fn read_tools_answer_with_json_unknown_project_is_an_empty_not_an_error() {
        let t = Tools::new();
        let projects = t.tool(&t.ba, "hub_projects", json!({}));
        let slugs: Vec<&str> = projects
            .data
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["slug"].as_str().unwrap())
            .collect();
        assert_eq!(slugs, ["his"]);
        let features = t.tool(&t.ba, "hub_features", json!({ "project": "his" }));
        assert!(features
            .data
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["code"] == "M02F00720"));
        let hits = t.tool(
            &t.ba,
            "hub_search",
            json!({ "query": "m02f00720", "project": "his" }),
        );
        assert!(!hits
            .data
            .get("items")
            .unwrap_or(&hits.data)
            .as_array()
            .unwrap()
            .is_empty());
        let impact = t.tool(
            &t.dev,
            "hub_impact",
            json!({ "project": "his", "target": "M02F00720Commands.CUPrescription" }),
        );
        assert_eq!(impact.data["resolution"], "by-name");
        let missing = t.tool(&t.ba, "hub_features", json!({ "project": "nope" }));
        assert!(!missing.is_error);
        assert_eq!(
            missing.data,
            json!({ "items": [], "reason": "project_not_found" })
        );
    }

    #[test]
    fn hub_symbol_with_an_ambiguous_name_candidates() {
        let t = Tools::new();
        let r = t.tool(
            &t.ba,
            "hub_symbol",
            json!({ "project": "his", "name": "CUPrescription" }),
        );
        assert_eq!(r.data["reason"], "ambiguous");
        assert_eq!(r.data["candidates"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn hub_timeline_with_an_unparseable_since_iserror_422_invalid_since() {
        let t = Tools::new();
        let r = t.tool(
            &t.ba,
            "hub_timeline",
            json!({ "project": "his", "since": "hôm qua" }),
        );
        assert!(r.is_error);
        assert_eq!(r.data, json!({ "error": 422, "reason": "invalid_since" }));
    }

    #[test]
    fn hub_submit_with_a_ba_token_iserror_403() {
        let t = Tools::new();
        let r = t.tool(&t.ba, "hub_submit", json!({ "kind": "session-note", "project": "his", "repo": "r", "branch": "main", "commit": "abc", "text": "ghi chú" }));
        assert!(r.is_error);
        assert_eq!(
            r.data,
            json!({ "error": 403, "reason": "role ba không được phép" })
        );
    }

    #[test]
    fn hub_submit_code_index_without_summary_422_missing_field_summary() {
        use base64::Engine;
        let t = Tools::new();
        let (_, v2) = mini_his_v1_v2();
        let b64 = base64::engine::general_purpose::STANDARD.encode(gz_of(&v2));
        let r = t.tool(
            &t.dev,
            "hub_submit",
            json!({ "kind": "code-index", "project": "his", "index_gz_base64": b64 }),
        );
        assert!(r.is_error);
        assert_eq!(
            r.data,
            json!({ "error": 422, "reason": "missing_field:summary" })
        );
    }

    #[test]
    fn hub_submit_code_index_and_session_note_with_a_dev_token() {
        use base64::Engine;
        let t = Tools::new();
        let (_, v2) = mini_his_v1_v2();
        let b64 = base64::engine::general_purpose::STANDARD.encode(gz_of(&v2));
        let index = t.tool(&t.dev, "hub_submit", json!({ "kind": "code-index", "project": "his", "summary": "v2", "index_gz_base64": b64 }));
        assert!(index.data["id"].is_i64());
        assert_eq!(index.data["status"], "replaced");
        assert!(index.data["warnings"].is_array());
        assert_eq!(index.data.as_object().unwrap().len(), 3);
        let note = t.tool(&t.dev, "hub_submit", json!({ "kind": "session-note", "project": "his", "repo": v2.repo, "branch": "main", "commit": v2.commit, "text": "Đã sửa Save" }));
        assert!(note.data["id"].is_i64());
        assert_eq!(note.data.as_object().unwrap().len(), 1);
    }

    #[test]
    fn hub_submit_document_with_a_ba_token_md_text_id_chunks_at_least_1() {
        let t = Tools::new();
        let r = t.tool(
            &t.ba,
            "hub_submit_document",
            json!({ "project": "his", "filename": "spec.md", "content": SPEC }),
        );
        assert!(!r.is_error);
        assert!(r.data["id"].as_i64().unwrap() > 0);
        assert!(r.data["chunks"].as_i64().unwrap() >= 1);
    }

    #[test]
    fn hub_submit_document_over_10mb_once_decoded_iserror_413_too_large() {
        use base64::Engine;
        let t = Tools::new();
        let big =
            base64::engine::general_purpose::STANDARD.encode(vec![0x61u8; 10 * 1024 * 1024 + 1]);
        let r = t.tool(
            &t.ba,
            "hub_submit_document",
            json!({ "project": "his", "filename": "big.md", "content": big, "encoding": "base64" }),
        );
        assert!(r.is_error);
        assert_eq!(r.data, json!({ "error": 413, "reason": "too_large" }));
    }

    #[test]
    fn tool_log_has_one_row_per_tool_call_and_never_the_raw_payloads() {
        let t = Tools::new();
        t.tool(&t.ba, "hub_projects", json!({}));
        t.tool(
            &t.ba,
            "hub_submit_document",
            json!({ "project": "his", "filename": "spec.md", "content": SPEC }),
        );
        t.tool(&t.dev, "hub_submit", json!({ "kind": "session-note", "project": "his", "repo": "r", "branch": "main", "commit": "abc", "text": "Đã sửa Save" }));
        t.tool(&t.ba, "hub_features", json!({ "project": "nope" }));
        let rows: Vec<(String, String)> =
            t.h.store
                .read(|c| {
                    let mut st = c.prepare("SELECT tool, args_json FROM tool_log")?;
                    let rows = st
                        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    Ok(rows)
                })
                .unwrap();
        assert_eq!(rows.len(), t.calls.get());
        let all: String = rows
            .iter()
            .map(|r| r.1.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!all.contains("bí mật-không-log"));
        assert!(!all.contains("Đã sửa Save"));
        let doc = rows.iter().find(|r| r.0 == "hub_submit_document").unwrap();
        let args: Value = serde_json::from_str(&doc.1).unwrap();
        assert_eq!(args["content"], json!({ "bytes": SPEC.len() }));
    }
}

#[tokio::test]
async fn internal_errors_http_route_and_mcp_tool_answer_500_internal_without_a_stack() {
    let h = Http::new();
    let (v1, _) = mini_his_v1_v2();
    // the Rust schema has no `features` table: the tables the two calls read and write go instead
    h.exec("PRAGMA foreign_keys = OFF; DROP TABLE repo_state; DROP TABLE submissions");
    let res = submit_index(&h, Some(&h.dev), Some("his"), Some("s"), Some(&gz_of(&v1))).await;
    assert_eq!(res.status, 500);
    assert_eq!(
        res.text(),
        json!({ "error": 500, "reason": "internal" }).to_string()
    );
    assert_eq!(res.text(), r#"{"error":500,"reason":"internal"}"#);
    let r = h.tool_as(&h.dev_user(), "hub_projects", json!({}));
    assert!(r.is_error);
    assert_eq!(r.data, json!({ "error": 500, "reason": "internal" }));
}
