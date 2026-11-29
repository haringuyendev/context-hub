//! Port of tests/plugin-tool-find.test.ts
//! The TS cases drive the MCP bridge process with a stub hub; here the same inputs go to `local_tools::call` (hub_index to fill the store,
//! hub_find_output to ask) with the real hub call (`LocalCtx::with_hub`: a bearer POST of the `hub` tool, cut at 1.2 s) against a stub hub on
//! 127.0.0.1. The bridge's own plumbing (tools/list, forwarding) is Task 26's.
#[path = "common/sdk.rs"]
mod sdk;

use ctxhub_plugin::local_tools::{call, LocalCtx};
use ctxhub_plugin::output_store::StoreHit;
use ctxhub_plugin::tools::find::rank_hits;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Call = (Option<String>, Value);
type Handler = dyn Fn(&Value) -> Option<(u16, String)> + Send + Sync;

/// A stub hub: `/api/usage` answers ok, every `/mcp` call is recorded (bearer header, JSON body) and answered by `reply`.
struct Hub {
    port: u16,
    calls: Arc<Mutex<Vec<Call>>>,
    reply: Arc<Mutex<Box<Handler>>>,
}

fn hub_text(payload: Value) -> Value {
    json!({"content": [{"type": "text", "text": payload.to_string()}]})
}

fn rpc_ok(body: &Value, result: Value) -> Option<(u16, String)> {
    Some((
        200,
        json!({"jsonrpc": "2.0", "id": body["id"], "result": result}).to_string(),
    ))
}

impl Hub {
    fn start() -> Hub {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let calls = Arc::new(Mutex::new(vec![]));
        let reply: Arc<Mutex<Box<Handler>>> = Arc::new(Mutex::new(Box::new(|b| {
            rpc_ok(b, hub_text(json!({"items": []})))
        })));
        let (c, r) = (calls.clone(), reply.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let (c, r) = (c.clone(), r.clone());
                std::thread::spawn(move || {
                    let mut buf = vec![];
                    let mut chunk = [0u8; 8192];
                    let end = loop {
                        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break i;
                        }
                        match stream.read(&mut chunk) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..end]).into_owned();
                    let path = head.split(' ').nth(1).unwrap_or("/").to_string();
                    let (mut auth, mut len) = (None, 0usize);
                    for l in head.split("\r\n").skip(1) {
                        if let Some((k, v)) = l.split_once(':') {
                            match k.trim().to_ascii_lowercase().as_str() {
                                "authorization" => auth = Some(v.trim().to_string()),
                                "content-length" => len = v.trim().parse().unwrap_or(0),
                                _ => {}
                            }
                        }
                    }
                    let mut body = buf[end + 4..].to_vec();
                    while body.len() < len {
                        match stream.read(&mut chunk) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => body.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let body: Value = serde_json::from_slice(&body).unwrap_or(json!({}));
                    let (status, text) = if path == "/api/usage" {
                        (200, "{\"ok\":true}".to_string())
                    } else {
                        c.lock().unwrap().push((auth, body.clone()));
                        let h = r.lock().unwrap();
                        let answer = h(&body);
                        drop(h);
                        answer.unwrap_or((200, "{}".into()))
                    };
                    let _ = write!(stream, "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}", text.len());
                });
            }
        });
        Hub { port, calls, reply }
    }

    fn set(&self, f: impl Fn(&Value) -> Option<(u16, String)> + Send + Sync + 'static) {
        *self.reply.lock().unwrap() = Box::new(f);
    }

    /// Replies to every call with this hub tool result.
    fn answer(&self, result: Value) {
        self.set(move |b| rpc_ok(b, result.clone()));
    }

    fn saw(&self) -> usize {
        self.calls.lock().unwrap().len()
    }

    fn sent(&self) -> Call {
        self.calls.lock().unwrap()[0].clone()
    }
}

