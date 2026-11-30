//! Port of tests/server-feature-search.test.ts. The search text of a feature lives in feature_text (the Bun feature_search table);
//! the unified graph has no table of that name (see store/src/feature_search.rs).
mod common;

use common::{mini_his, Hub};
use ctxhub_core::format::IndexJson;
use ctxhub_store::feature_search::{ensure_feature_search, feature_names, search_feature_codes};
use ctxhub_store::submissions::delete_submission;
use ctxhub_store::submit::{ingest_document, DocumentSubmission};
use ctxhub_store::Store;
use serde_json::{json, Value};

const CODE: &str = "M02F00720";

fn hub(projects: &[&str]) -> Hub {
    Hub::new(projects)
}

/// Enrols a his-server repo of "his" that declares the MedViet feature regex, so the documents name feature codes.
fn declare_his(h: &Hub) {
    ctxhub_store::repos::enroll_repo(
        &h.store,
        &h.dev,
        &ctxhub_store::repos::RepoConfig {
            project: "his".into(),
            repo: "his-server".into(),
            origin: "git@example.com:org/his-server.git".into(),
            local_path: None,
            conventions: ctxhub_core::config::Conventions::HisServer,
            default_branch: "main".into(),
            exclude: vec![],
            feature_regex: ctxhub_core::config::HIS_SERVER_FEATURE_REGEX.into(),
        },
        false,
    )
    .unwrap();
}

fn pid(h: &Hub, slug: &str) -> i64 {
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

fn text_of(store: &Store, project: &str, code: &str) -> Option<String> {
    store
        .read(|c| {
            Ok(c.query_row(
                "SELECT s.text FROM feature_text s JOIN projects p ON p.id = s.project_id WHERE p.slug = ?1 AND s.code = ?2",
                [project, code],
                |r| r.get(0),
            )
            .ok())
        })
        .unwrap()
}

fn codes(h: &Hub, project: &str, q: &str) -> Vec<String> {
    let id = pid(h, project);
    h.store
        .read(|c| {
            Ok(search_feature_codes(c, id, q)?
                .into_iter()
                .map(|r| r.code)
                .collect())
        })
        .unwrap()
}

fn index() -> IndexJson {
    mini_his()
}

fn submit(h: &Hub, project: &str) {
    h.submit_index(project, &index());
}

fn document(h: &Hub, name: &str, md: &str) -> i64 {
    ingest_document(
        &h.store,
        h.data_dir(),
        &DocumentSubmission {
            user_id: h.dev.id,
            project: "his",
            filename: name,
            bytes: md.as_bytes(),
            note: None,
        },
    )
    .unwrap()
    .id
}

#[test]
fn ingesting_an_index_builds_search_text_for_each_of_its_features() {
    let h = hub(&["his"]);
    submit(&h, "his");
    for f in &index().features {
        assert!(text_of(&h.store, "his", &f.code).is_some(), "{}", f.code);
    }
    assert!(text_of(&h.store, "his", CODE)
        .unwrap()
        .contains("m02f00720"));
}

#[test]
fn prescription_finds_m02f00720_on_mini_his_through_its_endpoint_and_handler_names() {
    let h = hub(&["his"]);
    submit(&h, "his");
    let text = text_of(&h.store, "his", CODE).unwrap();
    assert!(text.split(' ').any(|w| w == "prescription"));
    assert!(codes(&h, "his", "prescription").contains(&CODE.to_string()));
}

#[test]
fn chi_dinh_finds_m02f00720_through_its_document_title() {
    // No fixture document titles M02F00720 "Chỉ định" (spec.md's title is "Đặc tả kê đơn"), so the document is written here.
    let h = hub(&["his"]);
    declare_his(&h);
    submit(&h, "his");
    assert!(!codes(&h, "his", "chi dinh").contains(&CODE.to_string()));
    document(
        &h,
        "chi-dinh.md",
        &format!("# Chỉ định thuốc\n\nQuy tắc của {CODE} khi bác sĩ kê đơn.\n"),
    );
    assert!(codes(&h, "his", "chi dinh").contains(&CODE.to_string()));
}

#[test]
fn quotes_stars_colons_and_brackets_in_a_query_do_not_break_the_search() {
    let h = hub(&["his"]);
    submit(&h, "his");
    for q in [
        "\"prescription",
        "prescri*",
        "code:M02F00720",
        "[a] (b) {c} AND OR NOT",
        "'; DROP TABLE x;--",
    ] {
        codes(&h, "his", q);
    }
    assert!(codes(&h, "his", "code:M02F00720").contains(&CODE.to_string()));
    assert_eq!(codes(&h, "his", "\"*:()"), Vec::<String>::new());
}

#[test]
fn a_database_from_before_the_table_gets_it_on_open_without_re_indexing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hub.db");
    {
        let h = Hub::with_store(Store::open(&path).unwrap(), &["his"]);
        submit(&h, "his");
        h.exec("DROP TABLE feature_text_fts; DROP TABLE feature_text");
    }
    let again = Store::open(&path).unwrap();
    assert!(text_of(&again, "his", CODE)
        .unwrap()
        .contains("prescription"));
    let id: i64 = again
        .read(|c| {
            Ok(
                c.query_row("SELECT id FROM projects WHERE slug = 'his'", [], |r| {
                    r.get(0)
                })?,
            )
        })
        .unwrap();
    let found: Vec<String> = again
        .read(|c| {
            Ok(search_feature_codes(c, id, "prescription")?
                .into_iter()
                .map(|r| r.code)
                .collect())
        })
        .unwrap();
    assert!(found.contains(&CODE.to_string()));
}

