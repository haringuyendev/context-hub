//! Port of tests/data-format.test.ts: docs/data-format.md against `ctxhub_core::format::fields()` and the validators, GET /api/format, and the shapes the hub
//! returns. Not here: "one format for every agent" (it starts the plugin hook harness: Task 27) and, in "document", the removal of `content`, which only the input schema of /mcp refuses (`document_without_content_is_refused_by_the_mcp_input_schema`; call_tool reads a missing content as empty). The
//! `repo` kind goes through POST /api/repos, because `RepoConfig` is typed; the route reads a missing `exclude` as [] as Bun's route does, so the
//! removal of `exclude` is checked with a value of the wrong type instead. The tools/call cases run through `call_tool`; the ones that need the input schema and the tools/list go over /mcp.
mod common;

use common::{gz_json, mini_his_v1_v2, Http};
use ctxhub_core::format::{fields, is_valid_index, Field, FORMAT_VERSION};
use ctxhub_server::mcp::tool_calls::DOCUMENT_MAX_BYTES;
use ctxhub_store::auth::HttpError;
use ctxhub_store::knowledge::{
    put_knowledge, MAX_BODY_CHARS, MAX_KEY_CHARS, MAX_REFS, MAX_REF_CHARS, MAX_TITLE_CHARS,
};
use ctxhub_store::notes::{ingest_work_note, AGENT_MAX_CHARS, MAX_PROSE_CHARS};
use ctxhub_store::submit::{ingest_code_index, CodeIndexSubmission};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn doc() -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/data-format.md"),
    )
    .unwrap()
}

#[derive(Debug, Clone, PartialEq)]
struct Row {
    name: String,
    required: bool,
}

/// Tables under the headings of one level (2: received kinds, 3: returned shapes); "có" and "luôn có" mean always.
fn doc_tables(md: &str, level: usize) -> BTreeMap<String, Vec<Row>> {
    let heading = Regex::new(r"^(#{2,3}) ").unwrap();
    let kind_of = Regex::new(r"\(`([a-z-]+)`\)\s*$").unwrap();
    let row_of =
        Regex::new(r"^\|\s*`([^`]+)`\s*\|[^|]*\|\s*(có|không|luôn có|tùy chọn)\s*\|").unwrap();
    let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    let mut kind: Option<String> = None;
    for line in md.split('\n') {
        if let Some(h) = heading.captures(line) {
            kind = if h[1].len() == level {
                kind_of.captures(line).map(|k| k[1].to_string())
            } else {
                None
            };
            if let Some(k) = &kind {
                tables.insert(k.clone(), vec![]);
            }
            continue;
        }
        if let (Some(k), Some(row)) = (&kind, row_of.captures(line)) {
            tables.get_mut(k).unwrap().push(Row {
                name: row[1].to_string(),
                required: &row[2] == "có" || &row[2] == "luôn có",
            });
        }
    }
    tables
}

fn names(rows: &[Row]) -> Vec<String> {
    let mut v: Vec<String> = rows.iter().map(|r| r.name.clone()).collect();
    v.sort();
    v
}

fn field_rows(kind: &str) -> Vec<Field> {
    fields()
        .iter()
        .find(|(k, _)| *k == kind)
        .unwrap()
        .1
        .to_vec()
}

fn field_names(kind: &str) -> Vec<String> {
    let mut v: Vec<String> = field_rows(kind)
        .iter()
        .map(|f| f.name.to_string())
        .collect();
    v.sort();
    v
}

#[test]
fn every_field_in_docs_data_format_md_is_in_fields_and_every_field_in_fields_is_in_the_doc() {
    let doc = doc_tables(&doc(), 2);
    let mut kinds: Vec<&str> = fields().iter().map(|(k, _)| *k).collect();
    kinds.sort();
    assert_eq!(doc.keys().map(String::as_str).collect::<Vec<_>>(), kinds);
    for kind in kinds {
        assert_eq!(names(&doc[kind]), field_names(kind), "{kind}");
        for f in field_rows(kind) {
            assert_eq!(
                doc[kind]
                    .iter()
                    .find(|r| r.name == f.name)
                    .map(|r| r.required),
                Some(f.required),
                "{kind}.{}",
                f.name
            );
        }
    }
}

