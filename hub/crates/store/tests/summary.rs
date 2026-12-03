//! Precomputed summaries (store::summary), written by every ingest.
mod common;

use common::{count, ingest, make_index, mini_his, store_with_projects, strings};
use ctxhub_core::format::{Endpoint, Loc};
use ctxhub_store::summary::{get, recompute};
use serde_json::Value;

fn rsk(s: &ctxhub_store::Store) -> String {
    strings(s, "SELECT DISTINCT rsk FROM node").remove(0)
}

fn strs(v: &Value, key: &str) -> Vec<String> {
    v[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn summary_lists_feature_routes() {
    let s = store_with_projects(&[(1, "his")]);
    let idx = mini_his();
    // the first endpoint whose file is in a feature (a lone controller joins none)
    let code = idx
        .endpoints
        .iter()
        .find(|e| !e.feature.is_empty())
        .expect("an endpoint in a feature")
        .feature
        .clone();
    ingest(&s, 1, &idx);
    let body = get(&s, &rsk(&s), "feature", &code)
        .unwrap()
        .expect("summary of the feature");
    assert!(!strs(&body, "routes").is_empty(), "{body}");
    assert!(body["size"].as_u64().unwrap() > 0);
    assert!(
        body["top_symbols"].is_array()
            && body["entities"].is_array()
            && body["docs"].is_array()
            && body["notes"].is_array()
    );
    assert!(get(&s, &rsk(&s), "feature", "NO_SUCH").unwrap().is_none());
}

#[test]
fn ingest_recomputes_summary() {
    let s = store_with_projects(&[(1, "his")]);
    let first = make_index("a1");
    ingest(&s, 1, &first);
    let r = rsk(&s);
    let before = get(&s, &r, "feature", "KB01").unwrap().unwrap();
    assert_eq!(strs(&before, "routes"), ["GET /api/a1"]);
    assert_eq!(strs(&before, "docs"), ["docs/kham.md"]);
    let mut second = make_index("a1");
    second.commit = "b1".into();
    second.ancestors = vec!["a1".into()];
    second.endpoints.push(Endpoint {
        verb: "POST".into(),
        route: "/api/new".into(),
        controller: "KhamController".into(),
        method: "Post".into(),
        sends: None,
        feature: "KB01".into(),
        loc: Loc {
            file: "a.cs".into(),
            line: 9,
            end_line: None,
        },
    });
    ingest(&s, 1, &second);
    let after = get(&s, &r, "feature", "KB01").unwrap().unwrap();
    assert_eq!(strs(&after, "routes"), ["GET /api/a1", "POST /api/new"]);
}

#[test]
fn recompute_keeps_discovery_summary_and_drops_stale_scopes() {
    let s = store_with_projects(&[(1, "his")]);
    ingest(&s, 1, &make_index("a1"));
    let r = rsk(&s);
    s.write(|c| {
        c.execute("INSERT INTO summary(rsk, scope_kind, scope_key, body) VALUES (?1, 'discovery', 'meta', '{\"producer\":\"x\"}')", [&r])?;
        c.execute("INSERT INTO summary(rsk, scope_kind, scope_key, body) VALUES (?1, 'feature', 'GONE', '{}')", [&r])?;
        Ok(())
    })
    .unwrap();
    recompute(&s, &r).unwrap();
    assert_eq!(
        get(&s, &r, "discovery", "meta").unwrap().unwrap()["producer"],
        "x"
    );
    assert!(get(&s, &r, "feature", "GONE").unwrap().is_none());
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM summary WHERE scope_kind = 'feature'"
        ),
        1
    );
}

#[test]
fn community_summary_exists_for_each_code_community() {
    let s = store_with_projects(&[(1, "his")]);
    ingest(&s, 1, &mini_his());
    let r = rsk(&s);
    let n = count(&s, "SELECT count(*) FROM node WHERE kind = 'community'");
    assert!(n > 0);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM summary WHERE scope_kind = 'community'"
        ),
        n
    );
    let id = strings(
        &s,
        "SELECT key FROM node WHERE kind = 'community' ORDER BY id",
    )
    .remove(0);
    let body = get(&s, &r, "community", &id).unwrap().unwrap();
    assert!(body["size"].as_u64().unwrap() >= 2);
}
