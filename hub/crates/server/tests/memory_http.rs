//! Port of tests/server-memory-http.test.ts. The "memory MCP tools" cases that send `tools/call` run the tool through `Http::tool_as` (call_tool);
//! "tools/list has 15 tools" and "instructions mention hub_state, hub_file and hub_note" go through /mcp.
mod common;

use common::{gz_json, Http};
use ctxhub_store::notes::ingest_work_note;
use ctxhub_store::submit::{ingest_code_index, CodeIndexSubmission, SERVER_VERSION};
use serde_json::{json, Value};

fn repo() -> Value {
    json!({ "project": "p", "repo": "r1", "origin": "git@example.com:org/r1.git", "conventions": "his-server", "default_branch": "main", "exclude": [], "feature_regex": "" })
}

fn notes_refs() -> Value {
    json!({ "files": [], "symbols": [], "features": [], "tickets": [] })
}

fn sections() -> Value {
    json!({ "doing": "đang sửa KhamBenhService", "done": "-", "decisions": "-", "abandoned": "-", "pointers": "-", "next": "-" })
}

fn code_index() -> Value {
    json!({
        "engine_version": SERVER_VERSION, "repo": "r1", "branch": "main", "commit": "c2", "ancestors": ["c1"],
        "indexed_at": "2026-11-02T00:00:00Z", "conventions": "his-server", "files": ["a.cs", "Service/M02F00720Service.cs"],
        "features": [{ "code": "M02F00720", "module": "M02", "name": "Kê đơn", "files": ["a.cs"] }],
        "endpoints": [], "handlers": [], "services": [], "entities": [], "migrations": [], "reports": [], "tests": [],
        "symbols": [{
            "id": "a.cs#M02F00720Service.Run", "kind": "method", "name": "Run", "container": "M02F00720Service", "signature": "void Run()",
            "attributes": [], "feature": "M02F00720", "loc": { "file": "a.cs", "line": 3 },
        }, {
            "id": "Service/M02F00720Service.cs#M02F00720Service", "kind": "class", "name": "M02F00720Service", "container": "", "signature": "class M02F00720Service",
            "attributes": [], "feature": "M02F00720", "loc": { "file": "Service/M02F00720Service.cs", "line": 1 },
        }],
        "calls": [],
        "commits": [
            { "hash": "c2", "date": "2026-11-01T00:00:00Z", "author": "Tester", "message": "change c2", "features": [], "jira": [], "files": ["a.cs"] },
            { "hash": "c1", "date": "2026-10-30T00:00:00Z", "author": "Tester", "message": "change c1", "features": [], "jira": [], "files": ["a.cs"] },
        ],
        "docs": [], "warnings": [],
    })
}

fn note_body(over: Value) -> Value {
    let mut b = json!({ "project": "p", "repo": "r1", "branch": "main", "commit": "c2", "session_id": "s1", "auto": false, "dirty": false, "refs": notes_refs(), "sections": sections() });
    for (k, v) in over.as_object().unwrap() {
        b[k] = v.clone();
    }
    b
}

/// A hub with project p, a dev "hai" (the ba is "an") and the code index of repo r1 submitted.
fn hub() -> Http {
    let h = Http::with_projects(&[("p", "P")]);
    ingest_code_index(
        &h.store,
        h.dir.path(),
        &CodeIndexSubmission {
            user_id: h.dev_user().id,
            project: "p",
            index_gz: &gz_json(&code_index()),
            summary: "s",
        },
    )
    .unwrap();
    h
}

fn pair(status: u16, body: Value) -> (u16, Value) {
    (status, body)
}

#[tokio::test]
async fn every_new_route_returns_401_without_a_token() {
    let h = hub();
    for (m, path) in [
        ("GET", "/api/repo?origin=x"),
        ("POST", "/api/repos"),
        ("GET", "/api/state?project=p&repo=r1"),
        ("POST", "/api/recall"),
        ("GET", "/api/file?project=p&repo=r1&path=a.cs"),
        ("POST", "/api/note"),
    ] {
        let res = h
            .json(m, path, None, (m == "POST").then(|| json!({})).as_ref())
            .await;
        assert_eq!(
            res.pair(),
            pair(401, json!({ "error": 401, "reason": "unauthorized" })),
            "{m} {path}"
        );
    }
}

#[tokio::test]
async fn enrol_then_look_up_by_origin_unknown_origin_is_404() {
    let h = hub();
    let enrol = h.post("/api/repos", Some(&h.dev), &repo()).await;
    assert_eq!(enrol.status, 200);
    assert_eq!(enrol.json()["created"], true);
    let found = h
        .get(
            "/api/repo?origin=https%3A%2F%2Fexample.com%2Forg%2Fr1",
            Some(&h.dev),
        )
        .await;
    assert_eq!(found.status, 200);
    let body = found.json();
    assert_eq!(
        (
            body["project"].clone(),
            body["repo"].clone(),
            body["default_branch"].clone()
        ),
        (json!("p"), json!("r1"), json!("main"))
    );
    let miss = h
        .get(
            "/api/repo?origin=https%3A%2F%2Fexample.com%2Fother",
            Some(&h.dev),
        )
        .await;
    assert_eq!(
        miss.pair(),
        pair(404, json!({ "error": 404, "reason": "repo_not_found" }))
    );
}