#[test]
fn the_document_states_the_format_version_and_the_limits_the_code_enforces() {
    let doc = doc();
    assert!(doc.contains(&format!("phiên bản định dạng: {FORMAT_VERSION}")));
    for limit in [
        MAX_PROSE_CHARS,
        MAX_TITLE_CHARS,
        MAX_BODY_CHARS,
        MAX_KEY_CHARS,
        MAX_REFS,
        MAX_REF_CHARS,
        AGENT_MAX_CHARS,
        DOCUMENT_MAX_BYTES / (1024 * 1024),
    ] {
        assert!(doc.contains(&limit.to_string()), "{limit}");
    }
    assert!(doc.contains("/api/format"));
}

#[test]
fn no_field_name_contains_an_agents_event_or_tool_name() {
    let banned = [
        "SessionStart",
        "UserPromptSubmit",
        "PostToolUse",
        "PreToolUse",
        "Stop",
        "SessionEnd",
        "hook_event_name",
        "tool_name",
    ];
    let md = doc();
    let mut all: Vec<String> = fields()
        .iter()
        .flat_map(|(_, f)| f.iter().map(|f| f.name.to_string()))
        .collect();
    for level in [2, 3] {
        all.extend(
            doc_tables(&md, level)
                .values()
                .flatten()
                .map(|r| r.name.clone()),
        );
    }
    assert!(!all.is_empty());
    for name in &all {
        for b in banned {
            assert!(!name.contains(b), "{name} contains {b}");
        }
    }
}

// ---- FIELDS against the validators ----

/// A sample value, or a loud failure: a field without a sample would silently prove nothing.
fn val(sample: &Value, name: &str) -> Value {
    sample
        .get(name)
        .unwrap_or_else(|| panic!("no sample value for field \"{name}\""))
        .clone()
}

fn pick(sample: &Value, rows: &[Field], required: bool) -> Map<String, Value> {
    rows.iter()
        .filter(|r| r.required == required)
        .map(|r| (r.name.to_string(), val(sample, r.name)))
        .collect()
}

fn without(o: &Map<String, Value>, key: &str) -> Value {
    let mut c = o.clone();
    c.remove(key);
    Value::Object(c)
}

fn with(o: &Map<String, Value>, key: &str, v: Value) -> Value {
    let mut c = o.clone();
    c.insert(key.into(), v);
    Value::Object(c)
}

fn refused(r: anyhow::Result<impl std::fmt::Debug>, what: &str) {
    let e = r.expect_err(&format!("accepted, expected a refusal: {what}"));
    assert!(e.downcast_ref::<HttpError>().is_some(), "{what}: {e:#}");
}

/// A hub with project "his", a dev user and (with `with_repo`) the repo his-server.
fn hub_db(with_repo: bool) -> Http {
    let h = Http::new();
    if with_repo {
        let body = json!({ "project": "his", "repo": "his-server", "origin": "git@example.com:org/his-server.git", "conventions": "generic", "default_branch": "main", "exclude": [], "feature_regex": "" });
        ctxhub_store::repos::enroll_repo(
            &h.store,
            &h.dev_user(),
            &serde_json::from_value(body).unwrap(),
            false,
        )
        .unwrap();
    }
    h
}

fn tool_ok(h: &Http, name: &str, args: Value) -> bool {
    !h.tool_as(&h.dev_user(), name, args).is_error
}

#[test]
fn index_required_fields_accepted_each_one_removed_is_rejected_optional_fields_accepted() {
    let lists = [
        "files",
        "features",
        "endpoints",
        "handlers",
        "services",
        "entities",
        "migrations",
        "reports",
        "tests",
        "symbols",
        "calls",
        "commits",
        "docs",
        "warnings",
    ];
    let mut sample = json!({ "engine_version": "1", "repo": "his-server", "branch": "main", "commit": "abc123", "ancestors": [], "indexed_at": "2026-01-01T00:00:00Z", "conventions": "generic" });
    for l in lists {
        sample[l] = json!([]);
    }
    let rows = field_rows("index");
    let base = pick(&sample, &rows, true);
    assert!(is_valid_index(&Value::Object(base.clone())));
    for r in rows.iter().filter(|r| r.required) {
        assert!(!is_valid_index(&without(&base, r.name)), "{}", r.name);
    }
    for r in rows.iter().filter(|r| !r.required) {
        assert!(
            is_valid_index(&with(&base, r.name, val(&sample, r.name))),
            "{}",
            r.name
        );
    }
}

