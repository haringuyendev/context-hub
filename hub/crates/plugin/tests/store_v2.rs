//! Port of tests/plugin-store-v2.test.ts
//! The JS Date/URL round trip and the undefined/cyclic assertions of the bad-names case run through the script SDK of Task 24 (hub.save in a
//! hub_exec script), where a JS value turns into its JSON form. "Hook-path openers" checks that the hook-side files do not mention retention
//! and (Task 25) that local_tools.rs, the bridge's store, opts in.
mod common;

use ctxhub_plugin::output_store::{OutputKind, Purge, Put, Store};
use ctxhub_plugin::script_run::{run, Language, ScriptOpts};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The one case that opens the default store location sets CTXHUB_CONFIG_DIR under this lock.
static ENV: Mutex<()> = Mutex::new(());

struct Env {
    base: tempfile::TempDir,
}

fn env() -> Env {
    Env {
        base: tempfile::Builder::new()
            .prefix("ctxhub-store2-")
            .tempdir()
            .unwrap(),
    }
}

impl Env {
    fn dir(&self) -> PathBuf {
        self.base.path().join("sandbox")
    }
    fn open(&self) -> Store {
        Store::open(&self.dir()).unwrap()
    }
    fn sub(&self, name: &str) -> PathBuf {
        self.base.path().join(name)
    }
}

const DAY: i64 = 86_400_000;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn raw(dir: &Path) -> Connection {
    Connection::open(dir.join("outputs.db")).unwrap()
}

fn count(dir: &Path, table: &str) -> i64 {
    raw(dir)
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn hits(s: &Store, q: &str) -> usize {
    s.search(q, &Default::default()).unwrap().hits.len()
}

fn kinds(s: &Store) -> std::collections::BTreeMap<String, i64> {
    s.stats().unwrap().by_kind
}

fn kind_map(pairs: &[(&str, i64)]) -> std::collections::BTreeMap<String, i64> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

#[test]
fn a_0_3_0_store_without_kind_opens_upgrades_and_old_rows_stay_searchable() {
    let e = env();
    let dir = e.sub("old");
    std::fs::create_dir_all(&dir).unwrap();
    {
        let db = raw(&dir);
        db.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))
            .unwrap();
        for sql in [
            "CREATE TABLE IF NOT EXISTS outputs(id TEXT PRIMARY KEY, session TEXT NOT NULL, label TEXT NOT NULL, bytes INTEGER NOT NULL, created_at INTEGER NOT NULL)",
            "CREATE TABLE IF NOT EXISTS chunks(output_id TEXT NOT NULL, seq INTEGER NOT NULL, text TEXT NOT NULL, PRIMARY KEY(output_id, seq))",
            "CREATE INDEX IF NOT EXISTS outputs_created ON outputs(created_at)",
            "CREATE VIRTUAL TABLE IF NOT EXISTS chunks_words USING fts5(text, tokenize='porter unicode61')",
            "CREATE VIRTUAL TABLE IF NOT EXISTS chunks_frag USING fts5(text, tokenize='trigram')",
        ] {
            db.execute(sql, []).unwrap();
        }
        db.execute("INSERT INTO outputs(id, session, label, bytes, created_at) VALUES ('old1','s','legacy label',6,?)", [now_ms()]).unwrap();
        db.execute(
            "INSERT INTO chunks(output_id, seq, text) VALUES ('old1',0,'legacy')",
            [],
        )
        .unwrap();
        let rid = db.last_insert_rowid();
        db.execute(
            "INSERT INTO chunks_words(rowid, text) VALUES (?, 'legacy')",
            [rid],
        )
        .unwrap();
        db.execute(
            "INSERT INTO chunks_frag(rowid, text) VALUES (?, 'legacy')",
            [rid],
        )
        .unwrap();
    }
    let mut s = Store::open(&dir).unwrap();
    assert_eq!(hits(&s, "legacy"), 1);
    assert_eq!(kinds(&s), kind_map(&[("exec", 1)]));
    // reopening an upgraded store is fine
    s.close();
    assert_eq!(hits(&Store::open(&dir).unwrap(), "legacy"), 1);
}