#[test]
fn opening_twice_rebuilds_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hub.db");
    {
        let h = Hub::with_store(Store::open(&path).unwrap(), &["his"]);
        submit(&h, "his");
        h.store
            .write(|c| {
                Ok(c.execute(
                    "UPDATE feature_text SET text = 'sentinel' WHERE code = ?1",
                    [CODE],
                )?)
            })
            .unwrap();
    }
    let again = Store::open(&path).unwrap();
    again.write(ensure_feature_search).unwrap();
    assert_eq!(text_of(&again, "his", CODE).as_deref(), Some("sentinel"));
}

#[test]
fn a_projects_features_do_not_appear_in_another_projects_search() {
    let h = hub(&["his", "other"]);
    submit(&h, "his");
    assert!(!codes(&h, "his", "prescription").is_empty());
    assert_eq!(codes(&h, "other", "prescription"), Vec::<String>::new());
    assert_eq!(text_of(&h.store, "other", CODE), None);
}

// ---- feature names from knowledge items ----

const NAME: &str = "Kê đơn thuốc";

fn seeded() -> Hub {
    let h = hub(&["his"]);
    submit(&h, "his");
    h
}

fn put(h: &Hub, project: &str, extra: Value) -> Value {
    let mut input = json!({ "project": project, "kind": "fact", "body": "Tên gọi của tính năng.", "refs": { "features": [CODE] } });
    for (k, v) in extra.as_object().unwrap() {
        input[k] = v.clone();
    }
    let put = ctxhub_store::knowledge::put_knowledge(&h.store, h.data_dir(), &h.dev, &input, None)
        .unwrap();
    json!({ "key": put.key, "version": put.version })
}

fn names(h: &Hub, project: &str, code: &str) -> Vec<ctxhub_store::feature_search::FeatureName> {
    let id = pid(h, project);
    h.store.read(|c| feature_names(c, id, code)).unwrap()
}

#[test]
fn a_knowledge_item_that_references_a_feature_makes_its_title_find_the_feature() {
    let h = seeded();
    assert!(!codes(&h, "his", "ke don thuoc").contains(&CODE.to_string()));
    put(&h, "his", json!({ "title": NAME }));
    assert!(codes(&h, "his", "ke don thuoc").contains(&CODE.to_string()));
}

#[test]
fn two_items_by_two_agents_with_two_titles_both_find_it() {
    let h = seeded();
    put(
        &h,
        "his",
        json!({ "title": NAME, "key": "ten-a", "agent": "claude-code" }),
    );
    put(
        &h,
        "his",
        json!({ "title": "Đơn ngoại trú", "key": "ten-b", "agent": "codex" }),
    );
    assert!(codes(&h, "his", "ke don thuoc").contains(&CODE.to_string()));
    assert!(codes(&h, "his", "ngoai tru").contains(&CODE.to_string()));
}

#[test]
fn feature_names_returns_each_title_with_its_agent_and_time() {
    let h = seeded();
    put(
        &h,
        "his",
        json!({ "title": NAME, "key": "ten-a", "agent": "claude-code" }),
    );
    put(
        &h,
        "his",
        json!({ "title": "Đơn ngoại trú", "key": "ten-b" }),
    );
    let n = names(&h, "his", CODE);
    let mut titles: Vec<&str> = n.iter().map(|x| x.title.as_str()).collect();
    titles.sort();
    let mut want = vec![NAME, "Đơn ngoại trú"];
    want.sort();
    assert_eq!(titles, want);
    assert_eq!(
        n.iter().find(|x| x.title == NAME).unwrap().agent.as_deref(),
        Some("claude-code")
    );
    assert_eq!(
        n.iter().find(|x| x.title == "Đơn ngoại trú").unwrap().agent,
        None
    );
    for x in &n {
        let b = x.updated_at.as_bytes();
        assert!(
            b.len() > 10 && b[4] == b'-' && b[7] == b'-' && b[10] == b'T',
            "{}",
            x.updated_at
        );
    }
    assert!(names(&h, "his", "M99F99999").is_empty());
}