struct Fix {
    _env: sdk::EnvGuard,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
    cfg: PathBuf,
    work: PathBuf,
    ctx: LocalCtx,
}

/// A bridge's worth of setup: config and token for `server_url`, a work folder, and the calls' context.
fn fix(server_url: &str) -> Fix {
    let (c, w) = (
        tempfile::Builder::new()
            .prefix("ctxhub-cfg-")
            .tempdir()
            .unwrap(),
        tempfile::Builder::new()
            .prefix("ctxhub-work-")
            .tempdir()
            .unwrap(),
    );
    let (cfg, work) = (
        std::fs::canonicalize(c.path()).unwrap(),
        std::fs::canonicalize(w.path()).unwrap(),
    );
    std::fs::write(
        cfg.join("config.json"),
        json!({"server_url": server_url, "mode": "remote", "install_dir": ""}).to_string(),
    )
    .unwrap();
    std::fs::write(cfg.join("token"), "tok-test").unwrap();
    std::fs::create_dir_all(cfg.join("home").join(".claude")).unwrap();
    let env = sdk::EnvGuard::new(&cfg, &cfg.join("home"));
    let ctx = LocalCtx::new(&work, &work, "s")
        .with_store_dir(cfg.join("sandbox"))
        .with_hub();
    Fix {
        _env: env,
        _dirs: (c, w),
        cfg,
        work,
        ctx,
    }
}

fn with_hub(hub: &Hub) -> Fix {
    fix(&format!("http://127.0.0.1:{}", hub.port))
}

impl Fix {
    fn call(&self, name: &str, args: Value) -> Value {
        call(name, &args, &self.ctx).unwrap()
    }

    fn store(&self, label: &str, body: &str) -> Value {
        self.call("hub_index", json!({"text": body, "label": label}))
    }

    fn find(&self, args: Value) -> String {
        text(&self.call("hub_find_output", args))
    }
}

fn text(r: &Value) -> String {
    r["content"][0]["text"].as_str().unwrap().to_string()
}

fn json_of(s: &str) -> Value {
    serde_json::from_str(s).unwrap_or_else(|e| panic!("{e}: {s}"))
}

fn hit(id: &str, label: &str, text: &str) -> StoreHit {
    StoreHit {
        id: id.into(),
        label: label.into(),
        seq: 0,
        text: text.into(),
    }
}

#[test]
fn one_query_returns_store_hits_and_code_items() {
    let hub = Hub::start();
    hub.answer(hub_text(json!({"staleness": "unknown", "items": [{"type": "symbol", "name": "AddPrescription", "file": "src/rx.ts", "line": 12}]})));
    let f = with_hub(&hub);
    f.store("log1", "AddPrescription failed at src/rx.ts:12");
    f.store("log2", "AddPrescription retry");
    let r = json_of(&f.find(json!({"q": "AddPrescription"})));
    assert!(!r["output"]["hits"].as_array().unwrap().is_empty());
    assert!(r["code"]["items"].to_string().contains("src/rx.ts"));
    let (auth, body) = hub.sent();
    assert_eq!(auth.as_deref(), Some("Bearer tok-test"));
    assert_eq!(body["params"]["name"], json!("hub"));
    assert_eq!(
        (
            body["params"]["arguments"]["mode"].clone(),
            body["params"]["arguments"]["q"].clone()
        ),
        (json!("symbol"), json!("AddPrescription"))
    );
}

#[test]
fn free_text_uses_mode_find() {
    let hub = Hub::start();
    hub.answer(hub_text(json!({"items": [{"type": "hit", "title": "x"}]})));
    let f = with_hub(&hub);
    f.store("n", "kê đơn thuốc lỗi");
    f.find(json!({"q": "kê đơn thuốc"}));
    assert_eq!(hub.sent().1["params"]["arguments"]["mode"], json!("find"));
}

