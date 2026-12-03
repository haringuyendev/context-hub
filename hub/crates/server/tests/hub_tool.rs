//! Port of tests/server-hub-tool.test.ts. The tools/list cases ("every more.tool returned by hub is a registered tool", "the description holds the
//! trigger sentence", "tools/list has the 13 old tools plus hub and fast_search", "hub carries readOnlyHint true", "the hints cut from tool
//! descriptions live in field descriptions") read the tool table that /mcp serves (`TOOLS`, checked against the Bun answer in mcp_transport.rs).
mod common;

use common::{bytes, index_as, mini_his, Hub};
use ctxhub_core::format::IndexJson;
use ctxhub_server::mcp::hub_tool::{mode_of, run, HubArgs, HubMode, HUB_DESCRIPTION};
use ctxhub_server::mcp::tool_calls::TOOL_NAMES;
use ctxhub_store::auth::{HttpError, Role, User};
use ctxhub_store::sessions::{ingest_records, now_ms};
use ctxhub_store::submit::{ingest_document, DocumentSubmission};
use serde_json::{json, Value};
use std::cell::Cell;

struct Ctx {
    hub: Hub,
    ba: User,
    his: IndexJson,
    seq: Cell<usize>,
}

fn load(with_graph: bool) -> Ctx {
    let hub = Hub::new(&["his"]);
    let ba = hub.user("ba1", Role::Ba);
    let mut his = mini_his();
    if !with_graph {
        his.graph = None;
    }
    hub.submit_index("his", &index_as(&his, "his-server", "main", "abc1234"));
    Ctx {
        hub,
        ba,
        his,
        seq: Cell::new(0),
    }
}

fn ctx() -> Ctx {
    load(true)
}

impl Ctx {
    fn args(&self, args: Value) -> HubArgs {
        let mut a = json!({ "project": "his" });
        for (k, v) in args.as_object().unwrap() {
            a[k] = v.clone();
        }
        serde_json::from_value(a).unwrap()
    }

    fn try_hub_as(&self, user: &User, args: Value) -> anyhow::Result<Value> {
        Ok(run(&self.hub.store, self.hub.data_dir(), user, &self.args(args))?.reply)
    }

    fn hub(&self, args: Value) -> Value {
        self.try_hub_as(&self.hub.dev, args).unwrap()
    }

    fn refused(&self, user: &User, args: Value) -> HttpError {
        self.try_hub_as(user, args)
            .expect_err("expected a refusal")
            .downcast_ref::<HttpError>()
            .expect("HttpError")
            .clone()
    }

