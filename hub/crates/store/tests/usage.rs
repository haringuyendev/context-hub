//! Port of tests/server-usage.test.ts for the store: sizes before paging, the stats over the window, the table shape. The cases that go
//! through the MCP tools (each read tool call records its bytes; a write mode records nothing; a failing write never fails the call;
//! no query text in the table after real calls) belong to the server crate (Task 15). The stats and the failing write are also in
//! usage_submissions.rs; here the TS data and names.
use ctxhub_store::reply::{bytes_of, decode_cursor, Call};
use ctxhub_store::usage::{
    page_items_sourced, record_usage, source_bytes_of, usage_stats, UsageRecord,
};
use ctxhub_store::Store;
use serde_json::{json, Value};

fn hub() -> (Store, i64) {
    let s = Store::open_memory().unwrap();
    s.write(|c| Ok(c.execute_batch("INSERT INTO projects(slug, name, default_branch) VALUES ('p', 'P', 'main'); INSERT INTO users(id, name, role, token_hash) VALUES (1, 'hai', 'dev', 'h1')")?)).unwrap();
    (s, 1)
}

fn big(n: usize, width: usize) -> Vec<Value> {
    (0..n)
        .map(|i| json!({ "i": i, "text": "x".repeat(width) }))
        .collect()
}

#[test]
fn source_bytes_are_the_size_before_paging() {
    let items = big(200, 60);
    let page = page_items_sourced(&items, &Call::new("t", json!({})), 0, 4096);
    assert_eq!(
        source_bytes_of(&page),
        Some(bytes_of(&Value::Array(items.clone())))
    );
    assert!(page.reply.get("items").is_some()); // the reply itself was paged
}

#[test]
fn a_reply_that_fits_whole_carries_its_own_size_as_the_source() {
    let items = big(3, 10);
    let page = page_items_sourced(&items, &Call::new("t", json!({})), 0, 4096);
    assert!(page.reply.is_array());
    assert_eq!(source_bytes_of(&page), Some(bytes_of(&Value::Array(items))));
}

#[test]
fn stats_reports_calls_saved_ratio_and_reuse_over_the_window() {
    let (s, user) = hub();
    s.write(|c| {
        Ok(c.execute(
            "INSERT INTO users(id, name, role, token_hash) VALUES (2, 'an', 'ba', 'h')",
            [],
        )
        .map(|_| ())?)
    })
    .unwrap();
    let rec = |served: i64, source: i64, tool: &str, user: i64| {
        record_usage(
            &s,
            &UsageRecord {
                user,
                session: None,
                tool,
                mode: Some("find"),
                served,
                source,
            },
        )
    };
    rec(100, 400, "hub", user);
    rec(100, 600, "hub", user);
    rec(300, 300, "hub_get", user);
    rec(50, 50, "hub", 2);
    s.write(|c| Ok(c.execute("INSERT INTO usage(at, user_id, tool, served_bytes, source_bytes) VALUES ('2000-01-01T00:00:00.000Z', ?1, 'hub', 9999, 9999)", [user]).map(|_| ())?)).unwrap();
    let st = usage_stats(&s, 30.0).unwrap();
    assert_eq!((st.calls, st.served, st.source), (4, 550, 1350));
    assert!((st.saved_ratio - (1.0 - 550.0 / 1350.0)).abs() < 1e-5);
    assert_eq!(
        serde_json::to_value(&st.by_tool).unwrap(),
        json!({ "hub": 3, "hub_get": 1 })
    );
    assert_eq!(st.reuse, 2); // the first user came back twice on the same day; the second did not
    assert_eq!(usage_stats(&s, 36500.0).unwrap().calls, 5);
}

#[test]
fn reading_every_page_of_a_paged_answer_saves_nothing() {
    let (s, user) = hub();
    let items = big(120, 200);
    let call = Call::new("t", json!({}));
    let (mut cursor, mut pages): (Option<String>, usize) = (None, 0);
    loop {
        let start = decode_cursor("t", cursor.as_deref()).unwrap();
        let page = page_items_sourced(&items, &call, start, 4096);
        let served = bytes_of(&page.reply) as i64;
        record_usage(
            &s,
            &UsageRecord {
                user,
                session: None,
                tool: "t",
                mode: None,
                served,
                source: source_bytes_of(&page).map_or(served, |b| b as i64),
            },
        );
        pages += 1;
        match page.reply.get("more") {
            Some(m) => cursor = m["args"]["cursor"].as_str().map(str::to_string),
            None => break,
        }
    }
    assert!(pages > 5, "{pages}");
    assert!(usage_stats(&s, 30.0).unwrap().saved_ratio.abs() < 0.1);
}

#[test]
fn stats_on_an_empty_table_is_zeros() {
    let (s, _) = hub();
    let st = usage_stats(&s, 30.0).unwrap();
    assert_eq!((st.calls, st.served, st.source, st.reuse), (0, 0, 0, 0));
    assert_eq!(st.saved_ratio, 0.0);
    assert!(st.by_tool.is_empty());
}

#[test]
fn the_usage_table_holds_no_query_or_answer_text() {
    let (s, _) = hub();
    let cols: Vec<String> = s
        .read(|c| {
            let mut q = c.prepare("SELECT name FROM pragma_table_info('usage')")?;
            let v = q
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(v)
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
}

#[test]
fn an_existing_database_without_the_table_opens_and_gets_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.sqlite");
    let old = Store::open(&path).unwrap();
    old.write(|c| Ok(c.execute_batch("DROP TABLE usage")?))
        .unwrap();
    drop(old);
    let again = Store::open(&path).unwrap();
    let n: i64 = again
        .read(|c| Ok(c.query_row("SELECT count(*) FROM usage", [], |r| r.get(0))?))
        .unwrap();
    assert_eq!(n, 0);
}
