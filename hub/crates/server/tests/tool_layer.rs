//! Tool-layer cases the store tests left for this task (their "Task 15" notes): tests/server-ref.test.ts (hub_get refusals, the status of a
//! knowledge hit), server-knowledge.test.ts (hub_submit kind knowledge, the logs of hub_note and hub_submit), server-candidates.test.ts
//! (from_candidate, "tránh:" in hub_file) and server-usage.test.ts (usage rows of real tool calls). The HTTP halves (GET /api/handoff,
//! /api/session, the statuses of the routes) are Task 16; the tools/list count is checked here through the tool table and over /mcp in mcp_transport.rs.
mod common;

use common::{synthetic_hub, Hub, HubOptions};
use ctxhub_server::mcp::tool_calls::TOOL_NAMES;
use ctxhub_store::auth::Role;
use ctxhub_store::candidates::list_candidates;
use ctxhub_store::queries::common::{Source, SourceKind};
use ctxhub_store::queries::r#ref::encode_ref;
use ctxhub_store::repos::{enroll_repo, RepoConfig};
use ctxhub_store::sessions::{ingest_records, now_ms};
use serde_json::{json, Value};

fn enroll(h: &Hub, project: &str, repo: &str) {
    enroll_repo(
        &h.store,
        &h.dev,
        &RepoConfig {
            project: project.into(),
            repo: repo.into(),
            origin: format!("git@example.com:org/{repo}.git"),
            local_path: None,
            conventions: ctxhub_core::config::Conventions::Generic,
            default_branch: "main".into(),
            exclude: vec![],
            feature_regex: String::new(),
        },
        false,
    )
    .unwrap();
}

fn put(h: &Hub, v: Value) -> ctxhub_store::knowledge::Put {
    ctxhub_store::knowledge::put_knowledge(&h.store, h.data_dir(), &h.dev, &v, None).unwrap()
}

/// A hub ("his") with the two repos enrolled and one knowledge item, with the source of that item.
fn hub_with_knowledge() -> (Hub, Source) {
    let h = Hub::new(&["his"]);
    enroll(&h, "his", "his-server");
    enroll(&h, "his", "his-web");
    put(
        &h,
        json!({ "project": "his", "repo": "his-server", "kind": "decision", "title": "Dùng PostgreSQL cho báo cáo", "body": "Báo cáo đọc từ bản sao PostgreSQL.", "refs": { "files": ["src/Report.cs"] } }),
    );
    let submission_id: i64 = h.count("SELECT submission_id FROM knowledge");
    let key: String = h
        .store
        .read(|c| Ok(c.query_row("SELECT key FROM knowledge", [], |r| r.get(0))?))
        .unwrap();
    (
        h,
        Source {
            submission_id,
            repo: None,
            branch: None,
            commit: None,
            file: key,
            line: None,
            end_line: None,
            kind: SourceKind::Knowledge,
        },
    )
}

// ---- tests/server-ref.test.ts ----

#[test]
fn hub_get_with_both_or_neither_is_refused_naming_the_field() {
    let (h, source) = hub_with_knowledge();
    let both = h.call(
        "hub_get",
        json!({ "ref": encode_ref(&source), "source": source }),
    );
    let neither = h.call("hub_get", json!({}));
    for r in [both, neither] {
        assert!(r.is_error, "{}", r.text);
        assert!(r.text.contains("ref"), "{}", r.text);
    }
}

#[test]
fn a_malformed_ref_is_refused_naming_the_field_through_hub_get() {
    let (h, _) = hub_with_knowledge();
    let r = h.call("hub_get", json!({ "ref": "nonsense" }));
    assert!(r.is_error);
    assert_eq!(
        r.data,
        json!({ "error": 422, "reason": "invalid_field:ref" })
    );
}

