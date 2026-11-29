//! Port of tests/server-notes.test.ts
mod common;

use common::{count, http_error, new_user, store_with_projects, strings};
use ctxhub_store::auth::{Role, User};
use ctxhub_store::notes::{ingest_work_note, SECTION_TITLES};
use ctxhub_store::queries::common::{Answer, SourceKind};
use ctxhub_store::queries::search::{search, SearchKind, SearchOptions};
use ctxhub_store::queries::source::get_source;
use ctxhub_store::submissions::delete_submission;
use ctxhub_store::Store;
use serde_json::{json, Value};

struct Hub {
    store: Store,
    dir: tempfile::TempDir,
    dev: User,
    ba: User,
}

fn hub() -> Hub {
    let store = store_with_projects(&[(1, "his")]);
    let dev = new_user(&store, "hai", Role::Dev);
    let ba = new_user(&store, "an", Role::Ba);
    Hub {
        store,
        dir: tempfile::tempdir().unwrap(),
        dev,
        ba,
    }
}

fn sections() -> Value {
    json!({ "doing": "Đang sửa Save", "done": "Đã xong validate", "decisions": "Dùng transaction", "abandoned": "Thử cache, bỏ",
            "pointers": "Xem KhamBenhService", "next": "Viết test" })
}

fn input() -> Value {
    json!({
        "project": "his", "repo": "his-server", "branch": "main", "commit": "abc123", "session_id": "s1", "auto": false, "dirty": true,
        "refs": { "files": ["src/a.cs", "src/b.cs"], "symbols": ["KhamBenhService.Save"], "features": ["M02F00720"], "tickets": ["HIS-12"] },
        "sections": sections(),
    })
}

fn with(over: Value) -> Value {
    common::merge(input(), over)
}

fn submit(h: &Hub, n: &Value) -> anyhow::Result<ctxhub_store::notes::IngestedNote> {
    ingest_work_note(&h.store, h.dir.path(), &h.dev, n)
}

fn note_text(h: &Hub, id: i64) -> String {
    let path: String = h
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT payload_path FROM submissions WHERE id = ?1",
                [id],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    std::fs::read_to_string(h.dir.path().join(path).join("note.md")).unwrap()
}

fn expect_http(r: anyhow::Result<impl std::fmt::Debug>, status: u16, message: &str) {
    let e = r.unwrap_err();
    assert_eq!(http_error(&e), (status, message.to_string()));
}

