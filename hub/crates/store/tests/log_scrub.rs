//! Port of tests/server-log-scrub.test.ts (store level: the admin CLI wrapper belongs to the CLI task).
use ctxhub_store::toollog::{scrub_args_json, scrub_tool_log};
use ctxhub_store::Store;
use serde_json::json;

const SECRETS: [&str; 4] = [
    "SECRET-DOING",
    "SECRET-TEXT",
    "SECRET-SUMMARY",
    "SECRET-RAW",
];

fn sections() -> serde_json::Value {
    json!({ "doing": "SECRET-DOING", "next": "-" })
}

fn seeded() -> Store {
    let s = Store::open_memory().unwrap();
    let rows: Vec<(&str, String)> = vec![
        ("hub_note", json!({ "project": "his", "repo": "his-server", "sections": sections() }).to_string()),
        ("hub_submit", json!({ "kind": "session-note", "project": "his", "text": "SECRET-TEXT", "summary": "SECRET-SUMMARY" }).to_string()),
        ("hub_search", json!({ "query": "tìm kiếm", "project": "his" }).to_string()),
        ("hub_note", json!({ "project": "his", "sections": { "bytes": 5 }, "note": { "bytes": 7 } }).to_string()),
        ("hub_submit", "not json SECRET-RAW".to_string()),
    ];
    s.write(|c| {
        for (tool, args) in &rows {
            c.execute(
                "INSERT INTO tool_log(tool, args_json, result_count) VALUES (?1, ?2, 1)",
                [tool, args.as_str()],
            )?;
        }
        Ok(())
    })
    .unwrap();
    s
}

fn rows(s: &Store) -> Vec<(String, String)> {
    s.read(|c| {
        let mut st = c.prepare("SELECT tool, args_json FROM tool_log ORDER BY id")?;
        let v = st
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(v)
    })
    .unwrap()
}

fn parsed(s: &str) -> serde_json::Value {
    serde_json::from_str(s).unwrap()
}

#[test]
fn log_scrub_replaces_raw_argument_text_in_old_rows_with_sizes_and_leaves_current_rows_untouched() {
    let s = seeded();
    let before = rows(&s);
    scrub_tool_log(&s, false).unwrap();
    let after = rows(&s);
    assert_eq!(
        parsed(&after[0].1),
        json!({ "project": "his", "repo": "his-server", "sections": { "bytes": sections().to_string().len() } })
    );
    assert_eq!(
        parsed(&after[1].1),
        json!({ "kind": "session-note", "project": "his", "text": { "bytes": 11 }, "summary": { "bytes": 14 } })
    );
    assert_eq!(
        after[2],
        (
            before[2].0.clone(),
            r#"{"query":{"bytes":11},"project":"his"}"#.to_string()
        )
    );
    assert_eq!(after[3], before[3]);
    assert_eq!(
        parsed(&after[4].1),
        json!({ "bytes": "not json SECRET-RAW".len() })
    );
    assert_eq!(
        after.iter().map(|a| &a.0).collect::<Vec<_>>(),
        before.iter().map(|b| &b.0).collect::<Vec<_>>()
    );
    let all = format!("{after:?}");
    for secret in SECRETS {
        assert!(!all.contains(secret), "{secret} still in the log");
    }
}

#[test]
fn log_scrub_dry_run_reports_and_changes_nothing() {
    let s = seeded();
    let before = rows(&s);
    let r = scrub_tool_log(&s, true).unwrap();
    assert_eq!((r.examined, r.rewritten), (5, 4));
    assert_eq!(rows(&s), before);
}

#[test]
fn a_second_scrub_rewrites_nothing() {
    let s = seeded();
    scrub_tool_log(&s, false).unwrap();
    let once = rows(&s);
    let second = scrub_tool_log(&s, false).unwrap();
    assert_eq!(second.rewritten, 0);
    assert_eq!(rows(&s), once);
}

#[test]
fn the_scrub_output_contains_no_argument_text() {
    let s = seeded();
    for dry in [false, true, false] {
        let out = format!("{:?}", scrub_tool_log(&s, dry).unwrap());
        for secret in SECRETS {
            assert!(!out.contains(secret));
        }
        assert!(!out.contains("tìm kiếm"));
    }
    assert!(scrub_args_json(r#"{"project":"his"}"#).is_none());
}