#[test]
fn re_indexing_the_same_label_and_kind_replaces_the_old_entry() {
    let e = env();
    let s = e.open();
    s.put(&Put::new("a", "doc", "one").kind(OutputKind::File))
        .unwrap();
    s.put(&Put::new("a", "doc", "two").kind(OutputKind::File))
        .unwrap();
    assert_eq!(hits(&s, "one"), 0);
    assert_eq!(hits(&s, "two"), 1);
    s.put(&Put::new("a", "doc", "three").kind(OutputKind::Url))
        .unwrap();
    assert_eq!(s.stats().unwrap().outputs, 2);
}

#[test]
fn exec_outputs_with_the_same_label_are_kept_side_by_side() {
    let e = env();
    let s = e.open();
    s.put(&Put::new("a", "bun test", "x1")).unwrap();
    s.put(&Put::new("a", "bun test", "x2")).unwrap();
    assert_eq!(s.stats().unwrap().outputs, 2);
    assert_eq!(kinds(&s), kind_map(&[("exec", 2)]));
}

#[test]
fn find_over_several_ids() {
    let e = env();
    let s = e.open();
    let a = s.put(&Put::new("a", "A", "needle in a")).unwrap().id;
    let b = s.put(&Put::new("a", "B", "needle in b")).unwrap().id;
    let c = s.put(&Put::new("a", "C", "needle in c")).unwrap().id;
    let found = s
        .search(
            "needle",
            &ctxhub_plugin::output_store::FindOpts {
                ids: Some(vec![a.clone(), b.clone()]),
                ..Default::default()
            },
        )
        .unwrap()
        .hits;
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|h| [&a, &b].contains(&&h.id) && h.id != c));
    assert_eq!(
        s.search(
            "needle",
            &ctxhub_plugin::output_store::FindOpts {
                ids: Some(vec![]),
                ..Default::default()
            }
        )
        .unwrap()
        .hits
        .len(),
        0
    );
}

