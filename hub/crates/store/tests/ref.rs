//! Port of tests/server-ref.test.ts. The cases that go through the MCP tools (hub_get arguments, hub_search reply layout) belong
//! to the server crate; here the same behaviour is checked on the store functions behind them: encode/decode of refs, getSource
//! by ref, search hits with their ref and at, paging of hits and of long sources by line range.
mod common;

use common::{enroll, new_user, store_with_projects, submit, synthetic_index};
use ctxhub_core::format::{Commit, Endpoint, Feature, Loc, Symbol};
use ctxhub_store::auth::{Role, User};
use ctxhub_store::queries::common::{Answer, Source, SourceKind};
use ctxhub_store::queries::r#ref::{at_of, decode_ref, encode_ref, with_ref};
use ctxhub_store::queries::search::{search, SearchKind, SearchOptions};
use ctxhub_store::queries::source::{get_source, get_source_lines};
use ctxhub_store::reply::{decode_cursor, page_items, Call, MAX_REPLY_BYTES};
use ctxhub_store::submissions::delete_submission;
use ctxhub_store::submit::{
    ingest_document, ingest_session_note, DocumentSubmission, SessionNoteSubmission,
};
use ctxhub_store::Store;
use serde_json::{json, Value};

fn src(
    submission_id: i64,
    repo: Option<&str>,
    file: &str,
    line: Option<i64>,
    kind: SourceKind,
) -> Source {
    Source {
        submission_id,
        repo: repo.map(Into::into),
        branch: None,
        commit: None,
        file: file.into(),
        line,
        end_line: None,
        kind,
    }
}

struct Hub {
    store: Store,
    dir: tempfile::TempDir,
    dev: User,
}

fn loc(file: &str, line: u32) -> Loc {
    Loc {
        file: file.into(),
        line,
        end_line: None,
    }
}

/// A synthetic hub (tests/hub-synthetic.ts): `features` features with one endpoint each, repo "synthetic", branch main, commit c1.
fn synthetic_hub(extra: impl FnOnce(&mut ctxhub_core::format::IndexJson)) -> Hub {
    let store = store_with_projects(&[(1, "syn")]);
    let dir = tempfile::tempdir().unwrap();
    let dev = new_user(&store, "dev1", Role::Dev);
    let mut idx = synthetic_index();
    idx.features = (1..=2)
        .map(|i| Feature {
            code: format!("M01F0000{i}"),
            module: "M01".into(),
            name: Some(format!("Tính năng {i}")),
            files: vec![format!("F{i}.cs")],
        })
        .collect();
    idx.endpoints = (1..=2)
        .map(|i| Endpoint {
            verb: "GET".into(),
            route: format!("api/M01F0000{i}/action1"),
            controller: format!("M01F0000{i}Controller"),
            method: "Action1".into(),
            sends: None,
            feature: format!("M01F0000{i}"),
            loc: loc(&format!("F{i}.cs"), 1),
        })
        .collect();
    extra(&mut idx);
    submit(&store, dir.path(), &dev, "syn", &idx, "s").unwrap();
    Hub { store, dir, dev }
}

/// One knowledge item version, the way `putKnowledge` stores it: a submission, the knowledge row and its chunk.
fn put_knowledge(
    h: &Hub,
    key: &str,
    title: &str,
    body: &str,
    status: &str,
    superseded_by: Option<&str>,
) -> i64 {
    h.store
        .write(|c| {
            c.execute("INSERT INTO submissions(project_id, kind, submitter_id, repo, branch, \"commit\") VALUES (1, 'knowledge', ?1, 'synthetic', '', '')", [h.dev.id])?;
            let sid = c.last_insert_rowid();
            let version: i64 = c.query_row("SELECT coalesce(max(version), 0) + 1 FROM knowledge WHERE project_id = 1 AND repo = 'synthetic' AND key = ?1", [key], |r| r.get(0))?;
            c.execute(
                "INSERT INTO knowledge(submission_id, project_id, repo, key, version, kind, title, body, status, superseded_by, refs_json) VALUES (?1, 1, 'synthetic', ?2, ?3, 'decision', ?4, ?5, ?6, ?7, '{}')",
                rusqlite::params![sid, key, version, title, body, status, superseded_by],
            )?;
            c.execute("INSERT INTO chunk(rsk, file, heading, text, features, line, origin, submission_id) VALUES ('1|synthetic|', ?1, ?2, ?3, '[]', 1, 'knowledge', ?4)", rusqlite::params![key, title, body, sid])?;
            c.execute("INSERT INTO chunk_fts(rowid, text, heading) VALUES (?1, ?2, ?3)", rusqlite::params![c.last_insert_rowid(), body, title])?;
            Ok(sid)
        })
        .unwrap()
}