#[test]
fn stores_refs_and_six_sections() {
    let h = hub();
    let r = submit(&h, &input()).unwrap();
    let kind: String = h
        .store
        .read(|c| {
            Ok(
                c.query_row("SELECT kind FROM submissions WHERE id = ?1", [r.id], |x| {
                    x.get(0)
                })?,
            )
        })
        .unwrap();
    assert_eq!(kind, "work-note");
    assert_eq!(r.redacted, 0);
    let hits = h
        .store
        .read(|c| {
            search(
                c,
                "KhamBenhService",
                &SearchOptions {
                    project: Some("his"),
                    kinds: vec![SearchKind::Note],
                    ..SearchOptions::default()
                },
            )
        })
        .unwrap()
        .found()
        .unwrap();
    let text = h
        .store
        .read(|c| get_source(c, h.dir.path(), &hits[0].source))
        .unwrap()
        .found()
        .unwrap()
        .text;
    for (_, title) in SECTION_TITLES {
        assert!(text.contains(&format!("## {title}")), "{title}");
    }
    assert_eq!(note_text(&h, r.id), text);
    let rows = h
        .store
        .read(|c| {
            let mut q = c.prepare("SELECT repo, kind, value FROM note_refs WHERE submission_id = ?1 ORDER BY kind, value")?;
            let v = q.query_map([r.id], |x| Ok((x.get::<_, String>(0)?, x.get::<_, String>(1)?, x.get::<_, String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(v)
        })
        .unwrap();
    let expect = [
        ("feature", "M02F00720"),
        ("file", "src/a.cs"),
        ("file", "src/b.cs"),
        ("symbol", "KhamBenhService.Save"),
        ("ticket", "HIS-12"),
    ];
    assert_eq!(
        rows,
        expect
            .iter()
            .map(|(k, v)| ("his-server".to_string(), k.to_string(), v.to_string()))
            .collect::<Vec<_>>()
    );
    let wn: (String, i64, i64) = h
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT session_id, auto, dirty FROM work_notes WHERE submission_id = ?1",
                [r.id],
                |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?)),
            )?)
        })
        .unwrap();
    assert_eq!(wn, ("s1".to_string(), 0, 1));
    let chunk: Vec<(String, String)> = h
        .store
        .read(|c| {
            let mut q = c.prepare("SELECT origin, features FROM chunk WHERE submission_id = ?1")?;
            let v = q
                .query_map([r.id], |x| Ok((x.get(0)?, x.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(v)
        })
        .unwrap();
    assert_eq!(
        chunk.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(),
        ["note"]
    );
    assert_eq!(
        serde_json::from_str::<Value>(&chunk[0].1).unwrap(),
        json!(["M02F00720"])
    );
}

#[test]
fn auto_note_needs_no_sections() {
    let h = hub();
    let r = submit(&h, &with(json!({ "auto": true, "sections": null }))).unwrap();
    let text = note_text(&h, r.id);
    assert!(text.contains("## File đã sửa"));
    assert!(text.contains("src/a.cs"));
    expect_http(
        submit(&h, &with(json!({ "auto": false, "sections": null }))),
        422,
        "missing_field:sections",
    );
}

#[test]
fn rejects_malformed_input_with_missing_field() {
    let h = hub();
    expect_http(
        submit(&h, &with(json!({ "repo": null }))),
        422,
        "missing_field:repo",
    );
    expect_http(
        submit(&h, &with(json!({ "auto": "yes" }))),
        422,
        "missing_field:auto",
    );
    let r = submit(&h, &with(json!({ "refs": null }))).unwrap();
    assert_eq!(
        count(
            &h.store,
            &format!(
                "SELECT COUNT(*) FROM note_refs WHERE submission_id = {}",
                r.id
            )
        ),
        0
    );
}

#[test]
fn rejects_prose_over_2000_characters() {
    let h = hub();
    let total = |s: &Value| {
        s.as_object()
            .unwrap()
            .values()
            .map(|v| v.as_str().unwrap().chars().count())
            .sum::<usize>()
    };
    let exact = json!({ "doing": "đ".repeat(1995), "done": "a", "decisions": "a", "abandoned": "a", "pointers": "a", "next": "a" });
    assert_eq!(total(&exact), 2000);
    submit(&h, &with(json!({ "sections": exact }))).unwrap();
    let mut over = exact.clone();
    over["done"] = json!("aa");
    assert_eq!(total(&over), 2001);
    expect_http(
        submit(&h, &with(json!({ "sections": over }))),
        422,
        "note_too_long",
    );
    assert_eq!(count(&h.store, "SELECT COUNT(*) FROM submissions"), 1);
}

#[test]
fn redacts_a_connection_string() {
    let h = hub();
    let secret = "Server=db;User Id=sa;Password=Abc12345;";
    let mut s = sections();
    s["decisions"] = json!(format!("Dùng cấu hình\n{secret}\nxong phần này"));
    let r = submit(&h, &with(json!({ "sections": s }))).unwrap();
    assert_eq!(r.redacted, 1);
    let text = note_text(&h, r.id);
    assert!(!text.contains("Abc12345"));
    assert!(regex::Regex::new(r"\[ctxhub: redacted \w+\]")
        .unwrap()
        .is_match(&text));
    assert!(text.contains("Dùng cấu hình"));
    assert!(text.contains("xong phần này"));
    let found = h
        .store
        .read(|c| {
            search(
                c,
                "Abc12345",
                &SearchOptions {
                    project: Some("his"),
                    ..SearchOptions::default()
                },
            )
        })
        .unwrap();
    assert!(!serde_json::to_string(
        &found
            .found()
            .map(|v| v.iter().map(|x| x.snippet.clone()).collect::<Vec<_>>())
    )
    .unwrap()
    .contains("Abc12345"));
    assert!(!strings(
        &h.store,
        "SELECT refs_json || coalesce(sections_json, '') FROM work_notes"
    )
    .join("")
    .contains("Abc12345"));
}

#[test]
fn drops_a_ref_value_that_is_itself_a_secret() {
    let h = hub();
    let r = submit(&h, &with(json!({ "refs": { "files": ["src/a.cs", "token=AbcDef123456789"], "symbols": [], "features": [], "tickets": [] } }))).unwrap();
    assert_eq!(
        strings(
            &h.store,
            &format!("SELECT value FROM note_refs WHERE submission_id = {}", r.id)
        ),
        ["src/a.cs"]
    );
}

#[test]
fn ba_cannot_submit_a_work_note() {
    let h = hub();
    let e = ingest_work_note(&h.store, h.dir.path(), &h.ba, &input()).unwrap_err();
    assert_eq!(http_error(&e).0, 403);
    assert_eq!(count(&h.store, "SELECT COUNT(*) FROM submissions"), 0);
}

#[test]
fn unknown_project_is_404() {
    let h = hub();
    expect_http(
        submit(&h, &with(json!({ "project": "nope" }))),
        404,
        "project_not_found",
    );
}

#[test]
fn is_found_by_hub_search_as_kind_note() {
    let h = hub();
    submit(&h, &input()).unwrap();
    let hits = h
        .store
        .read(|c| {
            search(
                c,
                "KhamBenhService",
                &SearchOptions {
                    project: Some("his"),
                    ..SearchOptions::default()
                },
            )
        })
        .unwrap();
    let Answer::Found(hits) = hits else {
        panic!("no hits")
    };
    assert!(hits
        .iter()
        .any(|x| x.kind == SearchKind::Note && x.source.kind == SourceKind::Note));
}

#[test]
fn deleting_the_submission_removes_work_notes_and_note_refs_rows() {
    let h = hub();
    let r = submit(&h, &input()).unwrap();
    let path: String = h
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT payload_path FROM submissions WHERE id = ?1",
                [r.id],
                |x| x.get(0),
            )?)
        })
        .unwrap();
    delete_submission(&h.store, h.dir.path(), r.id).unwrap();
    assert_eq!(count(&h.store, "SELECT COUNT(*) FROM work_notes"), 0);
    assert_eq!(count(&h.store, "SELECT COUNT(*) FROM note_refs"), 0);
    assert!(!h.dir.path().join(path).exists());
}