#[test]
fn a_hub_reply_without_items_is_wrapped_an_error_becomes_a_reason() {
    let hub = Hub::start();
    hub.answer(hub_text(
        json!({"symbol": {"name": "Foo", "file": "src/foo.ts"}, "callers": []}),
    ));
    let f = with_hub(&hub);
    f.store("n", "Foo here");
    let r = json_of(&f.find(json!({"q": "Foo"})));
    assert!(r["code"]["items"].to_string().contains("src/foo.ts"));
    hub.answer(
        json!({"isError": true, "content": [{"type": "text", "text": "missing_field:project"}]}),
    );
    let e = json_of(&f.find(json!({"q": "Foo"})));
    assert!(e["code"]["reason"].as_str().is_some_and(|r| !r.is_empty()));
    assert_eq!(e["output"]["hits"].as_array().unwrap().len(), 1);
}

#[test]
fn hits_mentioning_a_code_file_are_ranked_first() {
    let out = rank_hits(
        vec![
            hit("1", "a", "noise"),
            hit("2", "b", "at src/rx.ts:42 failed"),
        ],
        &["src/rx.ts".to_string()],
    );
    assert_eq!(out[0].id, "2");
}

#[test]
fn path_line_beats_a_bare_mention_and_the_original_order_breaks_ties() {
    let hits = vec![
        hit("1", "a", "other"),
        hit("2", "b", "uses src/rx.ts somewhere"),
        hit("3", "c", "src/rx.ts:7 boom"),
        hit("4", "d", "also src/rx.ts here"),
    ];
    let ids = |v: Vec<StoreHit>| v.into_iter().map(|h| h.id).collect::<Vec<_>>();
    assert_eq!(
        ids(rank_hits(hits.clone(), &["src/rx.ts".to_string()])),
        ["3", "2", "4", "1"]
    );
    assert_eq!(ids(rank_hits(hits, &[])), ["1", "2", "3", "4"]);
}

#[test]
fn hub_down_store_part_within_1_5_s_and_a_reason() {
    let f = fix("http://127.0.0.1:1");
    f.store("n", "needle-down");
    let t0 = Instant::now();
    let r = json_of(&f.find(json!({"q": "needle-down"})));
    assert!(t0.elapsed() < Duration::from_millis(1500));
    assert!(r["code"]["reason"].as_str().is_some_and(|r| !r.is_empty()));
    assert_eq!(r["output"]["hits"].as_array().unwrap().len(), 1);
}

#[test]
fn slow_hub_is_cut_at_1_2_s() {
    let hub = Hub::start();
    hub.set(|b| {
        std::thread::sleep(Duration::from_secs(5));
        rpc_ok(b, hub_text(json!({"items": []})))
    });
    let f = with_hub(&hub);
    f.store("n", "needle-slow");
    let t0 = Instant::now();
    let r = json_of(&f.find(json!({"q": "needle-slow"})));
    let took = t0.elapsed();
    assert!(took < Duration::from_millis(2500), "{took:?}");
    assert!(took >= Duration::from_millis(1100), "{took:?}");
    assert!(r["code"]["reason"].as_str().is_some_and(|r| !r.is_empty()));
    assert_eq!(r["output"]["hits"].as_array().unwrap().len(), 1);
}

#[test]
fn with_id_no_server_call_and_no_code_key() {
    let hub = Hub::start();
    let f = with_hub(&hub);
    let put = json_of(&text(&f.store("n", "needle-id here")));
    let before = hub.saw();
    let r = json_of(&f.find(json!({"q": "needle-id", "id": put["id"]})));
    assert_eq!(hub.saw(), before);
    assert!(r.get("code").is_none());
    assert_eq!(r["output"]["hits"][0]["id"], put["id"]);
}