#[test]
fn work_note_required_fields_accepted_each_one_removed_is_rejected_optional_fields_accepted() {
    let h = hub_db(true);
    let dev = h.dev_user();
    let sample = json!({
        "project": "his", "repo": "his-server", "branch": "main", "commit": "abc123", "session_id": "s-1", "auto": true, "dirty": false,
        "refs": { "files": ["a.cs"], "symbols": ["A.B"], "features": ["M02F00720"], "tickets": ["HIS-1"] },
        "sections": { "doing": "d", "done": "d", "decisions": "d", "abandoned": "d", "pointers": "d", "next": "d" }, "agent": "codex",
    });
    let rows = field_rows("work-note");
    let base = pick(&sample, &rows, true);
    let write = |o: &Value| ingest_work_note(&h.store, h.dir.path(), &dev, o);
    assert!(write(&Value::Object(base.clone())).unwrap().id > 0);
    for r in rows.iter().filter(|r| r.required) {
        refused(write(&without(&base, r.name)), r.name);
    }
    for r in rows.iter().filter(|r| !r.required) {
        assert!(
            write(&with(&base, r.name, val(&sample, r.name)))
                .unwrap()
                .id
                > 0,
            "{}",
            r.name
        );
    }
    refused(
        write(&with(&base, "auto", json!(false))),
        "auto false without sections",
    ); // sections are required when auto is false
}

#[test]
fn knowledge_required_fields_accepted_each_one_removed_is_rejected_optional_fields_accepted() {
    let h = hub_db(true);
    let dev = h.dev_user();
    // `supersedes` names the item the first write makes (its key is derived from the title).
    let sample = json!({
        "project": "his", "kind": "fact", "title": "Một sự thật", "body": "Nội dung.", "repo": "his-server", "key": "mot-su-that",
        "refs": { "files": ["a.cs"], "features": ["M02F00720"], "tickets": ["HIS-1"] }, "supersedes": "mot-su-that", "status": "active", "agent": "codex",
    });
    let rows = field_rows("knowledge");
    let base = pick(&sample, &rows, true);
    let write = |o: &Value| put_knowledge(&h.store, h.dir.path(), &dev, o, None);
    assert_eq!(write(&Value::Object(base.clone())).unwrap().version, 1);
    for r in rows.iter().filter(|r| r.required) {
        refused(write(&without(&base, r.name)), r.name);
    }
    for r in rows.iter().filter(|r| !r.required) {
        let mut o = with(&base, r.name, val(&sample, r.name));
        o["title"] = json!(format!("T {}", r.name));
        assert!(write(&o).unwrap().version >= 1, "{}", r.name);
    }
}

#[tokio::test]
async fn repo_required_fields_accepted_each_one_removed_is_rejected_optional_fields_accepted() {
    let h = hub_db(false);
    let sample = json!({
        "project": "his", "repo": "his-web", "conventions": "generic", "default_branch": "main", "exclude": ["bin/"],
        "origin": "git@example.com:org/his-web.git", "local_path": "/tmp/his-web", "feature_regex": "[A-Z]{3}\\d+", "move": true,
    });
    let rows = field_rows("repo");
    // A repo needs exactly one identity (origin or local_path), so the base always carries the origin.
    let mut base = pick(&sample, &rows, true);
    base.insert("origin".into(), val(&sample, "origin"));
    let enroll = |o: Value| {
        let h = &h;
        async move { h.post("/api/repos", Some(&h.dev), &o).await }
    };
    let first = enroll(Value::Object(base.clone())).await;
    assert_eq!(
        (first.status, first.json()["created"].clone()),
        (200, json!(true))
    );
    for r in rows.iter().filter(|r| r.required && r.name != "exclude") {
        assert_eq!(
            enroll(without(&base, r.name)).await.status,
            422,
            "{}",
            r.name
        );
    }
    assert_eq!(
        enroll(with(&base, "exclude", json!("bin"))).await.status,
        422
    );
    assert_eq!(enroll(without(&base, "origin")).await.status, 422);
    let mut folder = without(&base, "origin");
    folder["local_path"] = val(&sample, "local_path");
    folder["repo"] = json!("his-folder");
    folder["conventions"] = json!("folder");
    assert_eq!(enroll(folder).await.json()["created"], true);
    assert_eq!(
        enroll(with(&base, "feature_regex", val(&sample, "feature_regex")))
            .await
            .json()["created"],
        false
    );
    assert_eq!(
        enroll(with(&base, "move", json!(true))).await.json()["created"],
        false
    );
    let all: Vec<&str> = rows.iter().map(|r| r.name).collect();
    for n in ["origin", "local_path", "move"] {
        assert!(all.contains(&n), "{n}");
    }
}