#[test]
fn a_knowledge_hit_keeps_its_status() {
    // The TS hub holds every kind of item; only its knowledge is read here.
    let h = synthetic_hub(HubOptions::default());
    enroll(&h, "syn", "synthetic");
    put(
        &h,
        json!({ "project": "syn", "repo": "synthetic", "kind": "decision", "title": "Cũ", "body": "trangthaiphu cũ", "key": "cu", "refs": {} }),
    );
    put(
        &h,
        json!({ "project": "syn", "repo": "synthetic", "kind": "decision", "title": "Mới", "body": "trangthaiphu mới", "key": "moi", "refs": {}, "supersedes": "cu" }),
    );
    let hits = h
        .call(
            "hub_search",
            json!({ "query": "trangthaiphu", "kinds": ["knowledge"] }),
        )
        .data;
    let by_title = |t: &str| {
        hits.as_array()
            .unwrap()
            .iter()
            .find(|x| x["title"] == t)
            .unwrap_or_else(|| panic!("{t} in {hits}"))
            .clone()
    };
    assert_eq!(by_title("Cũ")["status"], "superseded");
    assert_eq!(by_title("Mới")["status"], "active");
    assert_eq!(
        by_title("Mới")
            .as_object()
            .unwrap()
            .keys()
            .next_back()
            .unwrap(),
        "status"
    );
}

// ---- tests/server-knowledge.test.ts ----

fn his_hub() -> Hub {
    let h = Hub::new(&["his"]);
    enroll(&h, "his", "his-server");
    enroll(&h, "his", "his-web");
    h
}

#[test]
fn hub_submit_with_kind_knowledge_stores_an_item_and_the_tool_list_has_15_tools() {
    let h = his_hub();
    let ba = h.user("an", Role::Ba);
    let r = h.call("hub_submit", json!({ "kind": "knowledge", "project": "his", "knowledge": { "repo": "his-server", "kind": "convention", "title": "Đặt tên service", "body": "Service kết thúc bằng Service.", "agent": "codex" } }));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        r.data,
        json!({ "key": "dat-ten-service", "version": 1, "created": true })
    );
    let (kind, agent): (String, String) = h
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT kind, agent FROM knowledge WHERE key = 'dat-ten-service'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap();
    assert_eq!((kind.as_str(), agent.as_str()), ("convention", "codex"));
    assert_eq!(TOOL_NAMES.len(), 15);
    assert_eq!(ctxhub_server::mcp::tools::TOOLS.len(), 15);

    let bad = h.call("hub_submit", json!({ "kind": "knowledge", "project": "his", "knowledge": { "kind": "fact", "title": "", "body": "x" } }));
    assert!(bad.is_error);
    assert_eq!(
        bad.data,
        json!({ "error": 422, "reason": "invalid_field:title" })
    );
    let none = h.call(
        "hub_submit",
        json!({ "kind": "knowledge", "project": "his" }),
    );
    assert_eq!(
        none.data,
        json!({ "error": 422, "reason": "missing_field:knowledge" })
    );
    let denied = h.call_as(&ba, "hub_submit", json!({ "kind": "knowledge", "project": "his", "knowledge": { "kind": "fact", "title": "t", "body": "b" } }));
    assert_eq!(denied.data["error"], 403);
    assert_eq!(h.count("SELECT COUNT(*) FROM knowledge"), 1);
}

#[test]
fn hub_submit_reports_key_exists_and_logs_the_size_of_a_knowledge_payload_not_its_text() {
    let h = his_hub();
    let item = json!({ "kind": "fact", "title": "Dùng UTC", "body": "nội dung bí mật thường" });
    h.call(
        "hub_submit",
        json!({ "kind": "knowledge", "project": "his", "knowledge": item }),
    );
    let mut again = item.clone();
    again["title"] = json!("dùng utc!");
    let r = h.call(
        "hub_submit",
        json!({ "kind": "knowledge", "project": "his", "knowledge": again }),
    );
    assert!(r.is_error);
    assert_eq!(r.data, json!({ "error": 409, "reason": "key_exists" }));
    let logged: String = h
        .store
        .read(|c| {
            let mut st = c.prepare("SELECT args_json FROM tool_log WHERE tool = 'hub_submit'")?;
            let rows: Vec<String> = st
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows.join("\n"))
        })
        .unwrap();
    assert!(!logged.contains("nội dung bí mật thường"));
    assert!(!logged.contains("Dùng UTC"));
    assert!(logged.contains("\"knowledge\":{\"bytes\":"), "{logged}");
}