#[test]
fn reply_4096_bytes_and_cursor_pages_through_the_ranked_list() {
    let hub = Hub::start();
    hub.answer(hub_text(json!({"items": (0..30).map(|i| json!({"type": "hit", "title": "t".repeat(200), "i": i})).collect::<Vec<_>>()})));
    let f = with_hub(&hub);
    for i in 0..60 {
        f.store(
            &format!("c{i}"),
            &format!("pagetoken {} number-{i}", "x".repeat(500)),
        );
    }
    let mut seen = std::collections::HashSet::new();
    let (mut cursor, mut pages): (Option<String>, usize) = (None, 0);
    loop {
        let raw = f.find(match &cursor {
            Some(c) => json!({"q": "pagetoken", "cursor": c}),
            None => json!({"q": "pagetoken"}),
        });
        assert!(raw.len() <= 4096, "{}", raw.len());
        let r = json_of(&raw);
        assert!(r["output"].to_string().len() <= 2500);
        assert!(r["code"].to_string().len() <= 1700);
        assert!(!r["output"]["hits"].as_array().unwrap().is_empty());
        for h in r["output"]["hits"].as_array().unwrap() {
            assert!(seen.insert(h["id"].as_str().unwrap().to_string()));
        }
        cursor = r["output"]["next"].as_str().map(String::from);
        pages += 1;
        if cursor.is_none() || pages >= 100 {
            break;
        }
    }
    assert_eq!(seen.len(), 60);
    assert!(pages > 1);
}

#[test]
fn an_ambiguous_symbol_keeps_its_candidates_next_to_the_reason() {
    let hub = Hub::start();
    hub.answer(hub_text(json!({"staleness": "unknown", "reason": "ambiguous", "candidates": [{"name": "Save", "file": "src/a/save.ts", "line": 3}, {"name": "Save", "file": "src/b/save.ts", "line": 9}]})));
    let f = with_hub(&hub);
    f.store("n", "Save blew up");
    let r = json_of(&f.find(json!({"q": "Save"})));
    assert_eq!(r["code"]["reason"], json!("ambiguous"));
    assert!(r["code"]["items"].to_string().contains("src/b/save.ts"));
}

#[test]
fn a_large_resolved_symbol_keeps_symbol_callers_and_callees_and_ranks_by_its_file() {
    let many = |n: &str| {
        (0..30).map(|i| json!({"name": format!("{n}{i}"), "file": format!("src/{n}/f{i}.ts"), "line": i + 1, "kind": "method"})).collect::<Vec<_>>()
    };
    let hub = Hub::start();
    hub.answer(hub_text(json!({"staleness": "fresh", "symbol": {"name": "AddPrescription", "file": "src/rx/prescribe.ts", "line": 40, "kind": "method"}, "callers": many("up"), "callees": many("down"), "notes": []})));
    let f = with_hub(&hub);
    f.store("noise", "AddPrescription noise only");
    f.store("hit", "AddPrescription threw at src/rx/prescribe.ts:41");
    f.store("newer", "AddPrescription newer noise");
    let raw = f.find(json!({"q": "AddPrescription"}));
    let r = json_of(&raw);
    assert!(raw.len() <= 4096);
    assert_eq!(r["code"]["items"][0]["type"], json!("symbol"));
    assert!(r["code"]["items"]
        .to_string()
        .contains("src/rx/prescribe.ts"));
    let has = |t: &str| {
        r["code"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["type"] == json!(t))
    };
    assert!(has("caller"));
    assert!(has("callee"));
    assert_eq!(r["output"]["hits"][0]["label"], json!("hit"));
}

#[test]
fn a_json_rpc_error_and_an_http_401_are_refusals_not_silence() {
    let hub = Hub::start();
    let f = with_hub(&hub);
    f.store("n", "needle-err");
    hub.set(|b| Some((200, json!({"jsonrpc": "2.0", "id": b["id"], "error": {"code": -32000, "message": "boom-from-hub"}}).to_string())));
    let e = json_of(&f.find(json!({"q": "needle-err"})));
    let reason = e["code"]["reason"].as_str().unwrap().to_string();
    assert!(reason.contains("hub từ chối"), "{reason}");
    assert!(reason.contains("boom-from-hub"), "{reason}");
    hub.set(|_| Some((401, "nope".into())));
    let u = json_of(&f.find(json!({"q": "needle-err"})));
    let unauthorised = u["code"]["reason"].as_str().unwrap().to_string();
    assert!(unauthorised.contains("hub từ chối"), "{unauthorised}");
    assert!(unauthorised.contains("401"), "{unauthorised}");
    assert!(!unauthorised.contains("tok-test"));
    assert!(!reason.contains("tok-test"));
}