#[test]
fn document_required_fields_accepted_each_one_removed_is_rejected_optional_fields_accepted() {
    let h = hub_db(true);
    let sample = json!({ "project": "his", "filename": "spec.md", "content": "# Đặc tả\n\nNội dung.", "encoding": "text", "note": "ghi chú" });
    let rows = field_rows("document");
    let base = pick(&sample, &rows, true);
    assert!(tool_ok(
        &h,
        "hub_submit_document",
        Value::Object(base.clone())
    ));
    for r in rows.iter().filter(|r| r.required && r.name != "content") {
        assert!(
            !tool_ok(&h, "hub_submit_document", without(&base, r.name)),
            "{}",
            r.name
        );
    }
    for r in rows.iter().filter(|r| !r.required) {
        assert!(
            tool_ok(
                &h,
                "hub_submit_document",
                with(&base, r.name, val(&sample, r.name))
            ),
            "{}",
            r.name
        );
    }
}

#[tokio::test]
async fn document_without_content_is_refused_by_the_mcp_input_schema() {
    let h = hub_db(true);
    let sample = json!({ "project": "his", "filename": "spec.md", "content": "# Đặc tả\n\nNội dung.", "encoding": "text", "note": "ghi chú" });
    let rows = field_rows("document");
    let base = pick(&sample, &rows, true);
    assert!(
        !h.mcp_tool(&h.dev, "hub_submit_document", Value::Object(base.clone()))
            .await
            .is_error
    );
    for r in rows.iter().filter(|r| r.required) {
        assert!(
            h.mcp_tool(&h.dev, "hub_submit_document", without(&base, r.name))
                .await
                .is_error,
            "{}",
            r.name
        );
    }
}

#[tokio::test]
async fn the_input_schemas_of_hub_submit_document_and_hub_submit_name_the_fields_of_the_format() {
    let h = hub_db(true);
    let tools = h.mcp_tools(&h.dev).await;
    let props = |name: &str| -> Vec<String> {
        let t = tools.iter().find(|t| t["name"] == name).unwrap();
        let mut p: Vec<String> = t["inputSchema"]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        p.sort();
        p
    };
    let mut document: Vec<String> = ["project", "filename", "content", "encoding", "note"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    document.sort();
    assert_eq!(props("hub_submit_document"), document);
    for n in ["project", "repo", "branch", "commit", "text"] {
        assert!(props("hub_submit").iter().any(|p| p == n), "{n}");
    }
}

#[test]
fn session_note_required_fields_accepted_each_one_removed_is_rejected() {
    let h = hub_db(true);
    let sample = json!({ "project": "his", "repo": "his-server", "branch": "main", "commit": "abc123", "text": "Ghi chú cuối phiên." });
    let rows = field_rows("session-note");
    assert!(rows.iter().all(|r| r.required));
    let base = pick(&sample, &rows, true);
    let ok = |args: Value| {
        let mut a = args;
        a["kind"] = json!("session-note");
        tool_ok(&h, "hub_submit", a)
    };
    assert!(ok(Value::Object(base.clone())));
    for r in &rows {
        assert!(!ok(without(&base, r.name)), "{}", r.name);
    }
}

/// Every table row and every file under the data dir, as text.
fn everything_stored(h: &Http) -> String {
    let mut parts: Vec<String> = Vec::new();
    let tables: Vec<String> = h
        .store
        .read(|c| {
            let mut st = c.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
            let rows = st
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?;
            Ok(rows)
        })
        .unwrap();
    for t in tables {
        // a virtual table that cannot be scanned is skipped
        let _ = h.store.read(|c| {
            let mut st = c.prepare(&format!("SELECT * FROM \"{t}\""))?;
            let n = st.column_count();
            let rows = st
                .query_map([], |r| {
                    Ok((0..n)
                        .map(|i| format!("{:?}", r.get_ref(i).unwrap()))
                        .collect::<Vec<_>>()
                        .join(","))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            parts.extend(rows);
            Ok(())
        });
    }
    fn walk(dir: &Path, parts: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, parts);
            } else {
                parts.push(String::from_utf8_lossy(&std::fs::read(&p).unwrap()).into_owned());
            }
        }
    }
    walk(h.dir.path(), &mut parts);
    parts.join("\n")
}

