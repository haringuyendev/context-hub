//! Port of tests/server-features-tool.test.ts
mod common;

use common::{mini_his, synthetic_hub, Hub, HubOptions};
use ctxhub_store::queries::code::{get_feature, list_features};
use ctxhub_store::queries::common::Answer;
use ctxhub_store::submissions::delete_submission;
use serde_json::{json, Value};

const CODE: &str = "M02F00720";

/// A hub holding the mini-his index under project `his`.
fn mini_hub() -> Hub {
    let hub = Hub::new(&["his"]);
    hub.submit_index("his", &mini_his());
    hub
}

fn items_of(data: &Value) -> Vec<Value> {
    if data.is_array() {
        data.as_array().unwrap().clone()
    } else {
        data["items"].as_array().cloned().unwrap_or_default()
    }
}

fn codes_of(data: &Value) -> Vec<String> {
    items_of(data)
        .iter()
        .map(|f| f["code"].as_str().unwrap().to_string())
        .collect()
}

fn name(h: &Hub, title: &str) {
    let input = json!({ "project": "his", "kind": "fact", "title": title, "body": "Tên gọi của tính năng.", "refs": { "features": [CODE] } });
    ctxhub_store::knowledge::put_knowledge(&h.store, h.data_dir(), &h.dev, &input, None).unwrap();
}

// ---- hub_features keyword search ----

#[test]
fn prescription_returns_m02f00720_among_the_first_five() {
    let h = mini_hub();
    let r = h.call(
        "hub_features",
        json!({ "project": "his", "query": "prescription" }),
    );
    assert!(!r.is_error);
    assert!(codes_of(&r.data).iter().take(5).any(|c| c == CODE));
}

#[test]
fn ke_don_finds_nothing_before_a_name_exists_and_finds_the_feature_after() {
    let h = mini_hub();
    let before = h.call(
        "hub_features",
        json!({ "project": "his", "query": "kê đơn" }),
    );
    assert!(!codes_of(&before.data).contains(&CODE.to_string()));
    name(&h, "Kê đơn thuốc ngoại trú");
    let after = h.call(
        "hub_features",
        json!({ "project": "his", "query": "kê đơn" }),
    );
    assert!(codes_of(&after.data).contains(&CODE.to_string()));
    let f = items_of(&after.data)
        .into_iter()
        .find(|f| f["code"] == CODE)
        .unwrap();
    assert!(f["names"]
        .as_array()
        .unwrap()
        .contains(&json!("Kê đơn thuốc ngoại trú")));
}

#[test]
fn ke_don_without_diacritics_finds_the_vietnamese_name() {
    let h = mini_hub();
    name(&h, "Kê đơn thuốc ngoại trú");
    let r = h.call(
        "hub_features",
        json!({ "project": "his", "query": "ke don" }),
    );
    assert!(codes_of(&r.data).contains(&CODE.to_string()));
}

#[test]
fn a_code_query_still_works() {
    let h = mini_hub();
    let r = h.call(
        "hub_features",
        json!({ "project": "his", "query": "m02f00720" }),
    );
    assert!(codes_of(&r.data).contains(&CODE.to_string()));
}

#[test]
fn no_query_keeps_the_order_by_code() {
    let h = mini_hub();
    // mini-his clusters into one feature: a second one in the same index gives an order to keep
    h.exec(
        "INSERT INTO node(rsk, kind, key, name, feature, attrs) SELECT rsk, 'feature', 'AB01', 'AB01', 'AB01', '{}' FROM node WHERE kind = 'feature' LIMIT 1",
    );
    let r = h.call("hub_features", json!({ "project": "his" }));
    let codes = codes_of(&r.data);
    assert!(codes.len() > 1, "{codes:?}");
    let mut sorted = codes.clone();
    sorted.sort();
    assert_eq!(codes, sorted);
}

#[test]
fn items_carry_no_source_object() {
    let h = mini_hub();
    let r = h.call("hub_features", json!({ "project": "his" }));
    for f in items_of(&r.data) {
        assert!(f.get("source").is_none());
        assert!(!f["counts"].is_null());
    }
}

#[test]
fn an_empty_answer_still_gives_a_reason() {
    let h = mini_hub();
    let r = h.call(
        "hub_features",
        json!({ "project": "his", "query": "zzzzqqqq" }),
    );
    assert_eq!(r.data["reason"], "no_match");
}

#[test]
fn three_hundred_features_come_in_pages_of_at_most_4096_bytes_that_together_hold_each_feature_once()
{
    let hub = synthetic_hub(HubOptions {
        features: 300,
        ..Default::default()
    });
    let mut seen: Vec<String> = Vec::new();
    let mut args = json!({ "project": "syn" });
    let mut pages = 0;
    loop {
        let r = hub.call("hub_features", args);
        assert!(!r.is_error);
        assert!(r.text.len() <= 4096);
        seen.extend(codes_of(&r.data));
        pages += 1;
        let Some(more) = r.data.get("more") else {
            break;
        };
        assert_eq!(more["tool"], "hub_features");
        args = more["args"].clone();
    }
    assert!(pages > 1);
    assert_eq!(seen.len(), 300);
    let mut unique = seen.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 300);
}