#[test]
fn find_limit_caps_the_number_of_candidates() {
    let e = env();
    let s = e.open();
    for i in 0..5 {
        s.put(&Put::new("a", &format!("L{i}"), "needle")).unwrap();
    }
    let r = s
        .search(
            "needle",
            &ctxhub_plugin::output_store::FindOpts {
                limit: Some(2),
                max_bytes: Some(100_000),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(r.hits.len(), 2);
    assert!(r.next.is_some());
}

#[test]
fn usage_local_survives_purge_and_is_cut_after_30_days() {
    let e = env();
    let s = e.open();
    s.record_usage("a", "hub_exec", 10, 100).unwrap();
    s.put(&Put::new("a", "x", "y")).unwrap();
    s.purge(Purge::All).unwrap();
    let rows = s.usage_since(0, None).unwrap();
    assert_eq!(rows[0].calls, 1);
    assert_eq!(rows[0].served, 10);
    assert_eq!(rows[0].source, 100);
    assert!(s.usage_since(0, Some("other")).unwrap().is_empty());
    s.cleanup(now_ms() + 31 * DAY, None).unwrap();
    assert!(s.usage_since(0, None).unwrap().is_empty());
}

#[test]
fn current_session_per_repo() {
    let e = env();
    let s = e.open();
    s.set_current_session("/r", "s1").unwrap();
    s.set_current_session("/r", "s2").unwrap();
    assert_eq!(s.current_session("/r").unwrap().as_deref(), Some("s2"));
    assert_eq!(s.current_session("/x").unwrap(), None);
}

#[test]
fn purge_by_session_by_label_all() {
    let e = env();
    let s = e.open();
    s.put(&Put::new("a", "one", "1")).unwrap();
    s.put(&Put::new("a", "two", "2")).unwrap();
    s.put(&Put::new("b", "L", "3")).unwrap();
    s.put(&Put::new("c", "keep", "4")).unwrap();
    assert_eq!(s.purge(Purge::Session("a".into())).unwrap(), 2);
    assert_eq!(s.purge(Purge::Label("L".into())).unwrap(), 1);
    assert_eq!(s.stats().unwrap().outputs, 1);
    assert_eq!(s.purge(Purge::All).unwrap(), 1);
    let st = s.stats().unwrap();
    assert_eq!((st.outputs, st.bytes, st.by_kind), (0, 0, kind_map(&[])));
}

#[test]
fn named_results_save_load_list_overwrite() {
    let e = env();
    let s = e.open();
    let v = json!([{"a": 1}, {"a": 2}]);
    assert_eq!(
        s.save("/p", "endpoints", &v).unwrap().bytes,
        v.to_string().len()
    );
    assert_eq!(s.load("/p", "endpoints").unwrap(), Some(v));
    assert_eq!(s.load("/p", "missing").unwrap(), None);
    s.save("/p", "endpoints", &json!({"n": 3})).unwrap();
    s.save("/p", "other.v-2_x", &json!("text")).unwrap();
    assert_eq!(s.load("/p", "endpoints").unwrap(), Some(json!({"n": 3})));
    let mut names: Vec<String> = s.list("/p").unwrap().into_iter().map(|r| r.name).collect();
    names.sort();
    assert_eq!(names, ["endpoints", "other.v-2_x"]);
}

#[test]
fn named_results_bad_names_over_1_mb_and_unserialisable_values_throw() {
    let e = env();
    let s = e.open();
    for bad in ["", "a b", "a/b", &"x".repeat(81), "tên"] {
        let err = s.save("/p", bad, &json!(1)).unwrap_err().to_string();
        assert!(err.contains("tên"), "{bad}: {err}");
    }
    s.save("/p", &"x".repeat(80), &json!(1)).unwrap();
    let err = s
        .save("/p", "big", &Value::String("x".repeat(1_048_576)))
        .unwrap_err()
        .to_string();
    assert!(err.contains("1 MB"), "{err}");
    // undefined and a cyclic value only exist on the JS side: the script SDK refuses them before anything reaches the store
    let out = sdk_run(
        &e,
        r#"const cyc = {}; cyc.self = cyc;
for (const v of [undefined, cyc]) { try { await hub.save("bad", v); console.log("no throw"); } catch (err) { console.log(err.message); } }"#,
    );
    assert_eq!(out.matches("JSON").count(), 2, "{out}");
    assert!(!out.contains("no throw"));
    let names: Vec<String> = s.list("/p").unwrap().into_iter().map(|r| r.name).collect();
    assert_eq!(names, ["x".repeat(80)]);
}

const AWS: &str = "AKIAABCDEFGHIJKLMNOP";

#[test]
fn named_results_secrets_are_masked_on_disk_and_on_load_projects_are_separate() {
    let e = env();
    let s = e.open();
    s.save("/p1", "cfg", &json!({"aws": AWS, "note": "ok"}))
        .unwrap();
    let loaded = s.load("/p1", "cfg").unwrap().unwrap();
    assert!(!loaded.to_string().contains(AWS));
    assert_eq!(loaded, json!({"aws": "[REDACTED:aws_key]", "note": "ok"}));
    assert_eq!(s.load("/p2", "cfg").unwrap(), None);
    assert!(s.list("/p2").unwrap().is_empty());
    let stored: String = raw(&e.dir())
        .query_row("SELECT value FROM named", [], |r| r.get(0))
        .unwrap();
    assert!(!stored.contains(AWS));
}

#[test]
fn named_results_cleanup_drops_entries_after_7_days_only() {
    let e = env();
    let s = e.open();
    s.save("/p", "old", &json!(1)).unwrap();
    s.cleanup(now_ms() + 6 * DAY, None).unwrap();
    assert_eq!(s.load("/p", "old").unwrap(), Some(json!(1)));
    s.cleanup(now_ms() + 8 * DAY, None).unwrap();
    assert_eq!(s.load("/p", "old").unwrap(), None);
    assert!(s.list("/p").unwrap().is_empty());
}

#[test]
fn named_table_is_added_to_an_older_store() {
    let e = env();
    let dir = e.sub("old-sandbox");
    std::fs::create_dir_all(&dir).unwrap();
    raw(&dir).execute("CREATE TABLE outputs(id TEXT PRIMARY KEY, session TEXT NOT NULL, label TEXT NOT NULL, bytes INTEGER NOT NULL, created_at INTEGER NOT NULL)", []).unwrap();
    let s = Store::open(&dir).unwrap();
    s.save("/p", "a", &json!(1)).unwrap();
    assert_eq!(s.load("/p", "a").unwrap(), Some(json!(1)));
}

#[test]
fn named_results_a_secret_blanks_only_its_own_value_structure_and_other_values_stay() {
    let e = env();
    let s = e.open();
    s.save("/p", "pw", &json!({"password": "hunter2hunter2", "n": 1}))
        .unwrap();
    assert_eq!(
        s.load("/p", "pw").unwrap(),
        Some(json!({"password": "[REDACTED:password_assign]", "n": 1}))
    );
    s.save("/p", "arr", &json!([{"id": 1, "k": AWS}, {"id": 2, "k": "fine"}, {"id": 3, "nested": {"list": [AWS, "x"]}}])).unwrap();
    assert_eq!(
        s.load("/p", "arr").unwrap(),
        Some(
            json!([{"id": 1, "k": "[REDACTED:aws_key]"}, {"id": 2, "k": "fine"}, {"id": 3, "nested": {"list": ["[REDACTED:aws_key]", "x"]}}])
        )
    );
    s.save("/p", "bare", &json!(AWS)).unwrap();
    assert_eq!(
        s.load("/p", "bare").unwrap(),
        Some(json!("[REDACTED:aws_key]"))
    );
    assert_eq!(s.save("/p", "sz", &json!([1, 2])).unwrap().bytes, 5);
}

#[test]
fn named_results_an_unparseable_stored_value_is_reported_as_corrupt() {
    let e = env();
    let s = e.open();
    s.save("/p", "x", &json!(1)).unwrap();
    raw(&e.dir())
        .execute("UPDATE named SET value='{oops'", [])
        .unwrap();
    let err = s.load("/p", "x").unwrap_err().to_string();
    assert!(err.contains("bị hỏng"), "{err}");
}

#[test]
fn named_results_secrets_inside_string_values_are_masked_after_json_decoding_a1() {
    let e = env();
    let s = e.open();
    let a = "API_KEY=\"sk_live_abcdefghijklmnop\"";
    let b = "<add password=\"hunter2hunter2\" />";
    let c = "token=\"abcdefghijklmnopqrstu\"";
    s.save("/p", "conf", &json!({"a": a, "b": b, "c": c, "multi": format!("line one\n{a}\nline three"), "ok": "plain"})).unwrap();
    let v = s.load("/p", "conf").unwrap().unwrap();
    assert_eq!(v["ok"], "plain");
    let all = v.to_string();
    let multi: Vec<&str> = v["multi"].as_str().unwrap().split('\n').collect();
    for secret in [
        "sk_live_abcdefghijklmnop",
        "hunter2hunter2",
        "abcdefghijklmnopqrstu",
    ] {
        assert!(!all.contains(secret), "{secret}");
    }
    assert_eq!(multi[0], "line one");
    assert_eq!(multi[2], "line three");
    assert!(v["multi"].as_str().unwrap().contains("[REDACTED:"));
    let stored: String = raw(&e.dir())
        .query_row("SELECT value FROM named", [], |r| r.get(0))
        .unwrap();
    for secret in [
        "sk_live_abcdefghijklmnop",
        "hunter2hunter2",
        "abcdefghijklmnopqrstu",
    ] {
        assert!(!stored.contains(secret), "{secret}");
    }
}

#[test]
fn named_results_a_secret_looking_key_with_an_object_value_is_renamed_not_thrown_a1() {
    let e = env();
    let s = e.open();
    let mut m = serde_json::Map::new();
    m.insert(AWS.to_string(), json!({"x": 1}));
    m.insert("other".into(), json!(2));
    m.insert("bool".into(), json!(true));
    s.save("/p", "k", &Value::Object(m)).unwrap();
    let v = s.load("/p", "k").unwrap().unwrap();
    assert!(!v.to_string().contains(AWS));
    assert!(v
        .as_object()
        .unwrap()
        .values()
        .any(|x| *x == json!({"x": 1})));
    assert_eq!(v["other"], 2);
}

#[test]
fn named_results_expire_after_7_days_on_load_and_list_without_cleanup_a3() {
    let e = env();
    let s = e.open();
    s.save("/p", "stale", &json!(1)).unwrap();
    s.save("/p", "fresh", &json!(2)).unwrap();
    raw(&e.dir())
        .execute(
            "UPDATE named SET updated_at=? WHERE name='stale'",
            [now_ms() - 8 * DAY],
        )
        .unwrap();
    assert_eq!(s.load("/p", "stale").unwrap(), None);
    let n: i64 = raw(&e.dir())
        .query_row("SELECT COUNT(*) FROM named WHERE name='stale'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(n, 0);
    s.save("/p", "stale2", &json!(3)).unwrap();
    raw(&e.dir())
        .execute(
            "UPDATE named SET updated_at=? WHERE name='stale2'",
            [now_ms() - 8 * DAY],
        )
        .unwrap();
    let names: Vec<String> = s.list("/p").unwrap().into_iter().map(|r| r.name).collect();
    assert_eq!(names, ["fresh"]);
}

#[test]
fn purge_all_removes_named_results_purge_by_session_or_label_keeps_them_a3() {
    let e = env();
    let s = e.open();
    s.save("/p", "keep", &json!(1)).unwrap();
    s.put(&Put::new("s1", "l1", "hello")).unwrap();
    s.purge(Purge::Session("s1".into())).unwrap();
    s.purge(Purge::Label("zzz".into())).unwrap();
    assert_eq!(s.load("/p", "keep").unwrap(), Some(json!(1)));
    s.purge(Purge::All).unwrap();
    assert_eq!(s.load("/p", "keep").unwrap(), None);
    assert!(s.list("/p").unwrap().is_empty());
}

fn seed_old(dir: &Path, n: usize) {
    let s = Store::open(dir).unwrap();
    for i in 0..n {
        s.put(&Put::new(
            "s",
            &format!("old-{i}"),
            &format!("old text {i}"),
        ))
        .unwrap();
    }
    s.save("/p", "oldnamed", &json!(1)).unwrap();
    let db = raw(dir);
    db.execute("UPDATE outputs SET created_at=?", [now_ms() - 9 * DAY])
        .unwrap();
    db.execute("UPDATE named SET updated_at=?", [now_ms() - 9 * DAY])
        .unwrap();
}

#[test]
fn opening_a_store_runs_cleanup_once_old_outputs_and_named_rows_go_a3() {
    let e = env();
    let dir = e.sub("fresh-open");
    seed_old(&dir, 1);
    // the run-once guard is per process and file: a copy of the file in a new folder is a store this process has not swept
    let dir2 = e.sub("fresh-open2");
    std::fs::create_dir_all(&dir2).unwrap();
    std::fs::copy(dir.join("outputs.db"), dir2.join("outputs.db")).unwrap();
    let s = Store::open_with_retention(&dir2).unwrap();
    assert_eq!(s.stats().unwrap().outputs, 0);
    assert_eq!(count(&dir2, "named"), 0);
}

#[test]
fn retention_is_off_by_default_a_plain_open_leaves_expired_rows_round_2() {
    let e = env();
    let dir = e.sub("noret");
    seed_old(&dir, 3);
    let mut s = Store::open(&dir).unwrap();
    s.close();
    assert_eq!(count(&dir, "outputs"), 3);
    assert_eq!(count(&dir, "named"), 1);
}

#[test]
fn hook_path_openers_call_open_store_without_retention_only_the_bridge_store_opts_in_round_2() {
    let src = |p: &str| {
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(p)).unwrap()
    };
    for p in ["session_track.rs", "events/sandbox.rs", "sdk_server.rs"] {
        assert!(!src(p).contains("retention"), "{p}");
    }
    // local-tools.ts: the bridge's store is the one that opts in
    assert!(src("local_tools.rs").contains("Store::open_with_retention("));
    // the default store location (what hooks open) keeps expired rows
    let e = env();
    let def = e.base.path().join("cfg").join("sandbox");
    seed_old(&def, 3);
    let _lock = ENV.lock().unwrap_or_else(|x| x.into_inner());
    let saved = std::env::var_os("CTXHUB_CONFIG_DIR");
    std::env::set_var("CTXHUB_CONFIG_DIR", e.base.path().join("cfg"));
    let mut st = Store::open_default().unwrap();
    match saved {
        Some(v) => std::env::set_var("CTXHUB_CONFIG_DIR", v),
        None => std::env::remove_var("CTXHUB_CONFIG_DIR"),
    }
    st.close();
    assert_eq!(count(&def, "outputs"), 3);
}

#[test]
fn retention_true_removes_expired_rows_in_bounded_batches_round_2() {
    let e = env();
    let dir = e.sub("ret");
    seed_old(&dir, 45);
    // an interruption after one batch keeps that batch's deletions
    let mut s0 = Store::open(&dir).unwrap();
    let r1 = s0.cleanup(now_ms(), Some(1)).unwrap();
    s0.close();
    assert_eq!(r1, 20);
    assert_eq!(count(&dir, "outputs"), 25);
    let mut s = Store::open_with_retention(&dir).unwrap();
    s.close();
    assert_eq!(count(&dir, "outputs"), 0);
    assert_eq!(count(&dir, "chunks"), 0);
    assert_eq!(count(&dir, "named"), 0);
}

/// Runs a javascript script with the SDK on a temp config dir (the default store location is `<cfg>/sandbox`); the output.
fn sdk_run(e: &Env, code: &str) -> String {
    let _lock = ENV.lock().unwrap_or_else(|x| x.into_inner());
    let saved = std::env::var_os("CTXHUB_CONFIG_DIR");
    let (cfg, work) = (e.sub("cfg"), e.sub("work"));
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    std::env::set_var("CTXHUB_CONFIG_DIR", &cfg);
    let mut o = ScriptOpts::new(Language::Javascript, code, &work, 60_000, &work);
    o.tmp_dir = Some(e.sub("tmp"));
    let out = run(o);
    match saved {
        Some(v) => std::env::set_var("CTXHUB_CONFIG_DIR", v),
        None => std::env::remove_var("CTXHUB_CONFIG_DIR"),
    }
    out.unwrap().stdout
}

#[test]
fn a_date_and_a_url_round_trip_as_their_json_strings_round_2() {
    let e = env();
    let out = sdk_run(
        &e,
        r#"const d = new Date("2026-01-02T03:04:05.000Z"); console.log((await hub.save("d", { d, u: new URL("https://example.com/a") })).bytes)"#,
    );
    assert!(out.trim().parse::<u32>().is_ok(), "{out}");
    let s = Store::open(&e.sub("cfg").join("sandbox")).unwrap();
    assert_eq!(
        s.load(e.sub("work").to_str().unwrap(), "d")
            .unwrap()
            .unwrap(),
        json!({"d": "2026-01-02T03:04:05.000Z", "u": "https://example.com/a"})
    );
}

#[test]
fn a_secret_looking_ancestor_key_masks_deeper_leaves_round_2() {
    let e = env();
    let s = e.open();
    s.save("/p", "deep", &json!({"password": {"inner": "hunter2hunter2"}, "api_key": {"a": {"b": "sk_live_abcdefghijklmnop"}}, "list": ["fine"]})).unwrap();
    let out = s.load("/p", "deep").unwrap().unwrap().to_string();
    assert!(!out.contains("hunter2hunter2"));
    assert!(!out.contains("sk_live_abcdefghijklmnop"));
    assert!(out.contains("fine"));
}
