//! A repo without the his-server endpoint list: a feature counts and lists the routes whose handler is in its files.
mod common;

use common::{ingest, mini_ts, store_with_projects};
use ctxhub_store::queries::code::{get_feature, list_features};
use ctxhub_store::queries::common::Answer;

#[test]
fn a_typescript_feature_counts_and_lists_the_routes_of_its_files() {
    let idx = mini_ts();
    assert!(idx.endpoints.is_empty(), "a generic repo has no his-server endpoints");
    let routes = &idx.graph.as_ref().unwrap().routes;
    let orders = idx.features.iter().find(|f| f.code == "orders").expect("feature orders");
    let in_orders: Vec<_> = routes
        .iter()
        .filter(|r| orders.files.iter().any(|f| r.handler.starts_with(&format!("{f}#"))))
        .collect();
    assert!(!in_orders.is_empty(), "{routes:?}");

    let s = store_with_projects(&[(1, "p")]);
    ingest(&s, 1, &idx);
    let Answer::Found(rows) = s.read(|c| list_features(c, "p", None, None, None)).unwrap() else {
        panic!("no features")
    };
    let row = rows.iter().find(|r| r.code == "orders").unwrap();
    assert_eq!(row.counts.endpoints, in_orders.len() as i64, "{rows:?}");

    let Answer::Found(full) = s.read(|c| get_feature(c, "p", "orders", None)).unwrap() else {
        panic!("no feature orders")
    };
    let mut got: Vec<String> = full.endpoints.iter().map(|e| format!("{} {}", e.verb, e.route)).collect();
    let mut want: Vec<String> = in_orders.iter().map(|r| format!("{} {}", r.verb, r.path)).collect();
    got.sort();
    want.sort();
    want.dedup();
    got.dedup();
    assert_eq!(got, want);
}

#[test]
fn a_feature_asked_in_a_repo_that_does_not_have_it_names_the_repos_that_do() {
    use ctxhub_store::queries::feature_overview::{feature_view, FeatureViewResult};
    let idx = mini_ts();
    let s = store_with_projects(&[(1, "p")]);
    ingest(&s, 1, &idx);
    let mut other = idx.clone();
    other.repo = "other".into();
    other.features.retain(|f| f.code != "orders");
    ingest(&s, 1, &other);
    let r = s.read(|c| feature_view(c, "p", "orders", None, Some("other"))).unwrap();
    let FeatureViewResult::Empty(e) = r else { panic!("an empty answer") };
    assert_eq!(e.reason, "feature_not_in_repo");
    assert!(e.hint.unwrap_or_default().contains(&idx.repo));
    let r = s.read(|c| feature_view(c, "p", "orders", None, Some(&idx.repo))).unwrap();
    assert!(matches!(r, FeatureViewResult::View(_)));
}

#[test]
fn a_word_only_a_camel_case_file_name_carries_leads_to_its_feature() {
    use ctxhub_store::queries::feature_overview::{feature_view, FeatureViewResult};
    let mut idx = mini_ts();
    // a file whose name is the only place the word appears: no code, name, symbol or text holds `basketlogic` parts
    let orders = idx.features.iter_mut().find(|f| f.code == "orders").expect("feature orders");
    orders.files.push("src/orders/QuxzBasketLogic.ts".into());
    let s = store_with_projects(&[(1, "p")]);
    ingest(&s, 1, &idx);
    let r = s.read(|c| feature_view(c, "p", "quxz", None, None)).unwrap();
    let FeatureViewResult::View(v) = r else { panic!("feature view, got {r:?}") };
    assert_eq!(v.code, "orders");
}