#[test]
fn a_superseded_item_stops_matching_and_its_successor_matches() {
    let h = seeded();
    put(&h, "his", json!({ "title": NAME, "key": "ten-cu" }));
    put(
        &h,
        "his",
        json!({ "title": "Chỉ định đơn", "key": "ten-moi", "supersedes": "ten-cu" }),
    );
    assert!(!codes(&h, "his", "thuoc").contains(&CODE.to_string()));
    assert!(codes(&h, "his", "chi dinh don").contains(&CODE.to_string()));
    assert_eq!(
        names(&h, "his", CODE)
            .iter()
            .map(|n| n.title.clone())
            .collect::<Vec<_>>(),
        vec!["Chỉ định đơn".to_string()]
    );
}

#[test]
fn a_retired_item_stops_matching() {
    let h = seeded();
    put(&h, "his", json!({ "title": NAME, "key": "ten-a" }));
    assert!(codes(&h, "his", "ke don thuoc").contains(&CODE.to_string()));
    put(
        &h,
        "his",
        json!({ "title": NAME, "key": "ten-a", "status": "retired" }),
    );
    assert!(!codes(&h, "his", "ke don thuoc").contains(&CODE.to_string()));
}

#[test]
fn a_new_version_that_drops_the_reference_stops_matching() {
    let h = seeded();
    put(&h, "his", json!({ "title": NAME, "key": "ten-a" }));
    put(
        &h,
        "his",
        json!({ "title": NAME, "key": "ten-a", "refs": { "features": [] } }),
    );
    assert!(!codes(&h, "his", "ke don thuoc").contains(&CODE.to_string()));
}

#[test]
fn a_lower_case_code_in_refs_still_attaches() {
    let h = seeded();
    put(
        &h,
        "his",
        json!({ "title": NAME, "refs": { "features": [CODE.to_lowercase()] } }),
    );
    assert!(codes(&h, "his", "ke don thuoc").contains(&CODE.to_string()));
    assert_eq!(
        names(&h, "his", CODE)
            .iter()
            .map(|n| n.title.clone())
            .collect::<Vec<_>>(),
        vec![NAME.to_string()]
    );
}

#[test]
fn a_newly_submitted_document_that_carries_the_code_adds_its_heading() {
    let h = seeded();
    declare_his(&h);
    document(
        &h,
        "quy-trinh.md",
        &format!("# Quy trình kê đơn\n\nBước đầu của {CODE}.\n"),
    );
    assert!(codes(&h, "his", "quy trinh").contains(&CODE.to_string()));
}

#[test]
fn deleting_the_submission_removes_its_name() {
    let h = seeded();
    declare_his(&h);
    put(&h, "his", json!({ "title": NAME, "key": "ten-a" }));
    let submission_id: i64 = h.count("SELECT submission_id FROM knowledge WHERE key = 'ten-a'");
    assert!(codes(&h, "his", "ke don thuoc").contains(&CODE.to_string()));
    delete_submission(&h.store, h.data_dir(), submission_id).unwrap();
    assert!(!codes(&h, "his", "ke don thuoc").contains(&CODE.to_string()));

    let doc = document(
        &h,
        "quy-trinh.md",
        &format!("# Quy trình kê đơn\n\nBước đầu của {CODE}.\n"),
    );
    assert!(codes(&h, "his", "quy trinh").contains(&CODE.to_string()));
    delete_submission(&h.store, h.data_dir(), doc).unwrap();
    assert!(!codes(&h, "his", "quy trinh").contains(&CODE.to_string()));
    assert!(text_of(&h.store, "his", CODE)
        .unwrap()
        .contains("prescription"));
}

#[test]
fn deleting_the_newest_version_brings_the_older_title_back() {
    let h = seeded();
    put(&h, "his", json!({ "title": NAME, "key": "ten-a" }));
    put(
        &h,
        "his",
        json!({ "title": "Đơn ngoại trú", "key": "ten-a" }),
    );
    assert!(!codes(&h, "his", "thuoc").contains(&CODE.to_string()));
    let newest: i64 =
        h.count("SELECT submission_id FROM knowledge WHERE key = 'ten-a' AND version = 2");
    delete_submission(&h.store, h.data_dir(), newest).unwrap();
    assert!(codes(&h, "his", "thuoc").contains(&CODE.to_string()));
    assert!(!codes(&h, "his", "ngoai tru").contains(&CODE.to_string()));
}

#[test]
fn a_name_set_on_one_project_does_not_find_a_feature_of_another() {
    let h = hub(&["his", "other"]);
    submit(&h, "his");
    submit(&h, "other");
    put(&h, "other", json!({ "title": NAME, "body": "x" }));
    assert!(codes(&h, "other", "ke don thuoc").contains(&CODE.to_string()));
    assert!(!codes(&h, "his", "ke don thuoc").contains(&CODE.to_string()));
}