#[test]
fn a_note_and_a_knowledge_item_built_from_required_fields_are_accepted_and_an_unknown_extra_field_is_accepted_but_not_stored(
) {
    const MARKER: &str = "zz-unknown-marker-4417";
    let note = json!({ "project": "his", "repo": "his-server", "branch": "main", "commit": "abc", "session_id": "s-2", "auto": true, "dirty": false });
    let item = json!({ "project": "his", "kind": "fact", "title": "Sự thật", "body": "Nội dung." });
    for (kind, base) in [("work-note", note), ("knowledge", item)] {
        let mut keys: Vec<String> = base.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        let required: Vec<String> = field_rows(kind)
            .iter()
            .filter(|f| f.required)
            .map(|f| f.name.to_string())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        assert_eq!(keys, required, "{kind}");
        let write = |h: &Http, o: &Value| {
            let dev = h.dev_user();
            if kind == "work-note" {
                ingest_work_note(&h.store, h.dir.path(), &dev, o)
                    .map(|_| ())
                    .unwrap();
            } else {
                put_knowledge(&h.store, h.dir.path(), &dev, o, None)
                    .map(|_| ())
                    .unwrap();
            }
        };
        let h = hub_db(true);
        write(&h, &base);
        assert!(!everything_stored(&h).contains(MARKER));
        let g = hub_db(true);
        write(
            &g,
            &with(base.as_object().unwrap(), "extra_field", json!(MARKER)),
        );
        assert!(!everything_stored(&g).contains(MARKER), "{kind}");
    }
}

/// One sample payload per kind with a value for every field of `fields()`.
fn full_sample(kind: &str) -> Value {
    match kind {
        "index" => {
            let mut s = json!({ "engine_version": "1", "repo": "his-server", "branch": "main", "commit": "abc123", "ancestors": [], "indexed_at": "2026-01-01T00:00:00Z", "conventions": "generic" });
            for l in [
                "files",
                "features",
                "endpoints",
                "handlers",
                "services",
                "entities",
                "migrations",
                "reports",
                "tests",
                "symbols",
                "calls",
                "commits",
                "docs",
                "warnings",
            ] {
                s[l] = json!([]);
            }
            s
        }
        "work-note" => json!({
            "project": "his", "repo": "his-server", "branch": "main", "commit": "abc123", "session_id": "s-1", "auto": true, "dirty": false,
            "refs": { "files": ["a.cs"], "symbols": ["A.B"], "features": ["M02F00720"], "tickets": ["HIS-1"] },
            "sections": { "doing": "d", "done": "d", "decisions": "d", "abandoned": "d", "pointers": "d", "next": "d" }, "agent": "codex",
        }),
        // `supersedes` names an item the test writes first
        "knowledge" => json!({
            "project": "his", "kind": "fact", "title": "Một sự thật", "body": "Nội dung.", "repo": "his-server", "key": "mot-su-that",
            "refs": { "files": ["a.cs"], "features": ["M02F00720"], "tickets": ["HIS-1"] }, "supersedes": "old-item", "status": "active", "agent": "codex",
        }),
        "repo" => json!({
            "project": "his", "repo": "his-web", "conventions": "generic", "default_branch": "main", "exclude": ["bin/"],
            "origin": "git@example.com:org/his-web.git", "local_path": "/tmp/his-web", "feature_regex": "[A-Z]{3}\\d+", "move": true,
        }),
        "document" => {
            json!({ "project": "his", "filename": "spec.md", "content": "# Đặc tả\n\nNội dung.", "encoding": "text", "note": "ghi chú" })
        }
        "session-note" => {
            json!({ "project": "his", "repo": "his-server", "branch": "main", "commit": "abc123", "text": "Ghi chú cuối phiên." })
        }
        _ => panic!("no sample for {kind}"),
    }
}

/// The payload of `kind` with exactly the keys of `fields()` (a repo has one identity, so the origin goes and local_path stays out), minus `skip`.
fn payload_of(kind: &str, skip: &[&str]) -> Map<String, Value> {
    let sample = full_sample(kind);
    field_rows(kind)
        .iter()
        .filter(|f| !(skip.contains(&f.name) || kind == "repo" && f.name == "local_path"))
        .map(|f| (f.name.to_string(), val(&sample, f.name)))
        .collect()
}

fn reason_of(e: &anyhow::Error) -> String {
    e.downcast_ref::<HttpError>()
        .map_or_else(|| format!("{e:#}"), |h| h.message.clone())
}