fn hub_with_knowledge() -> (Hub, Source) {
    let h = synthetic_hub(|_| {});
    let sid = put_knowledge(
        &h,
        "dung-postgres",
        "Dùng PostgreSQL",
        "Báo cáo đọc từ bản sao.",
        "active",
        None,
    );
    (
        h,
        src(sid, None, "dung-postgres", None, SourceKind::Knowledge),
    )
}

fn read(h: &Hub, s: &Source) -> Answer<ctxhub_store::queries::source::SourceText> {
    h.store.read(|c| get_source(c, h.dir.path(), s)).unwrap()
}

#[test]
fn a_ref_round_trips_for_code_doc_note_commit_and_knowledge_sources() {
    let sources = [
        Source {
            submission_id: 7,
            repo: Some("r".into()),
            branch: Some("main".into()),
            commit: Some("abcdef0123".into()),
            file: "src/Ünï/A b.cs".into(),
            line: Some(12),
            end_line: None,
            kind: SourceKind::Code,
        },
        src(8, None, "docs/spec.md", Some(3), SourceKind::Doc),
        src(9, None, "note.md", None, SourceKind::Note),
        src(10, None, "abcdef0123456789", None, SourceKind::Commit),
        src(
            11,
            None,
            "dung-postgres/với.dấu",
            None,
            SourceKind::Knowledge,
        ),
    ];
    for s in &sources {
        let r = encode_ref(s);
        let ok = r.split('.').count() == 4
            && r.split('.')
                .nth(3)
                .unwrap()
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            && "cdnmk".contains(&r[..1]);
        assert!(ok, "{r}");
        let back = decode_ref(&r).unwrap();
        assert_eq!(
            back,
            src(
                s.submission_id,
                None,
                &s.file,
                s.line.filter(|l| *l > 0),
                s.kind
            )
        );
    }
}

#[test]
fn at_reads_as_repo_commit_file_line_for_code_and_has_a_short_form_for_each_other_kind() {
    let code = Source {
        submission_id: 1,
        repo: Some("his".into()),
        branch: None,
        commit: Some("abcdef0123".into()),
        file: "A.cs".into(),
        line: Some(4),
        end_line: None,
        kind: SourceKind::Code,
    };
    assert_eq!(at_of(&code), "his@abcdef0:A.cs:4");
    assert_eq!(
        at_of(&src(1, None, "spec.md", Some(9), SourceKind::Doc)),
        "spec.md#9"
    );
    assert_eq!(
        at_of(&src(1, Some("his"), "n.md", None, SourceKind::Note)),
        "note:his"
    );
    assert_eq!(
        at_of(&src(
            1,
            Some("his"),
            "abcdef0123456",
            None,
            SourceKind::Commit
        )),
        "his@abcdef0"
    );
    assert_eq!(
        at_of(&src(1, None, "dung-postgres", None, SourceKind::Knowledge)),
        "knowledge:dung-postgres"
    );
}

#[test]
fn hub_get_with_a_ref_returns_the_same_text_as_with_the_source_object() {
    let (h, source) = hub_with_knowledge();
    let by_source = read(&h, &source).found().unwrap();
    let by_ref = read(&h, &decode_ref(&encode_ref(&source)).unwrap())
        .found()
        .unwrap();
    assert_eq!(by_ref.text, "# Dùng PostgreSQL\n\nBáo cáo đọc từ bản sao.");
    assert_eq!(by_ref.text, by_source.text);
}

#[test]
fn hub_get_still_accepts_the_old_source_object() {
    let (h, source) = hub_with_knowledge();
    assert!(read(&h, &source)
        .found()
        .unwrap()
        .text
        .contains("Dùng PostgreSQL"));
}

#[test]
fn a_ref_to_a_deleted_submission_gives_an_empty_answer_with_a_reason() {
    let (h, source) = hub_with_knowledge();
    delete_submission(&h.store, h.dir.path(), source.submission_id).unwrap();
    let r = read(&h, &decode_ref(&encode_ref(&source)).unwrap());
    assert_eq!(
        serde_json::to_value(&r).unwrap(),
        json!({ "items": [], "reason": "no_match" })
    );
}