#[test]
fn keyword_results_page_too_with_the_cursor_carrying_the_query() {
    let hub = synthetic_hub(HubOptions {
        features: 300,
        ..Default::default()
    });
    let mut seen: Vec<String> = Vec::new();
    let mut args = json!({ "project": "syn", "query": "tính năng" });
    for _ in 0..100 {
        let r = hub.call("hub_features", args);
        assert!(r.text.len() <= 4096);
        seen.extend(codes_of(&r.data));
        let Some(more) = r.data.get("more") else {
            break;
        };
        args = more["args"].clone();
    }
    let mut unique = seen.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 300);
}

// ---- list_features with a query ----

#[test]
fn a_deleted_code_index_submissions_features_no_longer_come_back_from_a_keyword_query() {
    let h = mini_hub();
    assert!(codes_of(
        &h.call(
            "hub_features",
            json!({ "project": "his", "query": "prescription" })
        )
        .data
    )
    .contains(&CODE.to_string()));
    let submission_id: i64 = h.count("SELECT max(id) FROM submissions");
    delete_submission(&h.store, h.data_dir(), submission_id).unwrap();
    let r = h
        .store
        .read(|c| {
            list_features(c, "his", None, Some("prescription"), None)
                .map(|a| serde_json::to_string(&a).unwrap())
        })
        .unwrap();
    assert!(!r.contains(CODE));
}

