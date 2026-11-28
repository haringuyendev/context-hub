//! Port of tests/plugin-sandbox-store.test.ts
//! The case about a masker that cannot load is ignored: the secret masker is part of ctxhub-core here, linked in, so it cannot fail to load.
//! `reads_store_written_by_bun` (Task 23's addition) runs the Bun store of plugin/core/output-store.ts and is removed with the Bun code in Task 33.
mod common;

use common::budget_ms;
use ctxhub_plugin::output_store::{FindOpts, Put, Store, STORE_CHUNK_BYTES};
use serde_json::json;
use std::path::PathBuf;

struct Env {
    base: tempfile::TempDir,
}

fn env() -> Env {
    Env { base: tempfile::Builder::new().prefix("ctxhub-store-").tempdir().unwrap() }
}

impl Env {
    fn dir(&self) -> PathBuf {
        self.base.path().join("sandbox")
    }
    fn open(&self) -> Store {
        Store::open(&self.dir()).unwrap()
    }
}

fn find(s: &Store, q: &str) -> ctxhub_plugin::output_store::FindResult {
    s.search(q, &FindOpts::default()).unwrap()
}

fn json_len<T: serde::Serialize>(v: &T) -> usize {
    serde_json::to_string(v).unwrap().len()
}

#[test]
fn put_masks_secrets_before_storing() {
    let e = env();
    let store = e.open();
    let r = store.put(&Put::new("s", "env", "Password=hunter2secret;\nok")).unwrap();
    let c = store.get(&r.id, 0).unwrap().unwrap();
    assert!(!c.contains("hunter2secret"));
    assert!(c.contains("ok"));
    assert_eq!(find(&store, "hunter2secret").hits.len(), 0);
}

#[test]
fn put_cuts_into_chunks_of_at_most_4096_bytes_on_line_boundaries() {
    let e = env();
    let store = e.open();
    let text = format!("{}\n{}", "x".repeat(100), "line\n".repeat(3000));
    let r = store.put(&Put::new("s", "log", &text)).unwrap();
    assert!(r.chunks > 1);
    let mut all = String::new();
    for i in 0..r.chunks {
        let c = store.get(&r.id, i as i64).unwrap().unwrap();
        assert!(c.len() <= 4096);
        if i < r.chunks - 1 {
            assert!(c.ends_with('\n'));
        }
        all += &c;
    }
    assert_eq!(all, text);
    assert_eq!(store.get(&r.id, r.chunks as i64).unwrap(), None);
}

#[test]
fn a_line_longer_than_4096_bytes_is_cut_hard() {
    let e = env();
    let store = e.open();
    let text = "é".repeat(5000);
    let r = store.put(&Put::new("s", "long", &text)).unwrap();
    assert!(r.chunks > 1);
    let mut all = String::new();
    for i in 0..r.chunks {
        let c = store.get(&r.id, i as i64).unwrap().unwrap();
        assert!(c.len() <= 4096);
        all += &c;
    }
    assert_eq!(all, text);
}

#[test]
fn find_matches_words_and_path_fragments() {
    let e = env();
    let store = e.open();
    store.put(&Put::new("s", "t", "FAIL tests/order-cancel.test.ts\nTimeoutError at step 3")).unwrap();
    assert_eq!(find(&store, "TimeoutError").hits.len(), 1);
    assert_eq!(find(&store, "order-canc").hits.len(), 1);
    assert_eq!(find(&store, "nothingmatchesthis").hits.len(), 0);
}

#[test]
fn find_pages_with_a_cursor_and_stays_under_max_bytes() {
    let e = env();
    let store = e.open();
    let text: Vec<String> = (0..30).map(|i| format!("needle {i} {}", "pad ".repeat(900))).collect();
    let r = store.put(&Put::new("s", "n", &text.join("\n"))).unwrap();
    assert!(r.chunks >= 25);
    let opts = |cursor: Option<String>| FindOpts { max_bytes: Some(4096), cursor, ..Default::default() };
    let p1 = store.search("needle", &opts(None)).unwrap();
    assert!(json_len(&p1) <= 4096);
    assert!(!p1.hits.is_empty());
    assert!(p1.next.is_some());
    let p2 = store.search("needle", &opts(p1.next.clone())).unwrap();
    assert!(json_len(&p2) <= 4096);
    let seen: std::collections::HashSet<i64> = p1.hits.iter().map(|h| h.seq).collect();
    for h in &p2.hits {
        assert!(!seen.contains(&h.seq));
    }
    let mut cur = p1.next.clone();
    let mut total = p1.hits.len();
    let mut guard = 0;
    while let Some(c) = cur {
        guard += 1;
        if guard >= 100 {
            break;
        }
        let p = store.search("needle", &opts(Some(c))).unwrap();
        total += p.hits.len();
        cur = p.next;
    }
    assert_eq!(total, r.chunks);
}

#[test]
fn find_can_be_limited_to_one_output() {
    let e = env();
    let store = e.open();
    let a = store.put(&Put::new("s", "a", "alpha shared")).unwrap();
    store.put(&Put::new("s", "b", "beta shared")).unwrap();
    assert_eq!(find(&store, "shared").hits.len(), 2);
    let only = store.search("shared", &FindOpts { id: Some(a.id.clone()), ..Default::default() }).unwrap();
    assert_eq!(only.hits.len(), 1);
    assert_eq!(only.hits[0].id, a.id);
    assert_eq!(only.hits[0].label, "a");
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64
}

