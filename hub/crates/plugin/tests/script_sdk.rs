//! Port of tests/plugin-script-sdk.test.ts
//! The hub is a fake HTTP server (tests/common/sdk.rs); scripts run under bun with the `hub` object preloaded.
#[path = "common/sdk.rs"]
mod sdk;

use ctxhub_plugin::output_store::{Put, Store};
use ctxhub_plugin::script_run::{run, Language, ScriptOpts, ScriptResult};
use sdk::{json_response, EnvGuard, FakeHttp};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Reply = Arc<dyn Fn(&Value) -> Option<Value> + Send + Sync>;
type Calls = Arc<Mutex<Vec<(Option<String>, Value)>>>;

struct Fix {
    _env: EnvGuard,
    root: PathBuf,
    _guard: tempfile::TempDir,
    cfg: PathBuf,
    work: PathBuf,
    tmp: PathBuf,
    calls: Calls,
    reply: Arc<Mutex<Reply>>,
    hub: FakeHttp,
}

fn hub_text(payload: &Value) -> Value {
    json!({"content": [{"type": "text", "text": payload.to_string()}]})
}

fn write_config(cfg: &Path, server_url: &str, extra: Value) {
    let mut c = json!({"server_url": server_url, "mode": "remote", "install_dir": Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")});
    c.as_object_mut()
        .unwrap()
        .extend(extra.as_object().cloned().unwrap_or_default());
    std::fs::write(cfg.join("config.json"), c.to_string()).unwrap();
    std::fs::write(cfg.join("token"), "tok-secret-xyz").unwrap();
}

fn fix() -> Fix {
    let guard = tempfile::Builder::new()
        .prefix("ctxhub-sdk-")
        .tempdir()
        .unwrap();
    let root = std::fs::canonicalize(guard.path()).unwrap();
    let (cfg, work, tmp) = (root.join("cfg"), root.join("work"), root.join("tmp"));
    for d in [&cfg, &work, &tmp] {
        std::fs::create_dir_all(d).unwrap();
    }
    let env = EnvGuard::new(&cfg, &cfg.join("home"));
    let calls: Calls = Arc::default();
    let default: Reply = Arc::new(|_| Some(hub_text(&json!({"items": []}))));
    let reply = Arc::new(Mutex::new(default));
    let (c, r) = (calls.clone(), reply.clone());
    let hub = FakeHttp::start(move |req| {
        let body: Value = serde_json::from_str(&req.body).unwrap_or(Value::Null);
        c.lock().unwrap().push((req.auth.clone(), body.clone()));
        let f = r.lock().unwrap().clone();
        f(&body).map(|result| {
            json_response(&json!({"jsonrpc": "2.0", "id": body["id"], "result": result}))
        })
    });
    write_config(&cfg, &hub.url(), json!({}));
    Fix {
        _env: env,
        root,
        _guard: guard,
        cfg,
        work,
        tmp,
        calls,
        reply,
        hub,
    }
}

impl Fix {
    fn reply(&self, f: impl Fn(&Value) -> Option<Value> + Send + Sync + 'static) {
        *self.reply.lock().unwrap() = Arc::new(f);
    }

    fn run_with(
        &self,
        language: Language,
        code: &str,
        timeout_ms: u64,
        cwd: &Path,
    ) -> ScriptResult {
        let mut o = ScriptOpts::new(language, code, cwd, timeout_ms, cwd);
        o.tmp_dir = Some(self.tmp.clone());
        run(o).unwrap()
    }

    fn run(&self, language: Language, code: &str) -> ScriptResult {
        self.run_with(language, code, 120_000, &self.work)
    }

    fn js(&self, code: &str) -> String {
        self.run(Language::Javascript, code).stdout
    }
}

#[test]
fn start_is_loopback_needs_its_token_and_stops_when_dropped() {
    let f = fix();
    let store = Store::open(&f.cfg.join("sandbox")).unwrap();
    let client = ctxhub_plugin::hub_client::HubClient::from_dir_with(&f.cfg, None).unwrap();
    let h = ctxhub_plugin::sdk_server::start(&store, &client).unwrap();
    assert!(h.url.starts_with("http://127.0.0.1:"));
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let body = json!({"op": "list", "project": f.work, "args": {}}).to_string();
    let call = |token: &str| {
        agent
            .post(&format!("{}/call", h.url))
            .header("authorization", format!("Bearer {token}"))
            .send(body.clone())
    };
    let mut ok = call(&h.token).unwrap();
    assert_eq!(ok.status().as_u16(), 200);
    assert_eq!(
        serde_json::from_str::<Value>(&ok.body_mut().read_to_string().unwrap()).unwrap(),
        json!({"ok": true, "value": []})
    );
    assert_eq!(call("wrong").unwrap().status().as_u16(), 401);
    // the project is bound when the server starts: a request naming another project saves into the bound one
    let save = json!({"op": "save", "project": "/elsewhere", "cwd": "/elsewhere", "args": {"name": "bound", "json": "1"}}).to_string();
    let saved = agent
        .post(&format!("{}/call", h.url))
        .header("authorization", format!("Bearer {}", h.token))
        .send(save)
        .unwrap()
        .status()
        .as_u16();
    assert_eq!(saved, 200);
    let here = std::env::current_dir().unwrap();
    assert_eq!(store.list(here.to_str().unwrap()).unwrap().len(), 1);
    assert!(store.list("/elsewhere").unwrap().is_empty());
    let url = h.url.clone();
    drop(h);
    assert!(
        agent.post(&format!("{url}/call")).send("{}").is_err(),
        "the server is gone after drop"
    );
}

mod hub_in_scripts {
    use super::*;

    #[test]
    fn hub_find_calls_the_hub_tool_and_returns_parsed_items() {
        let f = fix();
        f.reply(|_| Some(hub_text(&json!({"items": [{"name": "a"}, {"name": "b"}]}))));
        let r = f.run(
            Language::Javascript,
            r#"console.log((await hub.find("AddPrescription")).items.length)"#,
        );
        assert_eq!(r.stdout, "2\n");
        assert_eq!(r.exit, Some(0));
        let calls = f.calls.lock().unwrap();
        assert_eq!(calls[0].0.as_deref(), Some("Bearer tok-secret-xyz"));
        let p = &calls[0].1["params"];
        assert_eq!(
            (
                p["name"].clone(),
                p["arguments"]["mode"].clone(),
                p["arguments"]["q"].clone()
            ),
            (json!("hub"), json!("find"), json!("AddPrescription"))
        );
    }

    #[test]
    fn hub_symbol_and_hub_impact_use_their_modes_typescript_works_too() {
        let f = fix();
        f.reply(|_| Some(hub_text(&json!({"symbol": {"name": "X"}}))));
        let r = f.run(Language::Typescript, r#"const s: any = await hub.symbol("Foo.Bar"); const i: any = await hub.impact("Foo.Bar"); console.log(s.symbol.name, i.symbol.name)"#);
        assert_eq!(r.stdout, "X X\n");
        let calls = f.calls.lock().unwrap();
        let modes: Vec<&Value> = calls
            .iter()
            .map(|c| &c.1["params"]["arguments"]["mode"])
            .collect();
        assert_eq!(modes, [&json!("symbol"), &json!("impact")]);
        assert_eq!(calls[1].1["params"]["arguments"]["q"], json!("Foo.Bar"));
    }

    #[test]
    fn hub_search_finds_an_output_already_stored() {
        let f = fix();
        let s = Store::open(&f.cfg.join("sandbox")).unwrap();
        s.put(&Put::new(
            "s1",
            "build log",
            "error CS1002 in Prescription.cs",
        ))
        .unwrap();
        drop(s);
        let r = f.js(r#"const r = hub.search("CS1002"); console.log(r.hits.length, r.hits[0].label, r.hits[0].text.includes("Prescription.cs"))"#);
        assert_eq!(r, "1 build log true\n");
        assert_eq!(
            f.js(r#"console.log(hub.search("zzznotthere").hits.length)"#),
            "0\n"
        );
    }

    #[test]
    fn hub_read_reads_in_the_project_by_lines_and_refuses_secrets_and_outside_paths() {
        let f = fix();
        std::fs::write(f.work.join("a.txt"), "l0\nl1\nl2\nl3").unwrap();
        std::fs::write(f.work.join(".env"), "KEY=1").unwrap();
        std::fs::write(f.root.join("x"), "outside").unwrap();
        let r = f.js(
            r#"console.log(JSON.stringify(hub.read("a.txt")), JSON.stringify(hub.read("a.txt", { offset: 1, limit: 2 })));
for (const p of [".env", "../x"]) { try { hub.read(p); console.log("no error"); } catch (e) { console.log(e.message); } }"#,
        );
        assert_eq!(r, "\"l0\\nl1\\nl2\\nl3\" \"l1\\nl2\"\ntừ chối: file chứa secret\npath phải nằm trong thư mục dự án\n");
    }

    #[test]
    fn two_hundred_sequential_hub_read_calls_stay_in_process() {
        // hub.read is synchronous without a process per call (one worker thread): the old child-per-call cost was 20-40 ms each
        let f = fix();
        std::fs::write(f.work.join("a.txt"), "l0\nl1\nl2\nl3").unwrap();
        let t = Instant::now();
        let r = f.js(r#"let n = 0; for (let i = 0; i < 200; i++) n += hub.read("a.txt", { offset: 1, limit: 1 }).length; console.log(n)"#);
        let took = t.elapsed();
        assert_eq!(r, "400\n");
        assert!(took < Duration::from_secs(3), "{took:?}");
    }

    #[test]
    fn hub_fetch_refuses_internal_addresses_and_reads_an_allowed_host() {
        let f = fix();
        let refused = f.js(r#"try { await hub.fetch("http://127.0.0.1:1/"); console.log("no error"); } catch (e) { console.log(e.message); }"#);
        assert!(refused.contains("địa chỉ nội bộ"), "{refused}");
        let page = FakeHttp::start(|_| {
            Some(sdk::Response {
                content_type: "text/plain",
                body: "hello page".into(),
            })
        });
        write_config(&f.cfg, &f.hub.url(), json!({"fetch_allow": ["127.0.0.1"]}));
        let ok = f.js(&format!(
            r#"const r = await hub.fetch("http://127.0.0.1:{}/"); console.log(r.status, r.text)"#,
            page.port
        ));
        assert_eq!(ok, "200 hello page\n");
    }

    #[test]
    fn hub_down_hub_find_throws_a_vietnamese_error_within_6_s_without_the_token() {
        let f = fix();
        let dead = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port(); // bound, then freed
        write_config(&f.cfg, &format!("http://127.0.0.1:{dead}"), json!({}));
        let t0 = Instant::now();
        let r = f.js(r#"try { await hub.find("x"); } catch (e) { console.log(e.message); }"#);
        assert!(t0.elapsed() < Duration::from_secs(6));
        assert!(r.contains("hub không phản hồi"), "{r}");
        assert!(!r.contains("tok-secret-xyz"));
    }

    #[test]
    fn a_hub_that_hangs_is_cut_at_5_s() {
        let f = fix();
        f.reply(|_| None);
        let t0 = Instant::now();
        let r = f.js(r#"try { await hub.find("x"); } catch (e) { console.log(e.message); }"#);
        assert!(
            t0.elapsed() < Duration::from_millis(6500),
            "{:?}",
            t0.elapsed()
        );
        assert!(r.contains("hub không phản hồi"), "{r}");
    }

    #[test]
    fn a_refusal_from_the_hub_becomes_an_error() {
        let f = fix();
        f.reply(|_| {
            Some(json!({"content": [{"type": "text", "text": "no access"}], "isError": true}))
        });
        let r = f.js(r#"try { await hub.symbol("Foo"); } catch (e) { console.log(e.message); }"#);
        assert_eq!(r, "hub từ chối: no access\n");
    }

    #[test]
    fn shell_scripts_are_unchanged_no_hub() {
        let f = fix();
        let r = f.run(Language::Shell, r#"echo "$CTXHUB_SDK_PROJECT"; echo ok"#);
        assert_eq!(r.stdout, "\nok\n");
    }
}

mod named_results_in_scripts {
    use super::*;

    #[test]
    fn script_a_saves_script_b_loads_list_shows_it() {
        let f = fix();
        assert_eq!(
            f.js(r#"const r = await hub.save("endpoints", [1,2,3]); console.log(r.bytes)"#),
            "7\n"
        );
        let b = f.js(r#"console.log(hub.load ? (await hub.load("endpoints")).length : "no", (await hub.list()).map((x) => x.name).join(","), await hub.load("nope"))"#);
        assert_eq!(b, "3 endpoints undefined\n");
    }

    #[test]
    fn big_value_and_bad_name_throw_vietnamese_errors() {
        let f = fix();
        let r = f.js(r#"
      for (const f of [() => hub.save("big", "x".repeat(1048576)), () => hub.save("bad name", 1)]) {
        try { await f(); console.log("no throw"); } catch (e) { console.log(e.message); }
      }"#);
        assert!(r.contains("tối đa 1 MB"), "{r}");
        assert!(r.contains("tên phải dài 1-80"), "{r}");
        assert!(!r.contains("no throw"));
    }

    #[test]
    fn secrets_are_masked_on_load_other_project_does_not_see_the_value() {
        let f = fix();
        f.js(r#"await hub.save("k", { aws: "AKIA" + "ABCDEFGHIJKLMNOP" })"#);
        let r = f.js(r#"console.log(JSON.stringify(await hub.load("k")))"#);
        assert!(!r.contains("ABCDEFGHIJKLMNOP"), "{r}");
        assert!(r.contains("REDACTED"), "{r}");
        let other = f.root.join("other");
        std::fs::create_dir_all(&other).unwrap();
        let o = f.run_with(
            Language::Javascript,
            r#"console.log(await hub.load("k"), (await hub.list()).length)"#,
            120_000,
            &other,
        );
        assert_eq!(o.stdout, "undefined 0\n");
    }
}

mod ask_skill_example_a2 {
    use super::*;

    fn skill() -> String {
        let md = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugin/skills/ask/SKILL.md"),
        )
        .unwrap();
        let re = regex::Regex::new(r"```javascript\n([\s\S]*?)```").unwrap();
        let found = re
            .captures_iter(&md)
            .map(|c| c[1].to_string())
            .find(|b| b.contains("hub.save"));
        found.expect("no example script with hub.save in SKILL.md")
    }

    fn real_impact() -> Value {
        json!({"target": "OrderService", "resolution": "by-name", "counts": {"symbols": 2}, "levels": [{"depth": 1, "symbols": [{"name": "OrdersController"}]}], "risk": "low"})
    }

    #[test]
    fn a_real_impact_reply_no_items_field_is_saved() {
        let f = fix();
        f.reply(|b| {
            Some(hub_text(
                &if b["params"]["arguments"]["mode"] == json!("impact") {
                    real_impact()
                } else {
                    json!({"symbol": {"name": "OrderService"}})
                },
            ))
        });
        let r = f.run(Language::Javascript, &format!("{}\nconsole.log(\"loaded\", JSON.stringify(await hub.load(\"impact-orderservice\")) !== undefined)", skill()));
        assert_eq!(r.exit, Some(0), "{}", r.stdout);
        assert!(r.stdout.contains("loaded true"), "{}", r.stdout);
        let s = Store::open(&f.cfg.join("sandbox")).unwrap();
        let v = s
            .load(f.work.to_str().unwrap(), "impact-orderservice")
            .unwrap()
            .unwrap();
        assert_eq!(v["imp"]["target"], json!("OrderService"));
    }

    #[test]
    fn an_empty_reply_items_reason_or_ambiguous_candidates_saves_nothing() {
        let f = fix();
        for body in [
            json!({"items": [], "reason": "không có"}),
            json!({"reason": "mơ hồ", "candidates": [{"name": "A"}, {"name": "B"}]}),
        ] {
            f.reply(move |_| Some(hub_text(&body)));
            let r = f.run(Language::Javascript, &skill());
            assert_eq!(r.exit, Some(0), "{}", r.stdout);
            let s = Store::open(&f.cfg.join("sandbox")).unwrap();
            assert_eq!(
                s.load(f.work.to_str().unwrap(), "impact-orderservice")
                    .unwrap(),
                None
            );
        }
    }
}