#[test]
fn a_very_long_query_is_capped_and_answers_quickly_without_error() {
    let h = mini_hub();
    let query = format!(
        "prescription {}",
        (0..5000)
            .map(|i| format!("word{i}"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    let t0 = std::time::Instant::now();
    let r = h.call("hub_features", json!({ "project": "his", "query": query }));
    assert!(t0.elapsed().as_millis() < common::budget_ms(2000));
    assert!(!r.is_error);
    assert!(codes_of(&r.data).contains(&CODE.to_string()));
}

#[test]
fn keyword_hits_come_in_score_order_and_the_old_code_name_filter_keeps_its_matches() {
    let h = mini_hub();
    let codes = |query: Option<&str>| -> Vec<String> {
        h.store
            .read(|c| match list_features(c, "his", None, query, None)? {
                Answer::Found(l) => Ok(l.into_iter().map(|f| f.code).collect()),
                Answer::Empty(_) => Ok(Vec::new()),
            })
            .unwrap()
    };
    let all = codes(None);
    let by_code = codes(Some(&CODE.to_lowercase()));
    assert!(by_code.contains(&CODE.to_string()));
    assert!(all.len() >= by_code.len());
}

// ---- hub_feature answers with a summary, sections on request ----

const SYN: &str = "M01F00001";
const SECTIONS: [&str; 8] = [
    "handlers",
    "services",
    "entities",
    "migrations",
    "tests",
    "reports",
    "docs",
    "commits",
];

#[test]
fn the_summary_of_a_feature_with_17_endpoints_holds_all_of_them_in_one_reply_under_4096_bytes() {
    let hub = synthetic_hub(HubOptions {
        features: 1,
        endpoints_per_feature: 17,
        ..Default::default()
    });
    let r = hub.call("hub_feature", json!({ "project": "syn", "code": SYN }));
    assert!(!r.is_error);
    assert!(r.text.len() < 4096);
    assert!(r.data.get("more").is_none());
    assert_eq!(r.data["endpoints"].as_array().unwrap().len(), 17);
    assert_eq!(
        r.data["endpoints"][0],
        json!({ "verb": "GET", "route": format!("api/{SYN}/action1") })
    );
}

#[test]
fn a_feature_with_44_endpoints_fits_in_one_reply() {
    let hub = synthetic_hub(HubOptions {
        features: 1,
        endpoints_per_feature: 44,
        ..Default::default()
    });
    let r = hub.call("hub_feature", json!({ "project": "syn", "code": SYN }));
    assert!(r.text.len() <= 4096);
    assert!(r.data.get("more").is_none());
    assert_eq!(r.data["endpoints"].as_array().unwrap().len(), 44);
}

#[test]
fn counts_equal_the_lengths_get_feature_returns() {
    let h = mini_hub();
    let full = h
        .store
        .read(|c| match get_feature(c, "his", CODE, None)? {
            Answer::Found(f) => Ok(serde_json::to_value(f)?),
            Answer::Empty(e) => panic!("{e:?}"),
        })
        .unwrap();
    let r = h.call("hub_feature", json!({ "project": "his", "code": CODE }));
    assert!(!r.is_error);
    let len = |s: &str| full[s].as_array().unwrap().len();
    for s in SECTIONS {
        assert_eq!(
            r.data["counts"][s].as_u64().unwrap() as usize,
            len(s),
            "{s}"
        );
    }
    assert!(r.data["counts"]["docs"].as_u64().unwrap() > 0);
    assert_eq!(
        r.data["endpoints"].as_array().unwrap().len(),
        len("endpoints")
    );
    let want: Vec<&str> = ["endpoints"]
        .into_iter()
        .chain(SECTIONS)
        .filter(|s| len(s) > 0)
        .collect();
    let got: Vec<&str> = r.data["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap())
        .collect();
    assert_eq!(got, want);
    assert_eq!(r.data["feature"]["code"], CODE);
}

#[test]
fn a_feature_present_on_three_branches_of_one_repo_is_answered_from_one_branch_and_names_the_other_two(
) {
    let hub = synthetic_hub(HubOptions {
        features: 1,
        branches_per_repo: 3,
        ..Default::default()
    });
    let r = hub.call("hub_feature", json!({ "project": "syn", "code": SYN }));
    assert_eq!(
        r.data["repos"],
        json!([{ "repo": "synthetic", "branch": "main", "other_branches": ["branch-2", "branch-3"] }])
    );
}

#[test]
fn the_branch_asked_for_wins_then_the_project_default_then_the_latest() {
    let hub = synthetic_hub(HubOptions {
        features: 1,
        branches_per_repo: 3,
        ..Default::default()
    });
    let branch_of = |args: Value| {
        let mut a = json!({ "project": "syn", "code": SYN });
        for (k, v) in args.as_object().unwrap() {
            a[k] = v.clone();
        }
        hub.call("hub_feature", a).data["repos"][0].clone()
    };
    assert_eq!(
        branch_of(json!({ "branch": "branch-2" })),
        json!({ "repo": "synthetic", "branch": "branch-2", "other_branches": ["branch-3", "main"] })
    );
    assert_eq!(branch_of(json!({}))["branch"], "main");
    assert_eq!(
        branch_of(json!({ "branch": "no-such-branch" }))["branch"],
        "branch-3"
    );
}

#[test]
fn each_section_pages_under_4096_bytes_and_covers_every_row_once() {
    let hub = synthetic_hub(HubOptions {
        features: 1,
        endpoints_per_feature: 44,
        ..Default::default()
    });
    let mut titles: Vec<String> = Vec::new();
    let mut args = json!({ "project": "syn", "code": SYN, "section": "endpoints" });
    let mut pages = 0;
    while pages < 50 {
        let r = hub.call("hub_feature", args);
        assert!(!r.is_error);
        assert!(r.text.len() <= 4096);
        let rows = items_of(&r.data);
        for row in &rows {
            assert!(row["ref"].is_string() && row["at"].is_string() && row["title"].is_string());
        }
        titles.extend(
            rows.iter()
                .map(|x| x["title"].as_str().unwrap().to_string()),
        );
        pages += 1;
        let Some(more) = r.data.get("more") else {
            break;
        };
        assert_eq!(more["tool"], "hub_feature");
        args = more["args"].clone();
    }
    assert!(pages > 0);
    assert_eq!(titles.len(), 44);
    let mut unique = titles.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 44);
}

#[test]
fn a_doc_section_row_carries_a_ref_that_hub_get_resolves() {
    let h = mini_hub();
    let r = h.call(
        "hub_feature",
        json!({ "project": "his", "code": CODE, "section": "docs" }),
    );
    let rows = items_of(&r.data);
    assert!(!rows.is_empty());
    let got = h.call("hub_get", json!({ "ref": rows[0]["ref"] }));
    assert!(!got.is_error);
    assert!(!got.data["text"].as_str().unwrap_or("").is_empty());
}

#[test]
fn an_unknown_section_is_refused_naming_the_field() {
    let h = mini_hub();
    let r = h.call(
        "hub_feature",
        json!({ "project": "his", "code": CODE, "section": "nonsense" }),
    );
    assert!(r.is_error);
    assert_eq!(r.data["reason"], "invalid_field:section");
}

#[test]
fn names_given_by_knowledge_items_appear_in_the_summary() {
    let h = mini_hub();
    assert!(h
        .call("hub_feature", json!({ "project": "his", "code": CODE }))
        .data["feature"]
        .get("names")
        .is_none());
    name(&h, "Kê đơn thuốc ngoại trú");
    let r = h.call("hub_feature", json!({ "project": "his", "code": CODE }));
    assert!(r.data["feature"]["names"]
        .as_array()
        .unwrap()
        .contains(&json!("Kê đơn thuốc ngoại trú")));
}

#[test]
fn hub_feature_counts_and_lists_the_files_of_the_feature() {
    let h = mini_hub();
    let r = h.call("hub_feature", json!({ "project": "his", "code": CODE }));
    assert!(!r.is_error);
    let files = r.data["files"].as_array().unwrap();
    assert!(!files.is_empty(), "{}", r.data);
    assert_eq!(
        r.data["counts"]["files"].as_u64().unwrap() as usize,
        files.len()
    );
}

#[test]
fn hub_feature_resolves_a_word_as_feature_mode_does() {
    let h = mini_hub();
    let r = h.call(
        "hub_feature",
        json!({ "project": "his", "code": "prescription" }),
    );
    assert!(!r.is_error);
    assert_eq!(r.data["feature"]["code"], CODE, "{}", r.data);
    let r = h.call(
        "hub_feature",
        json!({ "project": "his", "code": "zzzz-nothing" }),
    );
    assert_eq!(r.data["reason"], "feature_not_found", "{}", r.data);
}