#[test]
fn the_logged_arguments_of_a_hub_note_call_hold_none_of_the_section_text() {
    let h = his_hub();
    let r = h.call(
        "hub_note",
        json!({
            "project": "his", "repo": "his-server", "branch": "main", "commit": "c1", "refs": { "files": [], "symbols": [], "features": [], "tickets": [] },
            "sections": { "doing": "việc bí mật một", "done": "việc bí mật hai", "decisions": "-", "abandoned": "-", "pointers": "-", "next": "-" },
        }),
    );
    assert!(!r.is_error, "{}", r.text);
    let row: String = h
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT args_json FROM tool_log WHERE tool = 'hub_note'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert!(!row.contains("bí mật"));
    let parsed: Value = serde_json::from_str(&row).unwrap();
    assert!(parsed["sections"]["bytes"].is_number());
    assert_eq!(parsed["sections"].as_object().unwrap().len(), 1);
    assert_eq!(parsed["repo"], "his-server");
    let sub = h.call("hub_submit", json!({ "kind": "code-index", "project": "his", "summary": "tóm tắt riêng tư", "index_gz_base64": "AA==" }));
    assert!(sub.is_error);
    let logged: String = h
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT args_json FROM tool_log WHERE tool = 'hub_submit'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    assert!(!logged.contains("tóm tắt riêng tư"));
}

// ---- tests/server-candidates.test.ts ----

fn candidate_hub() -> Hub {
    synthetic_hub(HubOptions::default())
}

fn put_records(h: &Hub, texts: &[&str]) {
    let at = ctxhub_store::queries::history::iso_of(now_ms());
    let records: Vec<Value> = texts
        .iter()
        .enumerate()
        .map(
            |(i, t)| json!({ "seq": i + 1, "kind": "user", "label": "human", "at": at, "text": t }),
        )
        .collect();
    ingest_records(&h.store, &h.dev, &json!({ "agent": "claude-code", "session": "s-1", "project": "syn", "repo": "synthetic", "branch": "main", "head": "aaa", "records": records }), now_ms()).unwrap();
}