/// Offers `payload` to the validator of `kind` in hub `h`: Ok when it is accepted, else the reason given.
async fn offer(h: &Http, kind: &str, payload: Value) -> Result<(), String> {
    let dev = h.dev_user();
    match kind {
        "index" => is_valid_index(&payload)
            .then_some(())
            .ok_or_else(|| "invalid_index".to_string()),
        "work-note" => ingest_work_note(&h.store, h.dir.path(), &dev, &payload)
            .map(|_| ())
            .map_err(|e| reason_of(&e)),
        "knowledge" => put_knowledge(&h.store, h.dir.path(), &dev, &payload, None)
            .map(|_| ())
            .map_err(|e| reason_of(&e)),
        "repo" => {
            let res = h.post("/api/repos", Some(&h.dev), &payload).await;
            if res.status == 200 {
                Ok(())
            } else {
                Err(res.json()["reason"].as_str().unwrap_or("").to_string())
            }
        }
        "document" => {
            let r = h.tool_as(&dev, "hub_submit_document", payload);
            if r.is_error {
                Err(r.data["reason"].as_str().unwrap_or("").to_string())
            } else {
                Ok(())
            }
        }
        _ => {
            let mut p = payload;
            p["kind"] = json!("session-note");
            let r = h.tool_as(&dev, "hub_submit", p);
            if r.is_error {
                Err(r.data["reason"].as_str().unwrap_or("").to_string())
            } else {
                Ok(())
            }
        }
    }
}

const KINDS: [&str; 6] = [
    "index",
    "work-note",
    "knowledge",
    "repo",
    "document",
    "session-note",
];

// Maps "each validator's exported list and FIELDS name the same fields" of the TS file: there the exported `*_FIELD_NAMES` arrays are compared with FIELDS. Rust has
// `fields()` as its one list, so each validator is given exactly the keys of `fields()` plus one key it does not know: accepted, and the unknown key is not stored.
#[tokio::test]
async fn each_validators_exported_list_and_fields_name_the_same_fields() {
    const MARKER: &str = "zz-unknown-marker-5521";
    for kind in KINDS {
        let h = hub_db(true);
        if kind == "knowledge" {
            put_knowledge(&h.store, h.dir.path(), &h.dev_user(), &json!({ "project": "his", "kind": "fact", "title": "Old", "body": "B", "key": "old-item", "repo": "his-server" }), None).unwrap();
        }
        let mut payload = payload_of(kind, &[]);
        payload.insert("zz_unknown".into(), json!(MARKER));
        offer(&h, kind, Value::Object(payload))
            .await
            .unwrap_or_else(|e| panic!("{kind}: refused with {e}"));
        assert!(!everything_stored(&h).contains(MARKER), "{kind}");
    }
}

// Maps "the exported lists are what the validators read" of the TS file: a Proxy there records which keys a validator reads. Without one, the same fact is shown from
// the other side: leave out each required field of `fields()` and the validator refuses the payload, naming that field. Not checked: `content` of a document (the /mcp
// input schema refuses it, Task 17), `exclude` of a repo (the route reads it as []), and the index, whose validator answers only valid or not.
#[tokio::test]
async fn the_exported_lists_are_what_the_validators_read() {
    for kind in KINDS {
        for f in field_rows(kind).iter().filter(|f| f.required) {
            // a repo without origin is judged by local_path, which the repo case above checks
            if (kind == "document" && f.name == "content")
                || (kind == "repo" && (f.name == "exclude" || f.name == "origin"))
            {
                continue;
            }
            let h = hub_db(true);
            let payload = Value::Object(payload_of(kind, &[f.name]));
            let reason = offer(&h, kind, payload)
                .await
                .expect_err(&format!("{kind} without {} was accepted", f.name));
            if kind != "index" {
                assert!(
                    reason.contains(f.name),
                    "{kind} without {}: reason {reason:?}",
                    f.name
                );
            }
        }
    }
}

// "one format for every agent" of the TS file (a note written with agent codex shows in a claude-code session's state block) starts the plugin hook harness and moves to
// Task 27, with the plugin hook tests.