#[tokio::test]
async fn post_repos_ba_gets_403_bad_json_422_missing_origin_422_oversize_413() {
    let h = hub();
    assert_eq!(h.post("/api/repos", Some(&h.ba), &repo()).await.status, 403);
    let bad = h
        .raw_json("POST", "/api/repos", Some(&h.dev), "{nope")
        .await;
    assert_eq!(
        bad.pair(),
        pair(422, json!({ "error": 422, "reason": "invalid_json" }))
    );
    let mut no_origin = repo();
    no_origin.as_object_mut().unwrap().remove("origin");
    assert_eq!(
        h.post("/api/repos", Some(&h.dev), &no_origin).await.json(),
        json!({ "error": 422, "reason": "missing_field:origin" })
    );
    let big = h
        .raw_json(
            "POST",
            "/api/repos",
            Some(&h.dev),
            &json!({ "x": "a".repeat(300 * 1024) }).to_string(),
        )
        .await;
    assert_eq!(
        big.pair(),
        pair(413, json!({ "error": 413, "reason": "too_large" }))
    );
}

#[tokio::test]
async fn post_repos_refuses_unknown_conventions_and_bad_exclude_enrolling_nothing() {
    let h = hub();
    let mut bad = repo();
    bad["conventions"] = json!("rails");
    let res = h.post("/api/repos", Some(&h.dev), &bad).await;
    assert_eq!(
        res.pair(),
        pair(
            422,
            json!({ "error": 422, "reason": "invalid_field:conventions" })
        )
    );
    let mut ex = repo();
    ex["exclude"] = json!(["bin", 7]);
    let res = h.post("/api/repos", Some(&h.dev), &ex).await;
    assert_eq!(
        res.pair(),
        pair(
            422,
            json!({ "error": 422, "reason": "invalid_field:exclude" })
        )
    );
    let miss = h
        .get(
            "/api/repo?origin=git%40example.com%3Aorg%2Fr1.git",
            Some(&h.dev),
        )
        .await;
    assert_eq!(miss.status, 404);
}

#[tokio::test]
async fn state_file_and_recall_return_the_query_results_as_json() {
    let h = hub();
    assert_eq!(
        h.post("/api/repos", Some(&h.dev), &repo()).await.status,
        200
    );
    // an index of r1 has the feature the recall prompt names
    h.exec(
        "INSERT OR IGNORE INTO node(rsk, kind, key, name, feature) SELECT id || '|r1|main', 'feature', 'M02F00720', 'M02F00720', 'M02F00720' FROM projects WHERE slug = 'p'",
    );
    let mut refs = notes_refs();
    refs["files"] = json!(["a.cs"]);
    refs["symbols"] = json!(["KhamBenhService.Save"]);
    h.post(
        "/api/note",
        Some(&h.dev),
        &note_body(json!({ "refs": refs })),
    )
    .await;
    let state = h.get("/api/state?project=p&repo=r1", Some(&h.dev)).await; // no branch: project default
    assert_eq!(state.status, 200);
    assert_eq!(state.json()["notes"].as_array().unwrap().len(), 1);

    let file = h
        .get("/api/file?project=p&repo=r1&path=a.cs", Some(&h.dev))
        .await;
    assert_eq!(file.status, 200);
    assert_eq!(file.json()["notes"].as_array().unwrap().len(), 1);

    let recall = h.post("/api/recall", Some(&h.dev), &json!({ "project": "p", "repo": "r1", "prompt": "tiếp tục làm M02F00720", "exclude": [] })).await;
    assert_eq!(recall.status, 200);
    assert!(!recall.json()["items"].as_array().unwrap().is_empty());
    let none = h
        .post(
            "/api/recall",
            Some(&h.dev),
            &json!({ "project": "p", "repo": "r1", "prompt": "zzzz qqqq", "exclude": [] }),
        )
        .await;
    assert_eq!(none.pair(), pair(200, json!({ "items": [] })));
}

#[tokio::test]
async fn empty_results_map_to_404_with_the_reason_missing_fields_to_422() {
    let h = hub();
    let t = Some(h.dev.as_str());
    assert_eq!(
        h.get("/api/state?project=p&repo=nope", t).await.pair(),
        pair(404, json!({ "error": 404, "reason": "repo_not_found" }))
    );
    assert_eq!(
        h.get("/api/state?project=zz&repo=r1", t).await.pair(),
        pair(404, json!({ "error": 404, "reason": "project_not_found" }))
    );
    assert_eq!(
        h.get("/api/file?project=p&repo=r1&path=missing.cs", t)
            .await
            .pair(),
        pair(404, json!({ "error": 404, "reason": "no_match" }))
    );
    assert_eq!(
        h.get("/api/state?project=p", t).await.pair(),
        pair(422, json!({ "error": 422, "reason": "missing_field:repo" }))
    );
    let rm = h
        .post("/api/recall", t, &json!({ "project": "p", "repo": "r1" }))
        .await;
    assert_eq!(
        rm.json(),
        json!({ "error": 422, "reason": "missing_field:prompt" })
    );
}