#[test]
fn a_lone_lowercase_word_uses_find_a_name_with_a_capital_underscore_or_dot_uses_symbol() {
    let hub = Hub::start();
    hub.answer(hub_text(json!({"items": []})));
    let f = with_hub(&hub);
    let mode_of = |q: &str| {
        let before = hub.saw();
        f.find(json!({"q": q}));
        hub.calls.lock().unwrap()[before].1["params"]["arguments"]["mode"].clone()
    };
    assert_eq!(mode_of("timeout"), json!("find"));
    assert_eq!(mode_of("AddPrescription"), json!("symbol"));
    assert_eq!(mode_of("add_rx"), json!("symbol"));
    assert_eq!(mode_of("Rx.Add"), json!("symbol"));
    assert_eq!(mode_of("src/rx.ts:42"), json!("symbol"));
}

/// A store whose search takes a while, to show the hub call runs beside it.
struct SlowStore(ctxhub_plugin::output_store::Store, Duration);

impl ctxhub_plugin::tools::ToolStore for SlowStore {
    fn put(
        &self,
        o: &ctxhub_plugin::output_store::Put,
    ) -> anyhow::Result<ctxhub_plugin::output_store::PutResult> {
        self.0.put(o)
    }
    fn search(
        &self,
        q: &str,
        opts: &ctxhub_plugin::output_store::FindOpts,
    ) -> anyhow::Result<ctxhub_plugin::output_store::FindResult> {
        std::thread::sleep(self.1);
        self.0.search(q, opts)
    }
    fn record_usage(
        &self,
        session: &str,
        tool: &str,
        served: i64,
        source: i64,
    ) -> anyhow::Result<()> {
        self.0.record_usage(session, tool, served, source)
    }
}

#[test]
fn the_hub_call_runs_while_the_store_answers_total_is_the_longer_not_the_sum() {
    let f = fix("http://127.0.0.1:1");
    let store = SlowStore(
        ctxhub_plugin::output_store::Store::open(&f.cfg.join("slow")).unwrap(),
        Duration::from_millis(800),
    );
    store
        .0
        .put(&ctxhub_plugin::output_store::Put::new(
            "s",
            "n",
            "needle-both",
        ))
        .unwrap();
    let get = || Some(&store as &dyn ctxhub_plugin::tools::ToolStore);
    let slow_hub = |_: &Value| {
        std::thread::sleep(Duration::from_millis(800));
        Some(hub_text(json!({"items": [{"type": "hit", "title": "x"}]})))
    };
    let ctx =
        ctxhub_plugin::tools::ToolCtx::new(&f.work, &f.work, "s", &get).with_call_hub(&slow_hub);
    let t0 = Instant::now();
    let r = ctxhub_plugin::tools::find::find_tool(&json!({"q": "needle-both"}), &ctx);
    let took = t0.elapsed();
    assert!(!r.is_error, "{}", r.text);
    let v = json_of(&r.text);
    assert_eq!(v["output"]["hits"].as_array().unwrap().len(), 1);
    assert!(v["code"]["items"].is_array(), "{}", r.text);
    assert!(took >= Duration::from_millis(790), "{took:?}");
    assert!(took < Duration::from_millis(1400), "{took:?}");
}

#[test]
fn missing_q_is_an_error() {
    let hub = Hub::start();
    let f = with_hub(&hub);
    assert_eq!(f.call("hub_find_output", json!({}))["isError"], json!(true));
    let _ = (&f.cfg, &f.work);
}