#[tokio::test]
async fn get_api_format_reports_format_version_1() {
    let h = Http::new();
    let res = h.get("/api/format", Some(&h.dev)).await;
    let kinds: Vec<&str> = fields().iter().map(|(k, _)| *k).collect();
    assert_eq!(
        res.pair(),
        (200, json!({ "format_version": "1", "kinds": kinds }))
    );
    assert_eq!(
        res.text(),
        format!(r#"{{"format_version":"1","kinds":{}}}"#, json!(kinds))
    );
    assert_eq!(FORMAT_VERSION, "1");
    assert_eq!(h.get("/api/format", None).await.status, 401);
    assert_eq!(h.get("/health", None).await.json(), json!({ "ok": true }));
}

// ---- what the hub returns ----

const SERVICE: &str = "HIS.Server/Service/M02/M02F00720Service.cs";

/// A hub with an index, notes (one by codex, one automatic, one without agent) and knowledge items (one superseded).
fn seeded_hub() -> (Http, String) {
    let (index, _) = mini_his_v1_v2();
    let repo = index.repo.clone();
    let h = hub_db(false);
    let dev = h.dev_user();
    let cfg = json!({ "project": "his", "repo": repo, "origin": "https://example.com/his-server.git", "conventions": "his-server", "default_branch": "main", "exclude": [], "feature_regex": "" });
    ctxhub_store::repos::enroll_repo(&h.store, &dev, &serde_json::from_value(cfg).unwrap(), false)
        .unwrap();
    ingest_code_index(
        &h.store,
        h.dir.path(),
        &CodeIndexSubmission {
            user_id: dev.id,
            project: "his",
            index_gz: &gz_json(&serde_json::to_value(&index).unwrap()),
            summary: "first",
        },
    )
    .unwrap();
    let note = |session: &str, over: Value| {
        let mut n = json!({
            "project": "his", "repo": repo, "branch": "main", "commit": index.commit, "session_id": session, "auto": false, "dirty": false,
            "refs": { "files": [SERVICE], "symbols": [], "features": ["M02F00720"], "tickets": [] },
            "sections": { "doing": "Đang làm kê đơn PostgreSQL", "done": "xong", "decisions": "dùng PostgreSQL", "abandoned": "", "pointers": "", "next": "tiếp" },
        });
        for (k, v) in over.as_object().unwrap() {
            if v.is_null() {
                n.as_object_mut().unwrap().remove(k);
            } else {
                n[k] = v.clone();
            }
        }
        n
    };
    for n in [
        note("s-codex", json!({ "agent": "codex" })),
        note("s-plain", json!({})),
        note("s-auto", json!({ "auto": true, "sections": null })),
    ] {
        ingest_work_note(&h.store, h.dir.path(), &dev, &n).unwrap();
    }
    let item = |over: Value| {
        let mut i = json!({
            "project": "his", "repo": repo, "kind": "decision", "title": "Dùng PostgreSQL cho báo cáo", "body": "Báo cáo đọc từ bản sao PostgreSQL.",
            "refs": { "files": [SERVICE], "features": ["M02F00720"], "tickets": ["HIS-1"] },
        });
        for (k, v) in over.as_object().unwrap() {
            i[k] = v.clone();
        }
        i
    };
    put_knowledge(
        &h.store,
        h.dir.path(),
        &dev,
        &item(json!({ "key": "pg-cu", "agent": "codex" })),
        None,
    )
    .unwrap();
    put_knowledge(
        &h.store,
        h.dir.path(),
        &dev,
        &item(
            json!({ "key": "pg-moi", "title": "Dùng PostgreSQL bản mới", "supersedes": "pg-cu" }),
        ),
        None,
    )
    .unwrap();
    put_knowledge(&h.store, h.dir.path(), &dev, &json!({ "project": "his", "kind": "convention", "title": "Quy ước đặt tên PostgreSQL", "body": "snake_case.", "key": "ten" }), None).unwrap();
    (h, repo)
}

fn objects_in(x: &Value) -> Vec<&Value> {
    match x {
        Value::Array(a) => a.iter().collect(),
        Value::Null => vec![],
        o => vec![o],
    }
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

#[tokio::test]
async fn the_documents_tables_list_every_key_the_hub_returns_and_the_keys_it_says_are_always_present_are(
) {
    let shapes = doc_tables(&doc(), 3);
    let checked = std::cell::RefCell::new(BTreeSet::<String>::new());
    let matches = |shape: &str, found: &[&Value]| {
        checked.borrow_mut().insert(shape.to_string());
        let rows = shapes
            .get(shape)
            .unwrap_or_else(|| panic!("the document has a table for {shape}"));
        let objects: Vec<&Value> = found.iter().flat_map(|f| objects_in(f)).collect();
        assert!(!objects.is_empty(), "a real response carries {shape}");
        for o in objects {
            for key in o.as_object().unwrap().keys() {
                assert!(
                    names(rows).contains(key),
                    "{shape}.{key} is in the document"
                );
            }
            for r in rows.iter().filter(|r| r.required) {
                assert!(
                    o.get(&r.name).is_some(),
                    "{shape}.{} is always present",
                    r.name
                );
            }
        }
    };
    let (h, repo) = seeded_hub();
    let t = Some(h.dev.as_str());
    let api = |path: String, body: Option<Value>| {
        let h = &h;
        async move {
            let res = match body {
                Some(b) => h.post(&path, t, &b).await,
                None => h.get(&path, t).await,
            };
            assert_eq!(res.status, 200, "{path}: {}", res.text());
            res.json()
        }
    };
    let state = api(
        format!("/api/state?project=his&repo={repo}&branch=main"),
        None,
    )
    .await;
    let file = api(
        format!(
            "/api/file?project=his&repo={repo}&path={}",
            urlencode(SERVICE)
        ),
        None,
    )
    .await;
    let recalled = api(
        "/api/recall".into(),
        Some(json!({ "project": "his", "repo": repo, "prompt": "PostgreSQL M02F00720 kê đơn" })),
    )
    .await;
    let dev = h.dev_user();
    let via_mcp = h
        .tool_as(
            &dev,
            "hub_state",
            json!({ "project": "his", "repo": repo, "branch": "main" }),
        )
        .data;
    let file_via_mcp = h
        .tool_as(
            &dev,
            "hub_file",
            json!({ "project": "his", "repo": repo, "path": SERVICE }),
        )
        .data;
    // twenty hits are over 4096 bytes, so they come in pages: follow `more` to get them all
    let mut hits: Vec<Value> = Vec::new();
    let mut args = Some(json!({ "project": "his", "query": "PostgreSQL M02F00720" }));
    while let Some(a) = args {
        let page = h.tool_as(&dev, "hub_search", a).data;
        hits.extend(
            page.as_array()
                .cloned()
                .unwrap_or_else(|| page["items"].as_array().cloned().unwrap_or_default()),
        );
        args = page.get("more").map(|m| m["args"].clone());
    }
    let notes = |v: &Value| v["notes"].as_array().unwrap().clone();
    assert!(notes(&state).iter().any(|n| n["agent"] == "codex"));
    assert!(notes(&state).iter().any(|n| n.get("agent").is_none())); // an entry without agent has no agent field
    assert!(!state["unwritten"].as_array().unwrap().is_empty());
    assert!(hits.iter().any(|x| x["status"] == "superseded"));

    matches("state", &[&state, &via_mcp]);
    matches("file", &[&file, &file_via_mcp]);
    let recalled_notes: Vec<Value> = recalled["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i.get("note").cloned())
        .collect();
    let all_notes: Vec<Value> = notes(&state)
        .into_iter()
        .chain(notes(&file))
        .chain(recalled_notes)
        .collect();
    matches("note-view", &all_notes.iter().collect::<Vec<_>>());
    matches("knowledge-line", &[&state["knowledge"]]);
    matches("file-knowledge-line", &[&file["knowledge"]]);
    matches("recall-item", &[&recalled["items"]]);
    matches("search-hit", &hits.iter().collect::<Vec<_>>());

    let mut sources: Vec<Value> = Vec::new();
    for list in [
        &state["notes"],
        &state["knowledge"],
        &state["unwritten"],
        &file["commits"],
        &recalled["items"],
    ] {
        sources.extend(list.as_array().unwrap().iter().map(|x| x["source"].clone()));
    }
    matches("source", &sources.iter().collect::<Vec<_>>());
    let mut opened: Vec<Value> = Vec::new();
    for source in &sources {
        let got = h.tool_as(&dev, "hub_get", json!({ "source": source })).data;
        if got.get("items").is_none() {
            opened.push(got);
        }
    }
    assert!(opened.iter().any(|o| o.get("versions").is_some()));
    matches("source-text", &opened.iter().collect::<Vec<_>>());
    let versions: Vec<Value> = opened
        .iter()
        .flat_map(|o| {
            o.get("versions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        })
        .collect();
    matches("knowledge-version", &versions.iter().collect::<Vec<_>>());
    assert_eq!(
        checked.borrow().iter().cloned().collect::<Vec<_>>(),
        shapes.keys().cloned().collect::<Vec<_>>(),
        "no table in the document goes unchecked"
    );
    let mut meta_keys = names(&shapes["source"]);
    meta_keys.extend(["current".to_string(), "row".to_string()]);
    for o in &opened {
        for key in o["meta"].as_object().unwrap().keys() {
            assert!(meta_keys.contains(key), "meta.{key}");
        }
    }
}