fn project_id(h: &Hub, slug: &str) -> i64 {
    h.store
        .read(|c| {
            Ok(
                c.query_row("SELECT id FROM projects WHERE slug = ?1", [slug], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap()
}

#[test]
fn hub_submit_with_from_candidate_accepts_it() {
    let h = candidate_hub();
    put_records(&h, &["quay lại cách cũ nhé"]);
    let pid = project_id(&h, "syn");
    let c = h
        .store
        .read(|cn| list_candidates(cn, pid, None))
        .unwrap()
        .remove(0);
    let r = h.call(
        "hub_submit",
        json!({
            "kind": "knowledge", "project": "syn", "from_candidate": c.id,
            "knowledge": { "kind": "fact", "title": "Quay lại cách cũ", "body": "Cách mới không chạy được.", "status": "rejected", "refs": { "files": ["src/A.cs"] } },
        }),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        h.store
            .read(|cn| list_candidates(cn, pid, Some("accepted")))
            .unwrap()
            .len(),
        1
    );
    let key = r.data["key"].as_str().unwrap().to_string();
    let (status, refs): (String, String) = h
        .store
        .read(|cn| {
            Ok(cn.query_row(
                "SELECT status, refs_json FROM knowledge WHERE key = ?1",
                [&key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?)
        })
        .unwrap();
    assert_eq!(status, "rejected");
    assert_eq!(
        serde_json::from_str::<Value>(&refs).unwrap()["files"],
        json!(["src/A.cs"])
    );
}

#[test]
fn a_knowledge_item_set_to_rejected_shows_as_tranh_in_hub_file_for_its_file() {
    let h = candidate_hub();
    put(
        &h,
        json!({ "project": "syn", "kind": "decision", "title": "Cache theo file", "body": "Đã thử, bỏ vì chậm.", "status": "rejected", "refs": { "files": ["src/A.cs"] } }),
    );
    put(
        &h,
        json!({ "project": "syn", "kind": "fact", "title": "Quy ước tên", "body": "x", "refs": { "files": ["src/A.cs"] } }),
    );
    let file = h
        .call(
            "hub_file",
            json!({ "project": "syn", "repo": "synthetic", "path": "src/A.cs" }),
        )
        .data;
    let titles: Vec<&str> = file["knowledge"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["title"].as_str().unwrap())
        .collect();
    assert!(titles.contains(&"tránh: Cache theo file"), "{titles:?}");
    assert!(titles.contains(&"Quy ước tên"), "{titles:?}");
    let state = h
        .call(
            "hub_state",
            json!({ "project": "syn", "repo": "synthetic", "branch": "main" }),
        )
        .data;
    assert!(!state["knowledge"].to_string().contains("Cache theo file"));
}

#[test]
fn a_candidate_of_another_project_cannot_be_accepted_through_this_project_by_hub_submit() {
    let h = candidate_hub();
    h.exec("INSERT INTO projects(slug, name, default_branch) VALUES ('other', 'O', 'main')");
    put_records(&h, &["rollback"]);
    let pid = project_id(&h, "syn");
    let c = h
        .store
        .read(|cn| list_candidates(cn, pid, None))
        .unwrap()
        .remove(0);
    let r = h.call("hub_submit", json!({ "kind": "knowledge", "project": "other", "from_candidate": c.id, "knowledge": { "kind": "fact", "title": "x", "body": "y" } }));
    assert!(r.is_error);
    assert_eq!(
        h.store
            .read(|cn| list_candidates(cn, pid, Some("pending")))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(h.count("SELECT count(*) FROM knowledge"), 0);
}

// ---- tests/server-usage.test.ts ----

fn usage_rows(h: &Hub) -> Vec<(i64, String, Option<String>, i64, i64)> {
    h.store
        .read(|c| {
            let mut st = c.prepare(
                "SELECT user_id, tool, mode, served_bytes, source_bytes FROM usage ORDER BY id",
            )?;
            let rows = st.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .unwrap()
}

#[test]
fn each_read_tool_call_records_served_and_source_bytes() {
    let h = Hub::new(&["p"]);
    let reply = h.call("hub_projects", json!({}));
    h.call("hub", json!({ "mode": "changes", "project": "p" }));
    let got = usage_rows(&h);
    assert_eq!(
        got.iter()
            .map(|r| (r.1.as_str(), r.2.as_deref()))
            .collect::<Vec<_>>(),
        [("hub_projects", None), ("hub", Some("changes"))]
    );
    assert_eq!(got[0].0, h.dev.id);
    assert_eq!(got[0].3 as usize, reply.text.len());
    for r in &got {
        assert!(r.4 >= r.3);
    }
}

#[test]
fn a_write_mode_and_a_write_tool_record_nothing() {
    let h = Hub::new(&["p"]);
    h.call("hub", json!({ "mode": "note" }));
    h.call("hub_submit", json!({ "kind": "knowledge", "project": "p" }));
    assert!(usage_rows(&h).is_empty());
}

#[test]
fn a_failing_usage_write_never_fails_the_call() {
    let h = Hub::new(&["p"]);
    h.exec("DROP TABLE usage");
    assert!(!h.call("hub_projects", json!({})).is_error);
}

#[test]
fn the_usage_table_holds_no_query_or_answer_text() {
    let h = Hub::new(&["p"]);
    let cols: Vec<String> = h
        .store
        .read(|c| {
            let mut st = c.prepare("SELECT name FROM pragma_table_info('usage')")?;
            let names = st
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(names)
        })
        .unwrap();
    assert_eq!(
        cols,
        [
            "id",
            "at",
            "user_id",
            "agent_session",
            "tool",
            "mode",
            "served_bytes",
            "source_bytes"
        ]
    );
    h.call(
        "hub",
        json!({ "mode": "find", "q": "SECRETQUERYTEXT", "project": "p" }),
    );
    h.call("hub_search", json!({ "query": "SECRETQUERYTEXT" }));
    assert!(!format!("{:?}", usage_rows(&h)).contains("SECRETQUERYTEXT"));
    assert_eq!(usage_rows(&h).len(), 2);
}