#[test]
fn cleanup_drops_outputs_older_than_7_days() {
    let e = env();
    let store = e.open();
    let r = store.put(&Put::new("s", "old", "keep me not")).unwrap();
    assert_eq!(store.cleanup(now_ms() + 6 * 86_400_000, None).unwrap(), 0);
    assert_eq!(store.cleanup(now_ms() + 8 * 86_400_000, None).unwrap(), 1);
    assert_eq!(store.get(&r.id, 0).unwrap(), None);
    assert_eq!(find(&store, "keep").hits.len(), 0);
}

#[test]
fn store_file_is_created_with_mode_0600() {
    use std::os::unix::fs::PermissionsExt;
    let e = env();
    let store = e.open();
    store.put(&Put::new("s", "x", "a")).unwrap();
    let f: Vec<_> = std::fs::read_dir(e.dir()).unwrap().map(|d| d.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.ends_with(".db")).collect();
    assert_eq!(f.len(), 1);
    assert_eq!(std::fs::metadata(e.dir().join(&f[0])).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
#[ignore = "the secret masker is ctxhub-core code linked into the plugin; it cannot fail to load as the TS one (engine/secrets.ts from install_dir) can"]
fn put_returns_null_and_stores_nothing_when_the_masker_cannot_load() {}

#[test]
fn two_stores_on_one_file_write_concurrently_without_throwing() {
    let e = env();
    let dir = e.dir();
    let text = "payload line\n".repeat(20000);
    let run = |dir: PathBuf, text: String| std::thread::spawn(move || Store::open(&dir).unwrap().put(&Put::new("s", "big", &text)).unwrap());
    let (ta, tb) = (run(dir.clone(), text.clone()), run(dir.clone(), text));
    let (ra, rb) = (ta.join().unwrap(), tb.join().unwrap());
    assert_ne!(ra.id, rb.id);
    let a = Store::open(&dir).unwrap();
    assert!(a.get(&rb.id, 0).unwrap().is_some());
}

#[test]
fn a_single_5_mb_line_without_newline_is_cut_quickly_into_chunks_of_at_most_4096_bytes() {
    let e = env();
    let store = e.open();
    let text = "ab".repeat(2_500_000);
    let t0 = std::time::Instant::now();
    let r = store.put(&Put::new("s", "huge", &text)).unwrap();
    assert!(t0.elapsed().as_millis() < budget_ms(1000) as u128, "{:?}", t0.elapsed());
    for i in 0..r.chunks {
        assert!(store.get(&r.id, i as i64).unwrap().unwrap().len() <= STORE_CHUNK_BYTES);
    }
}

#[test]
fn find_throws_on_a_non_syntax_error_but_returns_no_hits_for_odd_punctuation() {
    let e = env();
    let mut store = e.open();
    store.put(&Put::new("s", "t", "hello world")).unwrap();
    for q in ["\"", "((", "a AND", "***", "NEAR(", "-", "\\"] {
        assert!(find(&store, q).hits.is_empty(), "{q}");
    }
    store.close();
    assert!(store.search("hello", &FindOpts::default()).is_err());
}

#[test]
fn label_is_masked_like_the_text() {
    let e = env();
    let store = e.open();
    let token = "abcdefghijklmnopqrstuvwxyz0123456789";
    store.put(&Put::new("s", &format!("curl -H 'Authorization: Bearer {token}'"), "needle")).unwrap();
    let hit = &find(&store, "needle").hits[0];
    assert!(!hit.label.contains(token));
}

/// The Bun store (plugin/core/output-store.ts) writes 3 outputs and a saved value; this store reads them all.
#[test]
fn reads_store_written_by_bun() {
    if std::process::Command::new("bun").arg("--version").output().is_err() {
        eprintln!("reads_store_written_by_bun: bun is not on PATH, skipped");
        return;
    }
    let e = env();
    let root = common::repo_root();
    let cfg = e.base.path().join("cfg");
    std::fs::create_dir_all(&cfg).unwrap();
    std::fs::write(cfg.join("config.json"), json!({"server_url": "http://127.0.0.1:1", "mode": "local", "install_dir": root.to_string_lossy()}).to_string()).unwrap();
    let script = format!(
        r#"const {{ openStore }} = await import({});
const s = openStore({});
await s.put({{ session: "s1", label: "bun test", text: "alpha from bun\nsecond line" }});
await s.put({{ session: "s1", label: "doc", text: "bravo document", kind: "file" }});
await s.put({{ session: "s2", label: "net", text: "charlie page " + "pad ".repeat(2000), kind: "url" }});
await s.saveNamed("/proj", "endpoints", [{{ a: 1 }}, {{ b: "two" }}]);
s.setCurrentSession("/r", "sess-9");
s.close();"#,
        serde_json::to_string(&root.join("plugin/core/output-store.ts").to_string_lossy()).unwrap(),
        serde_json::to_string(&e.dir().to_string_lossy()).unwrap(),
    );
    let out = std::process::Command::new("bun").args(["-e", &script]).current_dir(&root).env("CTXHUB_CONFIG_DIR", &cfg).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let s = e.open();
    assert_eq!(find(&s, "alpha").hits[0].label, "bun test");
    assert_eq!(find(&s, "bravo").hits.len(), 1);
    assert!(!find(&s, "charlie").hits.is_empty());
    let st = s.stats().unwrap();
    assert_eq!(st.outputs, 3);
    assert_eq!(st.by_kind.get("exec"), Some(&1));
    assert_eq!(st.by_kind.get("file"), Some(&1));
    assert_eq!(st.by_kind.get("url"), Some(&1));
    assert_eq!(s.load("/proj", "endpoints").unwrap(), Some(json!([{"a": 1}, {"b": "two"}])));
    assert_eq!(s.current_session("/r").unwrap().as_deref(), Some("sess-9"));
}