    fn commit_of(&self) -> String {
        self.hub
            .store
            .read(|c| {
                Ok(c.query_row(
                    "SELECT \"commit\" FROM submissions ORDER BY id LIMIT 1",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    }

    fn repo_of(&self) -> String {
        self.hub
            .store
            .read(|c| {
                Ok(c.query_row(
                    "SELECT repo FROM submissions ORDER BY id LIMIT 1",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    }

    fn rec(&self, over: Value) -> Value {
        self.seq.set(self.seq.get() + 1);
        let mut r = json!({ "seq": self.seq.get(), "kind": "user", "label": "human", "at": ctxhub_store::queries::history::iso_of(now_ms()) });
        for (k, v) in over.as_object().unwrap() {
            r[k] = v.clone();
        }
        r
    }

    fn put_records(&self, records: Vec<Value>, session: &str) {
        ingest_records(
            &self.hub.store,
            &self.hub.dev,
            &json!({ "agent": "claude-code", "session": session, "project": "his", "repo": "his-server", "branch": "main", "head": "aaa111", "records": records }),
            now_ms(),
        )
        .unwrap();
    }

    fn document(&self, name: &str, text: &str) {
        ingest_document(
            &self.hub.store,
            self.hub.data_dir(),
            &DocumentSubmission {
                user_id: self.hub.dev.id,
                project: "his",
                filename: name,
                bytes: text.as_bytes(),
                note: None,
            },
        )
        .unwrap();
    }

    fn prescription_file(&self) -> String {
        self.his
            .symbols
            .iter()
            .find(|x| x.name.contains("Prescription"))
            .unwrap()
            .loc
            .file
            .clone()
    }

    fn hit_ref(&self, kind: Option<&str>) -> String {
        let found = self.hub(json!({ "mode": "find", "q": "prescription" }));
        found["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["type"] == "hit" && kind.is_none_or(|k| i["kind"] == k))
            .unwrap()["ref"]
            .as_str()
            .unwrap()
            .to_string()
    }
}

fn of_kind(r: &Value, kind: &str) -> Vec<Value> {
    r["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["type"] == kind)
        .cloned()
        .collect()
}

fn long_records(c: &Ctx, n: usize) -> Vec<Value> {
    (0..n)
        .map(|i| c.rec(json!({ "text": format!("bản ghi số {i} {}", "nội dung dài ".repeat(10)) })))
        .collect()
}

fn note_args() -> Value {
    json!({
        "project": "his", "repo": "his-server", "branch": "main", "commit": "abc123",
        "refs": { "files": ["src/a.cs"], "symbols": [], "features": ["M02F00720"], "tickets": [] },
        "sections": { "doing": "d", "done": "x", "decisions": "y", "abandoned": "z", "pointers": "p", "next": "n" },
    })
}

fn submissions_of(c: &Ctx, kind: &str) -> i64 {
    c.hub.count(&format!(
        "SELECT COUNT(*) FROM submissions WHERE kind = '{kind}'"
    ))
}

#[test]
fn mode_find_on_prescription_returns_the_flow_the_feature_and_hits_in_one_reply_under_4096_bytes() {
    let c = ctx();
    let r = c.hub(json!({ "mode": "find", "q": "prescription" }));
    assert!(!of_kind(&r, "flow").is_empty());
    assert!(of_kind(&r, "feature")
        .iter()
        .any(|f| f["code"] == "M02F00720"));
    assert!(!of_kind(&r, "hit").is_empty());
    assert!(bytes(&r) <= HubMode::Find.bytes());
    assert_eq!(HubMode::Find.bytes(), 4096);
}

#[test]
fn mode_get_may_return_up_to_8192_bytes() {
    let c = ctx();
    let text = (0..130)
        .map(|i| format!("dòng {i} của tài liệu zebrafish dài khoảng năm mươi ký tự"))
        .collect::<Vec<_>>()
        .join("\n");
    c.document("spec.md", &text);
    let found = c.hub(json!({ "mode": "find", "q": "zebrafish" }));
    let doc = found["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["type"] == "hit" && h["kind"] == "doc")
        .expect("a doc hit")
        .clone();
    let got = c.hub(json!({ "mode": "get", "ref": doc["ref"] }));
    assert!(bytes(&got) > 4096);
    assert!(bytes(&got) <= 8192);
    assert!(got.get("truncated").is_none());
    assert!(got.get("more").is_none());
    assert_eq!(HubMode::Get.bytes(), 8192);
    assert_eq!(HubMode::Recall.bytes(), 8192);
    for m in [
        HubMode::Find,
        HubMode::Symbol,
        HubMode::Impact,
        HubMode::Changes,
    ] {
        assert_eq!(m.bytes(), 4096);
    }
    assert!(mode_of(Some("note")).is_err());
    // the same text through hub_get stays at its 4096 cap
    let old = c.hub.call("hub_get", json!({ "ref": doc["ref"] }));
    assert!(bytes(&old.data) <= 4096);
    assert_eq!(old.data["truncated"], true);
}

#[test]
fn aliases_search_read_and_history_map_to_their_modes() {
    let c = ctx();
    assert_eq!(mode_of(Some("search")).unwrap(), HubMode::Find);
    assert_eq!(mode_of(Some("read")).unwrap(), HubMode::Get);
    assert_eq!(mode_of(Some("history")).unwrap(), HubMode::Changes);
    assert_eq!(
        c.hub(json!({ "mode": "search", "q": "prescription" })),
        c.hub(json!({ "mode": "find", "q": "prescription" }))
    );
    let r = c.hit_ref(None);
    assert_eq!(
        c.hub(json!({ "mode": "read", "ref": r })),
        c.hub(json!({ "mode": "get", "ref": r }))
    );
    assert_eq!(
        c.hub(json!({ "mode": "history" })),
        c.hub(json!({ "mode": "changes" }))
    );
}

#[test]
fn an_unknown_mode_is_refused_naming_the_field() {
    let c = ctx();
    let e = c.refused(&c.hub.dev, json!({ "mode": "teleport", "q": "x" }));
    assert_eq!((e.status, e.message.as_str()), (422, "invalid_field:mode"));
    let r = c.hub.call("hub", json!({ "mode": "teleport", "q": "x" }));
    assert!(r.is_error);
    assert_eq!(
        r.data,
        json!({ "error": 422, "reason": "invalid_field:mode" })
    );
}

#[test]
fn mode_recall_returns_the_latest_handoff_for_the_repo() {
    let c = ctx();
    let recs = vec![
        c.rec(json!({ "text": "Hãy sửa lỗi kê đơn thuốc." })),
        c.rec(json!({ "kind": "conclusion", "label": "agent", "text": "Đã xong phần cột mới." })),
    ];
    c.put_records(recs, "s-1");
    let r =
        c.hub(json!({ "mode": "recall", "repo": c.repo_of(), "branch": "main", "head": "aaa111" }));
    assert!(r["handoff"]
        .as_str()
        .unwrap()
        .contains("Hãy sửa lỗi kê đơn thuốc"));
    assert!(bytes(&r) <= 8192);
}

#[test]
fn mode_recall_with_an_all_digits_q_is_a_session_id_that_sessions_handoff_and_a_page_of_its_records(
) {
    let c = ctx();
    let first = vec![
        c.rec(json!({ "text": "Hãy sửa lỗi kê đơn thuốc." })),
        c.rec(json!({ "kind": "conclusion", "label": "agent", "text": "Đã xong phần cột mới." })),
    ];
    c.put_records(first, "s-first");
    let second = vec![c.rec(json!({ "text": "Phiên thứ hai về hóa đơn." }))];
    c.put_records(second, "s-second");
    let r = c.hub(json!({ "mode": "recall", "q": "1" }));
    assert_eq!(r["session"]["id"], 1);
    assert!(r["handoff"]
        .as_str()
        .unwrap()
        .contains("Hãy sửa lỗi kê đơn thuốc"));
    assert!(r["records"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["text"] == "Đã xong phần cột mới."));
    assert!(!r.to_string().contains("Phiên thứ hai"));
    assert_eq!(
        c.hub(json!({ "mode": "recall", "q": "999" }))["reason"],
        "session_not_found"
    );
}

#[test]
fn mode_recall_with_other_text_searches_the_masked_session_records() {
    let c = ctx();
    let recs = vec![
        c.rec(json!({ "text": "Lỗi hóa đơn xuất hiện khi thanh toán." })),
        c.rec(json!({ "text": "Việc khác hẳn." })),
    ];
    c.put_records(recs, "s-1");
    let r = c.hub(json!({ "mode": "recall", "q": "hóa đơn" }));
    assert_eq!(r["hits"].as_array().unwrap().len(), 1);
    assert!(r["hits"][0]["text"].as_str().unwrap().contains("hóa đơn"));
}

#[test]
fn mode_recall_is_refused_for_a_ba_like_the_other_dev_only_tools() {
    let c = ctx();
    let e = c.refused(&c.ba, json!({ "mode": "recall", "q": "1" }));
    assert_eq!(
        (e.status, e.message.as_str()),
        (403, "role ba không được phép")
    );
}

#[test]
fn mode_note_is_refused_as_an_unknown_mode_naming_the_field_notes_go_through_hub_note() {
    let c = ctx();
    let before = submissions_of(&c, "work-note");
    let via_hub = c
        .hub
        .call("hub", json!({ "mode": "note", "note": note_args() }));
    assert!(via_hub.is_error);
    assert_eq!(
        via_hub.data,
        json!({ "error": 422, "reason": "invalid_field:mode" })
    );
    let via_old = c.hub.call("hub_note", note_args());
    let mut keys: Vec<&String> = via_old.data.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["id", "redacted"]);
    assert_eq!(submissions_of(&c, "work-note") - before, 1);
}

#[test]
fn mode_impact_passes_head_and_returns_staleness() {
    let c = ctx();
    let target = "M02_Prescription";
    assert_eq!(
        c.hub(json!({ "mode": "impact", "q": target, "head": c.commit_of() }))["staleness"],
        "current"
    );
    assert_eq!(
        c.hub(json!({ "mode": "impact", "q": target, "head": "ffffffffffff" }))["staleness"],
        "unknown"
    );
    assert_eq!(
        c.hub(json!({ "mode": "impact", "q": target }))["staleness"],
        "unknown"
    );
}

#[test]
fn every_code_answer_carries_staleness_unknown_without_a_head() {
    let c = ctx();
    let r = c.hit_ref(None);
    let calls = vec![
        json!({ "mode": "find", "q": "prescription" }),
        json!({ "mode": "symbol", "q": "M02_Prescription" }),
        json!({ "mode": "impact", "q": "M02_Prescription" }),
        json!({ "mode": "changes" }),
        json!({ "mode": "get", "ref": r }),
        json!({ "mode": "find", "q": "zzzznomatch" }),
        json!({ "mode": "symbol", "q": "NoSuchThing" }),
    ];
    for a in calls {
        assert_eq!(
            (a.clone(), c.hub(a.clone())["staleness"].clone()),
            (a.clone(), json!("unknown"))
        );
        let mut with_head = a.clone();
        with_head["head"] = json!(c.commit_of());
        assert_eq!(
            (a.clone(), c.hub(with_head)["staleness"].clone()),
            (a, json!("current"))
        );
    }
}

#[test]
fn every_more_tool_returned_by_hub_is_a_registered_tool() {
    let c = ctx();
    for i in 0..12 {
        c.document(
            &format!("doc{i}.md"),
            &format!("prescription note {i} {}", "padding text ".repeat(20)),
        );
    }
    let recs = long_records(&c, 80);
    c.put_records(recs, "s-1");
    let firsts = [
        json!({ "mode": "find", "q": "prescription" }),
        json!({ "mode": "changes" }),
        json!({ "mode": "recall", "q": "1" }),
        json!({ "mode": "impact", "q": "M02_Prescription" }),
    ];
    let mut paged = 0;
    for first in firsts {
        let mode = mode_of(first["mode"].as_str()).unwrap();
        let mut r = c.hub(first.clone());
        let mut guard = 0;
        while let Some(more) = r.get("more").cloned() {
            if guard >= 20 {
                break;
            }
            guard += 1;
            paged += 1;
            assert!(TOOL_NAMES.contains(&more["tool"].as_str().unwrap()));
            assert_eq!(more["tool"], "hub");
            assert_eq!(more["args"]["mode"], first["mode"]);
            assert!(more["args"]["cursor"].is_string());
            assert!(bytes(&r) <= mode.bytes());
            r = c.hub(more["args"].clone());
        }
    }
    assert!(paged > 1);
}

#[test]
fn a_cursor_of_one_mode_is_refused_in_another() {
    let c = ctx();
    let recs = long_records(&c, 80);
    c.put_records(recs, "s-1");
    let r = c.hub(json!({ "mode": "recall", "q": "1" }));
    assert!(r.get("more").is_some());
    let e = c.refused(
        &c.hub.dev,
        json!({ "mode": "changes", "cursor": r["more"]["args"]["cursor"] }),
    );
    assert_eq!(e.message, "invalid_field:cursor");
}

#[test]
fn the_description_holds_the_trigger_sentence() {
    let trigger = "Gọi trước lần sửa đầu tiên, trước khi lập kế hoạch, trước khi nói X không tồn tại, trước khi gỡ lại một lỗi cũ. Không gọi cho câu hỏi lập trình chung.";
    assert!(HUB_DESCRIPTION.contains(trigger));
    assert!(HUB_DESCRIPTION.contains("more"));
    assert!(!HUB_DESCRIPTION.contains("Chỉ mode note ghi"));
    assert!(HUB_DESCRIPTION.contains("mode feature"));
    assert!(HUB_DESCRIPTION.contains("mode overview"));
    assert!(
        HUB_DESCRIPTION.find("mode feature").unwrap() < HUB_DESCRIPTION.find("find (q)").unwrap()
    );
}

fn listed(name: &str) -> Value {
    ctxhub_server::mcp::tools::tool(name)
        .unwrap_or_else(|| panic!("{name}"))
        .listed()
}

#[test]
fn the_tools_list_description_of_hub_holds_the_trigger_sentence_and_hub_carries_read_only_hint_true(
) {
    let trigger = "Gọi trước lần sửa đầu tiên, trước khi lập kế hoạch, trước khi nói X không tồn tại, trước khi gỡ lại một lỗi cũ. Không gọi cho câu hỏi lập trình chung.";
    let tool = listed("hub");
    let d = tool["description"].as_str().unwrap();
    assert!(d.contains(trigger) && d.contains("more") && !d.contains("Chỉ mode note ghi"));
    assert!(d.contains("mode feature") && d.contains("mode overview"));
    assert!(d.find("mode feature").unwrap() < d.find("find (q)").unwrap());
    assert!(ctxhub_server::mcp::instructions::INSTRUCTIONS.contains("mode feature"));
    assert!(ctxhub_server::mcp::instructions::INSTRUCTIONS.contains("mode overview"));
    assert_eq!(tool["annotations"]["readOnlyHint"], true);
    assert_eq!(tool["annotations"]["openWorldHint"], false);
}

#[test]
fn the_hints_cut_from_tool_descriptions_live_in_field_descriptions() {
    let props = |n: &str| listed(n)["inputSchema"].to_string();
    for needle in ["from_candidate", "ứng viên", "key_exists", "convention"] {
        assert!(props("hub_submit").contains(needle), "{needle}");
    }
    assert!(props("hub_search").contains("tối đa 20"));
    assert!(props("hub_get").contains("đọc từ dòng"));
}

#[test]
fn the_tool_list_has_the_13_old_tools_plus_hub_and_fast_search() {
    assert_eq!(TOOL_NAMES.len(), 15);
    assert!(TOOL_NAMES.contains(&"hub"));
    assert!(TOOL_NAMES.contains(&"fast_search"));
    for old in [
        "hub_projects",
        "hub_features",
        "hub_search",
        "hub_feature",
        "hub_symbol",
        "hub_impact",
        "hub_timeline",
        "hub_file",
        "hub_state",
        "hub_get",
        "hub_submit",
        "hub_submit_document",
        "hub_note",
    ] {
        assert!(TOOL_NAMES.contains(&old), "{old}");
    }
}

#[test]
fn hub_mode_note_by_a_ba_is_refused_as_an_unknown_mode_nothing_is_written() {
    let c = ctx();
    let ba2 = c.hub.user("ba2", Role::Ba);
    let before = submissions_of(&c, "work-note");
    let r = c.hub.call_as(
        &ba2,
        "hub",
        json!({ "mode": "note", "note": { "junk": true } }),
    );
    assert!(r.is_error);
    assert_eq!(
        r.data,
        json!({ "error": 422, "reason": "invalid_field:mode" })
    );
    assert_eq!(submissions_of(&c, "work-note"), before);
}

#[test]
fn no_session_record_text_query_or_answer_appears_in_tool_log_or_usage() {
    let c = ctx();
    let (rec_mark, qry, find) = ("RECMARK-7f3a9", "QRYMARK-51c2e", "FINDMARK-88d0b");
    let recs = vec![c.rec(json!({ "text": format!("{rec_mark} lỗi hóa đơn {qry}") })), c.rec(json!({ "kind": "conclusion", "label": "agent", "text": format!("{rec_mark} đã sửa xong") }))];
    c.put_records(recs, "s-1");
    let replies = [
        c.hub.call(
            "hub",
            json!({ "mode": "recall", "q": qry, "project": "his", "repo": "his-server" }),
        ),
        c.hub.call("hub", json!({ "mode": "recall", "q": "1" })),
        c.hub.call(
            "hub",
            json!({ "mode": "find", "q": find, "project": "his" }),
        ),
        c.hub
            .call("hub_search", json!({ "query": find, "project": "his" })),
    ];
    // the answers do carry the record text, so the check below is meaningful
    assert!(replies[0].data.to_string().contains(rec_mark));
    assert!(replies[1].data.to_string().contains(rec_mark));
    let dump = |sql: &str| -> (usize, String) {
        c.hub
            .store
            .read(|cn| {
                let mut st = cn.prepare(sql)?;
                let n = st.column_count();
                let rows = st.query_map([], |r| {
                    Ok((0..n)
                        .map(|i| format!("{:?}", r.get_ref(i).unwrap()))
                        .collect::<Vec<_>>()
                        .join("|"))
                })?;
                let rows: Vec<String> = rows.collect::<rusqlite::Result<_>>()?;
                Ok((rows.len(), rows.join("\n")))
            })
            .unwrap()
    };
    let (log_n, log_dump) = dump("SELECT * FROM tool_log");
    let (usage_n, usage_dump) = dump("SELECT * FROM usage");
    assert!(log_n >= 4 && usage_n >= 4);
    for m in [rec_mark, qry, "lỗi hóa đơn", "đã sửa xong", find] {
        assert!(!log_dump.contains(m), "tool_log holds {m}");
        assert!(!usage_dump.contains(m), "usage holds {m}");
    }
}

#[test]
fn the_13_old_tools_still_answer_as_before_on_a_hub_without_a_graph() {
    let full = ctx();
    assert!(full.his.graph.is_some());
    let c = load(false);
    assert_eq!(
        c.hub
            .count("SELECT count(*) FROM node WHERE kind IN ('route', 'contract', 'flow')"),
        0
    );
    let keys = |v: &Value| -> Vec<String> {
        let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        k.sort();
        k
    };
    let has = |v: &Value, want: &[&str]| {
        let k = keys(v);
        for w in want {
            assert!(k.contains(&w.to_string()), "{w} in {k:?}");
        }
    };

    let projects = c.hub.call("hub_projects", json!({}));
    assert!(!projects.is_error);
    assert!(projects.data.is_array());
    assert_eq!(
        keys(&projects.data[0]),
        ["default_branch", "name", "repos", "slug"]
    );
    let features = c.hub.call("hub_features", json!({ "project": "his" }));
    assert!(!features.is_error);
    assert!(features
        .data
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["code"] == "M02F00720"));
    has(&features.data[0], &["code", "counts", "module", "name"]);
    let feature = c.hub.call(
        "hub_feature",
        json!({ "project": "his", "code": "M02F00720" }),
    );
    assert!(!feature.is_error);
    assert!(!feature.data["endpoints"].as_array().unwrap().is_empty());
    let found = c.hub.call(
        "hub_search",
        json!({ "query": "prescription", "project": "his" }),
    );
    assert!(!found.is_error);
    let list = found
        .data
        .get("items")
        .unwrap_or(&found.data)
        .as_array()
        .unwrap()
        .clone();
    let hit = list
        .iter()
        .find(|h| h["kind"] != "feature")
        .expect("a hit")
        .clone();
    has(&hit, &["kind", "ref", "snippet", "title"]);
    let symbol = c.hub.call(
        "hub_symbol",
        json!({ "project": "his", "name": "M02_Prescription" }),
    );
    assert!(!symbol.is_error);
    assert!(symbol.data.get("symbol").is_some());
    assert!(symbol.data.get("callers").is_some());
    assert!(symbol.data.get("graph").is_none());
    let impact = c.hub.call(
        "hub_impact",
        json!({ "project": "his", "target": "M02_Prescription" }),
    );
    assert!(!impact.is_error);
    assert_eq!(impact.data["resolution"], "by-name");
    assert_eq!(impact.data["graph"], "absent");
    has(&impact.data, &["levels", "resolution", "target"]);
    let tl = c.hub.call("hub_timeline", json!({ "project": "his" }));
    assert!(!tl.is_error);
    has(&tl.data, &["commits", "submissions"]);
    let state = c.hub.call(
        "hub_state",
        json!({ "project": "his", "repo": "his-server" }),
    );
    assert!(!state.is_error);
    assert!(state.data.get("notes").is_some());
    let file = c.hub.call(
        "hub_file",
        json!({ "project": "his", "repo": "his-server", "path": c.prescription_file() }),
    );
    assert!(!file.is_error);
    has(&file.data, &["commits", "notes", "symbols"]);
    let got = c.hub.call("hub_get", json!({ "ref": hit["ref"] }));
    assert!(!got.is_error);
    assert!(got.data.get("text").is_some());
    assert!(got.data.get("range").is_some());
    let noted = c.hub.call("hub_note", note_args());
    assert!(!noted.is_error);
    assert_eq!(keys(&noted.data), ["id", "redacted"]);
    let knowledge = c.hub.call("hub_submit", json!({ "kind": "knowledge", "project": "his", "knowledge": { "kind": "fact", "title": "Quy ước cuối", "body": "Nội dung ngắn." } }));
    assert!(!knowledge.is_error);
    assert!(knowledge.data.get("key").is_some());
    let doc = c.hub.call("hub_submit_document", json!({ "project": "his", "filename": "spec.md", "content": "# Đặc tả\n\nNội dung đặc tả ngắn." }));
    assert!(!doc.is_error);
    has(&doc.data, &["chunks", "id"]);
}

#[test]
fn a_note_hub_note_or_a_stray_note_object_sent_to_hub_is_logged_as_its_size_only_never_the_section_text(
) {
    let c = ctx();
    c.hub.exec("DELETE FROM tool_log");
    let (secret, doing) = ("password=Sup3rS3cretVal9", "NOTEMARK-4b1e doing text");
    let note = json!({
        "project": "his", "repo": c.repo_of(), "branch": "main", "commit": c.commit_of(),
        "refs": { "files": ["src/a.cs"], "symbols": [], "features": [], "tickets": [] },
        "sections": { "doing": format!("{doing} {secret}"), "done": "đã xong NOTEMARK-done", "decisions": "", "abandoned": "", "pointers": "", "next": "NOTEMARK-next" },
    });
    assert!(!c.hub.call("hub_note", note.clone()).is_error);
    assert!(
        c.hub
            .call("hub", json!({ "mode": "note", "note": note }))
            .is_error
    );
    let rows: Vec<(String, String)> = c
        .hub
        .store
        .read(|cn| {
            let mut st = cn.prepare(
                "SELECT tool, args_json FROM tool_log WHERE tool IN ('hub', 'hub_note')",
            )?;
            let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .unwrap();
    assert_eq!(rows.len(), 2);
    for (_, args_json) in &rows {
        for m in ["NOTEMARK", "Sup3rS3cretVal9", "password", "đã xong"] {
            assert!(!args_json.contains(m), "{m}");
        }
    }
    let via_note: Value =
        serde_json::from_str(&rows.iter().find(|r| r.0 == "hub_note").unwrap().1).unwrap();
    assert!(via_note["sections"]["bytes"].is_number());
    assert_eq!(via_note["sections"].as_object().unwrap().len(), 1);
}

#[test]
fn hub_find_with_a_repo_file_path_returns_the_same_notes_and_knowledge_as_hub_file() {
    let c = ctx();
    let (repo, path) = (c.repo_of(), c.prescription_file());
    let noted = c.hub.call(
        "hub_note",
        json!({
            "project": "his", "repo": repo, "branch": "main", "commit": c.commit_of(),
            "refs": { "files": [path], "symbols": [], "features": [], "tickets": [] },
            "sections": { "doing": "sửa kê đơn", "done": "", "decisions": "", "abandoned": "", "pointers": "", "next": "" },
        }),
    );
    assert!(!noted.is_error);
    let kn = c.hub.call(
        "hub_submit",
        json!({ "kind": "knowledge", "project": "his", "knowledge": { "kind": "decision", "title": "Giữ hàm Save cũ", "body": "tránh: đổi chữ ký Save", "refs": { "files": [path] } } }),
    );
    assert!(!kn.is_error);
    let via_file = c.hub.call(
        "hub_file",
        json!({ "project": "his", "repo": repo, "path": path }),
    );
    let via_find = c.hub.call(
        "hub",
        json!({ "mode": "find", "q": path, "project": "his" }),
    );
    assert!(!via_file.is_error);
    assert!(!via_find.is_error);
    assert_eq!(via_find.data["file"], json!({ "repo": repo, "path": path }));
    assert!(!via_find.data["notes"].as_array().unwrap().is_empty());
    assert!(!via_find.data["knowledge"].as_array().unwrap().is_empty());
    assert_eq!(via_find.data["notes"], via_file.data["notes"]);
    assert_eq!(via_find.data["knowledge"], via_file.data["knowledge"]);
    assert!(via_find.data.to_string().contains("Giữ hàm Save cũ"));
    for k in ["notes", "knowledge", "commits"] {
        assert!(via_find.data.get(k).is_some(), "{k}");
    }
    assert!(bytes(&via_find.data) <= HubMode::Find.bytes());
    // a plain word still runs the normal find
    assert!(c
        .hub(json!({ "mode": "find", "q": "prescription" }))
        .get("file")
        .is_none());
}

#[test]
fn recall_by_session_id_cuts_each_record_text() {
    let c = ctx();
    let recs = vec![c.rec(json!({ "text": "x".repeat(2000) }))];
    c.put_records(recs, "s-long");
    let id: i64 = c
        .hub
        .count("SELECT id FROM session WHERE agent_session = 's-long'");
    let got = c.hub(json!({ "mode": "recall", "q": id.to_string() }));
    let records = got["records"].as_array().unwrap();
    assert!(!records.is_empty());
    for r in records {
        if let Some(t) = r["text"].as_str() {
            assert!(t.chars().count() <= 310);
        }
    }
}

#[test]
fn mode_feature_with_no_match_names_no_features_only_when_no_index_in_scope_has_one() {
    let c = ctx();
    c.hub.exec(
        "INSERT INTO repos(project_id, name, origin, conventions, default_branch, exclude_json, feature_regex)
         SELECT id, 'his-web', 'path:/x', 'generic', 'main', '[]', '' FROM projects WHERE slug = 'his'",
    );
    // the project's indexes have features: an unknown code is just no match
    let r = c.hub(json!({ "mode": "feature", "q": "ZZ99F99999" }));
    assert_eq!(r["reason"], "no_match", "{r}");
    // the enrolled repo was never indexed: it has no feature to match yet
    let r = c.hub(json!({ "mode": "feature", "q": "ZZ99F99999", "repo": "his-web" }));
    assert_eq!(r["reason"], "no_features", "{r}");
    assert!(r["items"].as_array().unwrap().is_empty(), "{r}");
}

#[test]
fn mode_feature_lists_files_before_flows_and_says_when_a_repo_is_unknown() {
    let c = ctx();
    let r = c.hub(json!({ "mode": "feature", "q": "M02F00720" }));
    let keys: Vec<&String> = r.as_object().unwrap().keys().collect();
    let pos = |k: &str| keys.iter().position(|x| *x == k);
    assert!(pos("files").is_some(), "{r}");
    assert!(r["files_total"].as_u64().unwrap() >= 1, "{r}");
    if let Some(flows) = pos("flows") {
        assert!(pos("files").unwrap() < flows, "{r}");
    }
    assert!(r["flows"].as_array().map_or(0, Vec::len) <= 3, "{r}");
    let r = c.hub(json!({ "mode": "feature", "q": "M02F00720", "repo": "nope" }));
    assert_eq!(r["reason"], "repo_not_found", "{r}");
}

#[test]
fn mode_feature_follows_a_word_to_the_feature_whose_file_names_carry_it() {
    let c = ctx();
    // no code or name is `prescription`; `M02_Prescription.cs` is a file of M02F00720
    let r = c.hub(json!({ "mode": "feature", "q": "prescription" }));
    assert_eq!(r["feature"]["code"], "M02F00720", "{r}");
}