// Moved to Task 15 (tool layer, tests/server-ref.test.ts:79): "hub_get with both or neither is refused naming the field", and the
// `hub_get { ref: "nonsense" }` half of "a malformed ref is refused naming the field" (the tool answers invalid_field:ref).
#[test]
fn a_malformed_ref_is_refused_naming_the_field() {
    for bad in [
        "",
        "x.1.0.a",
        "k.1.0",
        "k.-1.0.YQ",
        "k.1.x.YQ",
        "k.1.0.***",
        "k.1.0.YQ.extra",
        "k.9007199254740993.0.YQ",
    ] {
        let e = decode_ref(bad).unwrap_err();
        assert_eq!(
            (e.status, e.message.as_str()),
            (422, "invalid_field:ref"),
            "{bad}"
        );
    }
}

#[test]
fn meta_of_a_ref_lookup_carries_repo_branch_and_commit() {
    let (h, source) = hub_with_knowledge();
    let got = read(&h, &decode_ref(&encode_ref(&source)).unwrap())
        .found()
        .unwrap();
    let (repo, branch, commit): (String, String, String) = h
        .store
        .read(|c| {
            Ok(c.query_row(
                "SELECT repo, branch, \"commit\" FROM submissions WHERE id = ?1",
                [source.submission_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        })
        .unwrap();
    assert_eq!(got.meta.source.repo.as_deref(), Some("synthetic"));
    assert_eq!(got.meta.source.repo.as_deref(), Some(repo.as_str()));
    assert_eq!(
        (
            got.meta.source.branch.as_deref(),
            got.meta.source.commit.as_deref()
        ),
        (
            Some(branch).filter(|b| !b.is_empty()).as_deref(),
            Some(commit).filter(|c| !c.is_empty()).as_deref()
        )
    );
}

/// A hub with one hit of every kind a search can return, each found by its own word.
fn hub_with_every_kind() -> Hub {
    synthetic_hub(|idx| {
        idx.files = vec!["Svc/Billing.cs".into()];
        let sym =
            |id: &str, name: &str, container: &str, sig: &str, file: &str, line: u32| Symbol {
                id: id.into(),
                kind: "method".into(),
                name: name.into(),
                container: Some(container.into()),
                signature: sig.into(),
                body: None,
                attributes: vec![],
                attr_args: None,
                feature: None,
                module: None,
                loc: loc(file, line),
            };
        idx.symbols = vec![
            sym("F1.cs#Mau.Chay", "Chay", "Mau", "void Chay()", "F1.cs", 3),
            sym(
                "Svc/Billing.cs#PhieuService.TinhTienVienPhi",
                "TinhTienVienPhi",
                "PhieuService",
                "decimal TinhTienVienPhi()",
                "Svc/Billing.cs",
                7,
            ),
        ];
        idx.commits = vec![Commit {
            hash: "abc1234def5678".into(),
            date: "2026-10-01T00:00:00Z".into(),
            author: "An".into(),
            message: "Sửa kỳ thanh toán quyetoan".into(),
            features: vec![],
            jira: vec![],
            files: vec!["Svc/Billing.cs".into()],
        }];
    })
}

fn find(h: &Hub, q: &str, o: &SearchOptions) -> Vec<Value> {
    let hits = h
        .store
        .read(|c| search(c, q, o))
        .unwrap()
        .found()
        .unwrap_or_default();
    hits.iter().map(with_ref).collect()
}

fn kinds(k: SearchKind) -> SearchOptions<'static> {
    SearchOptions {
        kinds: vec![k],
        ..SearchOptions::default()
    }
}

#[test]
fn a_search_hit_carries_ref_and_at_and_no_source_object() {
    let h = hub_with_every_kind();
    let r = find(&h, "Tính năng", &SearchOptions::default());
    assert!(!r.is_empty());
    for hit in &r {
        let keys: Vec<&str> = hit
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert!(!keys.contains(&"source"));
        assert!(decode_ref(hit["ref"].as_str().unwrap()).is_ok());
        assert!(!hit["at"].as_str().unwrap().is_empty());
        assert_eq!(
            &keys[..6],
            ["kind", "title", "snippet", "score", "ref", "at"]
        );
    }
    assert_eq!(r[0]["at"], "synthetic@c1:F1.cs:0");
}

#[test]
fn hub_get_with_the_ref_of_a_hit_returns_its_text_for_each_kind_of_hit() {
    let h = hub_with_every_kind();
    ingest_document(
        &h.store,
        h.dir.path(),
        &DocumentSubmission {
            user_id: h.dev.id,
            project: "syn",
            filename: "dac-ta.md",
            bytes: "# Đặc tả\n\nQuy trình hoanung ra viện.".as_bytes(),
            note: None,
        },
    )
    .unwrap();
    ingest_session_note(
        &h.store,
        h.dir.path(),
        &SessionNoteSubmission {
            user_id: h.dev.id,
            project: "syn",
            repo: "synthetic",
            branch: "main",
            commit: "c1",
            text: "Đang làm ghinhotamthoi cho phiếu.",
        },
    )
    .unwrap();
    put_knowledge(
        &h,
        "dung-postgres",
        "Dùng PostgreSQL",
        "Báo cáo quyetdinhpg đọc từ bản sao.",
        "active",
        None,
    );
    let queries = [
        ("feature", "Tính năng", SearchKind::Feature),
        ("symbol", "TinhTienVienPhi", SearchKind::Symbol),
        ("commit", "quyetoan", SearchKind::Commit),
        ("file", "Billing", SearchKind::File),
        ("doc", "hoanung", SearchKind::Doc),
        ("note", "ghinhotamthoi", SearchKind::Note),
        ("knowledge", "quyetdinhpg", SearchKind::Knowledge),
    ];
    for (kind, query, k) in queries {
        let hits = find(&h, query, &kinds(k));
        let hit = hits
            .iter()
            .find(|x| x["kind"] == kind)
            .unwrap_or_else(|| panic!("no {kind} hit in {hits:?}"));
        let got = read(&h, &decode_ref(hit["ref"].as_str().unwrap()).unwrap());
        let text = got
            .found()
            .unwrap_or_else(|| panic!("{kind}: {} resolves to nothing", hit["at"]))
            .text;
        assert!(!text.is_empty(), "{kind}");
    }
}

fn pages_of(items: &[Value], call: &Call) -> Vec<(usize, Value)> {
    let mut pages = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..30 {
        let start =
            decode_cursor(call.key.as_deref().unwrap_or(&call.tool), cursor.as_deref()).unwrap();
        let page = page_items(items, call, start, MAX_REPLY_BYTES);
        let next = page
            .get("more")
            .and_then(|m| m["args"]["cursor"].as_str())
            .map(str::to_string);
        pages.push((start, page));
        match next {
            Some(n) => cursor = Some(n),
            None => break,
        }
    }
    pages
}

#[test]
fn twenty_hits_come_in_pages_of_at_most_4096_bytes_that_follow_the_ranking() {
    let h = hub_with_every_kind();
    for i in 0..25 {
        put_knowledge(
            &h,
            &format!("quy-uoc-{i}"),
            &format!("Quy ước số {i} về trang{}", "x".repeat(40)),
            &format!("trangchung {} {i}", "nội dung dài ".repeat(40)),
            "active",
            None,
        );
    }
    let whole = find(
        &h,
        "trangchung",
        &SearchOptions {
            kinds: vec![SearchKind::Knowledge],
            limit: Some(20),
            ..SearchOptions::default()
        },
    );
    assert_eq!(whole.len(), 20);
    let call = Call::new(
        "hub_search",
        json!({ "query": "trangchung", "kinds": ["knowledge"] }),
    );
    let pages = pages_of(&whole, &call);
    let mut refs: Vec<String> = Vec::new();
    for (_, p) in &pages {
        assert!(serde_json::to_string(p).unwrap().len() <= MAX_REPLY_BYTES);
        let items = p.as_array().or_else(|| p["items"].as_array()).unwrap();
        refs.extend(items.iter().map(|x| x["ref"].as_str().unwrap().to_string()));
    }
    assert!(pages.len() > 1);
    assert_eq!(refs.len(), 20);
    assert_eq!(
        refs.iter().collect::<std::collections::HashSet<_>>().len(),
        20
    );
    let ranked: Vec<String> = whole
        .iter()
        .map(|x| x["ref"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(refs, ranked);
}

#[test]
fn a_limit_above_20_is_still_capped_at_20() {
    let h = hub_with_every_kind();
    for i in 0..25 {
        put_knowledge(
            &h,
            &format!("muc-{i}"),
            &format!("Mục {i}"),
            &format!("topgioihan {i}"),
            "active",
            None,
        );
    }
    let r = find(
        &h,
        "topgioihan",
        &SearchOptions {
            limit: Some(500),
            ..SearchOptions::default()
        },
    );
    assert_eq!(r.len(), 20);
}

// The TS assertion `Object.keys(byTitle["Mới"]).slice(-1) == ["status"]` (tests/server-ref.test.ts:248) is about the reply of the
// hub_search tool and moves to the tool layer (Task 15): a plain `with_ref` puts status before ref and at.
#[test]
fn a_knowledge_hit_keeps_its_status() {
    let h = hub_with_every_kind();
    enroll(&h.store, &h.dev, "syn", "synthetic");
    let put = |key: &str, title: &str, body: &str, supersedes: Option<&str>| {
        let mut v = json!({ "project": "syn", "repo": "synthetic", "kind": "decision", "title": title, "body": body, "key": key, "refs": {} });
        if let Some(s) = supersedes {
            v["supersedes"] = json!(s);
        }
        ctxhub_store::knowledge::put_knowledge(&h.store, h.dir.path(), &h.dev, &v, None).unwrap();
    };
    put("cu", "Cũ", "trangthaiphu cũ", None);
    put("moi", "Mới", "trangthaiphu mới", Some("cu"));
    let hits = find(&h, "trangthaiphu", &kinds(SearchKind::Knowledge));
    let status = |t: &str| {
        hits.iter()
            .find(|x| x["title"] == t)
            .map(|x| x["status"].clone())
    };
    assert_eq!(status("Cũ"), Some(json!("superseded")));
    assert_eq!(status("Mới"), Some(json!("active")));
}

mod line_ranges {
    use super::*;

    /// A hub with one document whose only chunk reads `body`; the source is that chunk.
    fn hub_with_body(body: &str) -> (Hub, Source) {
        let h = synthetic_hub(|_| {});
        ingest_document(
            &h.store,
            h.dir.path(),
            &DocumentSubmission {
                user_id: h.dev.id,
                project: "syn",
                filename: "dai.md",
                bytes: "# Dài\n\nx".as_bytes(),
                note: None,
            },
        )
        .unwrap();
        let id: i64 = h
            .store
            .read(|c| {
                Ok(c.query_row(
                    "SELECT submission_id FROM chunk WHERE file = 'dai.md' LIMIT 1",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        h.store
            .write(|c| {
                Ok(c.execute(
                    "UPDATE chunk SET text = ?1 WHERE submission_id = ?2",
                    rusqlite::params![body, id],
                )
                .map(|_| ())?)
            })
            .unwrap();
        (h, src(id, None, "dai.md", None, SourceKind::Doc))
    }

    fn long_body() -> String {
        (0..300)
            .map(|i| format!("dòng {} {}", i + 1, "x".repeat(40)))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn call(s: &Source) -> Call {
        Call::new("hub_get", json!({ "ref": encode_ref(s) }))
    }

    fn page(h: &Hub, s: &Source, from: usize) -> Answer<Value> {
        h.store
            .read(|c| get_source_lines(c, h.dir.path(), s, from, &call(s), MAX_REPLY_BYTES))
            .unwrap()
    }

    fn size(v: &Value) -> usize {
        serde_json::to_string(v).unwrap().len()
    }

    /// Every page of the item, following `more` until it ends.
    fn all_pages(h: &Hub, s: &Source) -> Vec<Value> {
        let mut pages = Vec::new();
        let mut from = 1;
        loop {
            let p = page(h, s, from).found().unwrap();
            let more = p.get("more").cloned();
            pages.push(p);
            let Some(more) = more else { return pages };
            assert_eq!(more["tool"], "hub_get");
            from = decode_cursor("hub_get", more["args"]["cursor"].as_str()).unwrap();
            assert!(pages.len() < 100);
        }
    }

    #[test]
    fn from_line_0_is_refused_naming_the_field() {
        let (h, s) = hub_with_body("một\nhai");
        let e = h
            .store
            .read(|c| get_source_lines(c, h.dir.path(), &s, 0, &call(&s), MAX_REPLY_BYTES))
            .unwrap_err();
        let http = e.downcast_ref::<ctxhub_store::auth::HttpError>().unwrap();
        assert_eq!(
            (http.status, http.message.as_str()),
            (422, "invalid_field:from_line")
        );
    }

    #[test]
    fn a_source_that_fits_is_returned_whole_with_no_more_key() {
        let (h, s) = hub_with_body("một\nhai\nba");
        let r = page(&h, &s, 1).found().unwrap();
        assert_eq!(r["text"], "một\nhai\nba");
        assert!(r.get("more").is_none() && r.get("truncated").is_none());
    }

    #[test]
    fn a_long_source_comes_in_line_ranges_that_join_back_to_the_original_text() {
        let body = long_body();
        let (h, s) = hub_with_body(&body);
        let pages = all_pages(&h, &s);
        assert!(pages.len() > 1);
        assert!(pages.iter().all(|p| size(p) <= 4096));
        assert_eq!(
            pages
                .iter()
                .map(|p| p["text"].as_str().unwrap())
                .collect::<Vec<_>>()
                .join("\n"),
            body
        );
        assert!(pages.iter().all(|p| p.get("truncated").is_none()));
    }

    #[test]
    fn from_line_starts_the_answer_at_that_line() {
        let (h, s) = hub_with_body(&long_body());
        let r = page(&h, &s, 53).found().unwrap();
        assert!(r["text"].as_str().unwrap().starts_with("dòng 53 "));
        assert_eq!(r["range"]["from_line"], 53);
    }

    #[test]
    fn range_carries_the_lines_shown_and_the_total() {
        let body = long_body();
        let (h, s) = hub_with_body(&body);
        let first = page(&h, &s, 1).found().unwrap();
        assert_eq!(first["range"]["from_line"], 1);
        assert_eq!(first["range"]["total_lines"], body.split('\n').count());
        let shown = first["text"].as_str().unwrap().split('\n').count();
        assert_eq!(first["range"]["to_line"], shown);
        let next = decode_cursor("hub_get", first["more"]["args"]["cursor"].as_str()).unwrap();
        assert_eq!(
            page(&h, &s, next).found().unwrap()["range"]["from_line"],
            shown + 1
        );
    }

    #[test]
    fn a_from_line_past_the_end_gives_an_empty_answer_with_a_reason() {
        let (h, s) = hub_with_body("một\nhai");
        let r = page(&h, &s, 99);
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            json!({ "items": [], "reason": "from_line_past_end" })
        );
    }

    #[test]
    fn one_line_longer_than_the_cap_is_cut_on_a_character_boundary_and_marked_truncated() {
        let (h, s) = hub_with_body(&format!("ngắn\n{}\ncuối", "đ".repeat(5000)));
        let r = page(&h, &s, 2).found().unwrap();
        assert_eq!(r["truncated"], true);
        assert!(size(&r) <= 4096);
        assert!(r["text"].as_str().unwrap().chars().all(|c| c == 'đ'));
        let cursor = r["more"]["args"]["cursor"].as_str().unwrap();
        let after = page(&h, &s, decode_cursor("hub_get", Some(cursor)).unwrap())
            .found()
            .unwrap();
        assert_eq!(after["text"], "cuối");
    }

    #[test]
    fn status_superseded_by_and_versions_of_a_knowledge_source_stay_on_the_first_page() {
        let (h, _) = hub_with_knowledge();
        let mut sid = 0;
        for v in 1..=4 {
            let body = (0..30)
                .map(|i| format!("bản {v} dòng {i} {}", "y".repeat(40)))
                .collect::<Vec<_>>()
                .join("\n");
            sid = put_knowledge(
                &h,
                "dung-postgres",
                "Dùng PostgreSQL",
                &body,
                "active",
                None,
            );
        }
        let s = src(sid, None, "dung-postgres", None, SourceKind::Knowledge);
        let first = page(&h, &s, 1).found().unwrap();
        assert!(first.get("status").is_some());
        assert_eq!(first["versions"].as_array().unwrap().len(), 5);
        assert!(size(&first) <= 4096);
        assert!(first.get("more").is_some());
        let next = page(
            &h,
            &s,
            decode_cursor("hub_get", first["more"]["args"]["cursor"].as_str()).unwrap(),
        )
        .found()
        .unwrap();
        for k in ["status", "versions", "superseded_by"] {
            assert!(next.get(k).is_none(), "{k}");
        }
    }
}