#[tokio::test]
async fn tools_list_has_15_tools_including_hub_state_hub_file_hub_note_hub_fast_search() {
    let h = hub();
    let tools = h.mcp_tools(&h.dev).await;
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names.len(), 15);
    for n in ["hub_state", "hub_file", "hub_note", "hub", "fast_search"] {
        assert!(names.contains(&n), "{n}");
    }
    let symbol = tools.iter().find(|t| t["name"] == "hub_symbol").unwrap();
    assert!(symbol["description"].as_str().unwrap().contains("notes"));
}

#[tokio::test]
async fn instructions_mention_hub_state_hub_file_and_hub_note() {
    let h = hub();
    let init = h.mcp_result(&h.dev, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } })).await;
    for n in ["hub_state", "hub_file", "hub_note"] {
        assert!(init["instructions"].as_str().unwrap().contains(n), "{n}");
    }
}

#[tokio::test]
async fn post_note_stores_a_note_ba_gets_403() {
    let h = hub();
    let ok = h
        .post("/api/note", Some(&h.dev), &note_body(json!({})))
        .await;
    assert_eq!(ok.status, 200);
    let body = ok.json();
    assert!(body["id"].as_i64().unwrap() > 0);
    assert_eq!(body["redacted"], 0);
    assert_eq!(
        h.post("/api/note", Some(&h.ba), &note_body(json!({})))
            .await
            .status,
        403
    );
    let bad = h.raw_json("POST", "/api/note", Some(&h.dev), "[").await;
    assert_eq!(
        bad.json(),
        json!({ "error": 422, "reason": "invalid_json" })
    );
    let big = h
        .raw_json(
            "POST",
            "/api/note",
            Some(&h.dev),
            &json!({ "x": "a".repeat(300 * 1024) }).to_string(),
        )
        .await;
    assert_eq!(big.status, 413);
}

mod tools {
    use super::*;
    use ctxhub_store::auth::user_by_token;

    #[test]
    fn hub_note_without_session_id_stores_a_non_auto_note_ba_is_refused() {
        let h = hub();
        let dev = h.dev_user();
        let ba = user_by_token(&h.store, &h.ba).unwrap().unwrap();
        let args = json!({ "project": "p", "repo": "r1", "branch": "main", "commit": "c2", "refs": notes_refs(), "sections": sections() });
        let r = h.tool_as(&dev, "hub_note", args.clone());
        assert!(!r.is_error, "{}", r.text);
        let id = r.data["id"].as_i64().unwrap();
        let (session_id, auto): (String, i64) = h
            .store
            .read(|c| {
                Ok(c.query_row(
                    "SELECT session_id, auto FROM work_notes WHERE submission_id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?)
            })
            .unwrap();
        assert!(session_id.starts_with("mcp-"), "{session_id}");
        assert_eq!(auto, 0);
        let denied = h.tool_as(&ba, "hub_note", args);
        assert!(denied.is_error);
        assert_eq!(denied.data["error"], 403);
    }

    #[tokio::test]
    async fn hub_state_equals_get_api_state() {
        let h = hub();
        ingest_work_note(&h.store, h.dir.path(), &h.dev_user(), &note_body(json!({}))).unwrap();
        let via_http = h
            .get("/api/state?project=p&repo=r1&branch=main", Some(&h.dev))
            .await
            .json();
        let via_mcp = h.tool_as(
            &h.dev_user(),
            "hub_state",
            json!({ "project": "p", "repo": "r1", "branch": "main" }),
        );
        assert_eq!(via_mcp.data, via_http);
        let via_mcp_default = h.tool_as(
            &h.dev_user(),
            "hub_state",
            json!({ "project": "p", "repo": "r1" }),
        );
        assert_eq!(via_mcp_default.data, via_http);
    }

    #[tokio::test]
    async fn hub_file_equals_get_api_file() {
        let h = hub();
        let via_http = h
            .get("/api/file?project=p&repo=r1&path=a.cs", Some(&h.dev))
            .await
            .json();
        let via_mcp = h.tool_as(
            &h.dev_user(),
            "hub_file",
            json!({ "project": "p", "repo": "r1", "path": "a.cs" }),
        );
        assert_eq!(via_mcp.data, via_http);
    }

    #[test]
    fn hub_search_finds_m02f00720_service_from_f00720_serv() {
        let h = hub();
        let r = h.tool_as(
            &h.dev_user(),
            "hub_search",
            json!({ "query": "F00720Serv", "project": "p" }),
        );
        assert!(r.text.contains("M02F00720Service"), "{}", r.text);
    }
}
