//! Port of tests/plugin-tool-fetch.test.ts
//! The TS cases inject a fake `fetch` and `resolve`; here `FetchDeps` does the same: `resolve` answers for host names, and `transport` sends what the guard
//! let through to a small server on 127.0.0.1 that picks its answer by the URL that was asked. "redirect: manual" is shown by the server seeing
//! one request per hop.
#[path = "common/sdk.rs"]
mod sdk;

use ctxhub_plugin::local_tools::TOOLS;
use ctxhub_plugin::output_store::{FindOpts, Store};
use ctxhub_plugin::tools::fetch::{fetch_tool, is_blocked_address, FetchDeps};
use ctxhub_plugin::tools::{ToolCtx, ToolResult, ToolStore};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone)]
enum Route {
    Resp {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
        length: bool,
    },
}

fn text_resp(body: &str, kind: &str, status: u16) -> Route {
    Route::Resp {
        status,
        headers: vec![("content-type".into(), kind.into())],
        body: body.as_bytes().to_vec(),
        length: true,
    }
}

fn plain(body: &str) -> Route {
    text_resp(body, "text/plain", 200)
}

fn redirect(to: &str) -> Route {
    Route::Resp {
        status: 302,
        headers: vec![("location".into(), to.into())],
        body: vec![],
        length: true,
    }
}

/// A web server on 127.0.0.1 that knows pages by the URL asked (`/fake?u=<url>`); an unknown URL is a 404. `asked` lists every request.
struct Net {
    port: u16,
    asked: Arc<Mutex<Vec<String>>>,
    routes: Arc<Mutex<HashMap<String, Route>>>,
    hosts: HashMap<String, Vec<String>>,
    timeout: Option<Duration>,
    hang: Arc<Mutex<Vec<String>>>,
}

impl Net {
    fn new() -> Net {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (asked, routes, hang) = (
            Arc::new(Mutex::new(vec![])),
            Arc::new(Mutex::new(HashMap::<String, Route>::new())),
            Arc::new(Mutex::new(Vec::<String>::new())),
        );
        let (a, r, h) = (asked.clone(), routes.clone(), hang.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let (a, r, h) = (a.clone(), r.clone(), h.clone());
                std::thread::spawn(move || {
                    let mut buf = vec![];
                    let mut chunk = [0u8; 8192];
                    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        match stream.read(&mut chunk) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let head = String::from_utf8_lossy(&buf).into_owned();
                    let target = head.split(' ').nth(1).unwrap_or("/").to_string();
                    let u = url::Url::parse(&format!("http://x{target}"))
                        .ok()
                        .and_then(|u| {
                            u.query_pairs()
                                .find(|(k, _)| k == "u")
                                .map(|(_, v)| v.into_owned())
                        })
                        .unwrap_or_default();
                    a.lock().unwrap().push(u.clone());
                    if h.lock().unwrap().contains(&u) {
                        std::thread::sleep(Duration::from_secs(5));
                        return;
                    }
                    let route = r
                        .lock()
                        .unwrap()
                        .get(&u)
                        .cloned()
                        .unwrap_or_else(|| text_resp("not found", "text/plain", 404));
                    let Route::Resp {
                        status,
                        headers,
                        body,
                        length,
                    } = route;
                    let mut out =
                        format!("HTTP/1.1 {status} X\r\nconnection: close\r\n").into_bytes();
                    for (k, v) in &headers {
                        out.extend_from_slice(format!("{k}: {v}\r\n").as_bytes());
                    }
                    if length && !headers.iter().any(|(k, _)| k == "content-length") {
                        out.extend_from_slice(
                            format!("content-length: {}\r\n", body.len()).as_bytes(),
                        );
                    }
                    out.extend_from_slice(b"\r\n");
                    out.extend_from_slice(&body);
                    let _ = stream.write_all(&out);
                });
            }
        });
        Net {
            port,
            asked,
            routes,
            hosts: HashMap::new(),
            timeout: None,
            hang,
        }
    }

    fn route(&self, url: &str, r: Route) {
        self.routes.lock().unwrap().insert(url.to_string(), r);
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    fn with_deps<T>(&self, f: impl FnOnce(&FetchDeps) -> T) -> T {
        let port = self.port;
        let transport = move |u: &str| {
            format!(
                "http://127.0.0.1:{port}/fake?u={}",
                url::form_urlencoded::byte_serialize(u.as_bytes()).collect::<String>()
            )
        };
        let hosts = self.hosts.clone();
        let resolve = move |h: &str| {
            Ok(hosts
                .get(h)
                .cloned()
                .unwrap_or_else(|| vec!["93.184.216.34".to_string()]))
        };
        f(&FetchDeps {
            resolve: Some(&resolve),
            timeout: self.timeout,
            transport: Some(&transport),
        })
    }
}

struct Fix {
    _env: sdk::EnvGuard,
    _dir: tempfile::TempDir,
    cfg: PathBuf,
    store: Store,
}

fn write_config(cfg: &std::path::Path, extra: Value) {
    let mut c = json!({"server_url": "http://127.0.0.1:1", "mode": "remote", "install_dir": ""});
    c.as_object_mut()
        .unwrap()
        .extend(extra.as_object().cloned().unwrap_or_default());
    std::fs::write(cfg.join("config.json"), c.to_string()).unwrap();
}

fn fix() -> Fix {
    let d = tempfile::Builder::new()
        .prefix("ctxhub-fetch-")
        .tempdir()
        .unwrap();
    let cfg = std::fs::canonicalize(d.path()).unwrap();
    let env = sdk::EnvGuard::new(&cfg, &cfg.join("home"));
    write_config(&cfg, json!({}));
    let store = Store::open(&cfg.join("sandbox")).unwrap();
    Fix {
        _env: env,
        _dir: d,
        cfg,
        store,
    }
}

impl Fix {
    fn fetch(&self, net: &Net, args: Value) -> ToolResult {
        let get = || Some(&self.store as &dyn ToolStore);
        net.with_deps(|deps| {
            fetch_tool(&args, &ToolCtx::new(&self.cfg, &self.cfg, "s1", &get), deps)
        })
    }

    fn url(&self, net: &Net, u: &str) -> ToolResult {
        self.fetch(net, json!({"url": u}))
    }

    fn find(&self, q: &str, id: Option<&str>) -> Vec<ctxhub_plugin::output_store::StoreHit> {
        self.store
            .search(
                q,
                &FindOpts {
                    id: id.map(String::from),
                    ..Default::default()
                },
            )
            .unwrap()
            .hits
    }
}

fn reply(r: &ToolResult) -> Value {
    assert!(!r.is_error, "{}", r.text);
    serde_json::from_str(&r.text).unwrap()
}

#[test]
fn blocked_addresses() {
    for ip in [
        "127.0.0.1",
        "127.9.9.9",
        "10.1.2.3",
        "192.168.1.1",
        "172.16.0.1",
        "172.31.255.255",
        "169.254.169.254",
        "0.0.0.0",
        "100.64.0.1",
        "224.0.0.1",
        "::1",
        "::",
        "fc00::1",
        "fd12:3456::1",
        "fe80::1",
        "febf::1",
        "::ffff:127.0.0.1",
        "::ffff:7f00:1",
        "::ffff:8.8.8.8",
        "0:0:0:0:0:ffff:a00:1",
        "ff02::1",
        "64:ff9b::7f00:1",
        "not-an-ip",
        "",
    ] {
        assert!(is_blocked_address(ip), "{ip}");
    }
}

#[test]
fn public_addresses_pass() {
    for ip in [
        "93.184.216.34",
        "8.8.8.8",
        "172.15.0.1",
        "172.32.0.1",
        "2606:2800:220:1:248:1893:25c8:1946",
        "2001:4860:4860::8888",
    ] {
        assert!(!is_blocked_address(ip), "{ip}");
    }
}

#[test]
fn has_no_read_only_hint() {
    assert!(TOOLS
        .iter()
        .find(|t| t.name == "hub_fetch")
        .unwrap()
        .annotations
        .is_none());
}

#[test]
fn fetches_text_stores_it_under_the_url_as_label_and_it_is_findable() {
    let (f, net) = (fix(), Net::new());
    net.route(
        "https://ok.example/doc",
        plain("hello zebra-token-9 world\n"),
    );
    let r = f.url(&net, "https://ok.example/doc");
    let j = reply(&r);
    assert_eq!(
        (j["label"].clone(), j["status"].clone(), j["bytes"].clone()),
        (json!("https://ok.example/doc"), json!(200), json!(26))
    );
    assert!(j["chunks"].as_u64().unwrap() > 0);
    assert_eq!(f.find("zebra-token-9", j["id"].as_str()).len(), 1);
    // redirect: "manual" — no hop is followed by the client: one request reached the server
    assert_eq!(net.asked(), ["https://ok.example/doc"]);
}

#[test]
fn a_custom_label_is_used_and_refetching_the_same_label_replaces() {
    let (f, net) = (fix(), Net::new());
    net.route("https://ok.example/a", plain("first-body-aaa"));
    net.route("https://ok.example/b", plain("second-body-bbb"));
    f.fetch(
        &net,
        json!({"url": "https://ok.example/a", "label": "page"}),
    );
    let j = reply(&f.fetch(
        &net,
        json!({"url": "https://ok.example/b", "label": "page"}),
    ));
    assert_eq!(j["label"], json!("page"));
    assert!(f.find("first-body-aaa", None).is_empty());
    assert_eq!(f.find("second-body-bbb", None).len(), 1);
}

#[test]
fn only_http_and_https() {
    let (f, net) = (fix(), Net::new());
    for url in [
        "file:///etc/passwd",
        "ftp://ok.example/x",
        "javascript:alert(1)",
        "not a url",
        "https://user:pw@ok.example/",
    ] {
        assert!(f.url(&net, url).is_error, "{url}");
    }
    assert!(net.asked().is_empty());
}

#[test]
fn an_internal_host_is_refused_before_any_request_ip_literals_too() {
    let (f, mut net) = (fix(), Net::new());
    net.hosts
        .insert("intranet.example".into(), vec!["10.0.0.5".into()]);
    net.hosts.insert(
        "mixed.example".into(),
        vec!["93.184.216.34".into(), "127.0.0.1".into()],
    );
    for url in [
        "https://intranet.example/",
        "https://mixed.example/",
        "http://127.0.0.1/",
        "http://[::1]/",
        "http://2130706433/",
        "http://169.254.169.254/latest",
    ] {
        assert!(f.url(&net, url).is_error, "{url}");
    }
    assert!(net.asked().is_empty());
}

#[test]
fn redirect_to_a_blocked_address_is_refused_at_the_redirect() {
    let (f, net) = (fix(), Net::new());
    net.route("https://ok.example/", redirect("http://127.0.0.1/"));
    net.route("http://127.0.0.1/", plain("secret"));
    assert!(f.url(&net, "https://ok.example/").is_error);
    assert_eq!(net.asked(), ["https://ok.example/"]);
}

#[test]
fn redirect_to_a_host_that_resolves_internal_is_refused_a_good_redirect_relative_is_followed() {
    let (f, mut net) = (fix(), Net::new());
    net.hosts
        .insert("evil.example".into(), vec!["192.168.0.9".into()]);
    net.route("https://ok.example/", redirect("https://evil.example/x"));
    net.route("https://ok.example/rel", redirect("/final"));
    net.route("https://ok.example/final", plain("arrived"));
    assert!(f.url(&net, "https://ok.example/").is_error);
    let good = f.url(&net, "https://ok.example/rel");
    assert!(!good.is_error, "{}", good.text);
    assert_eq!(f.find("arrived", None).len(), 1);
}

#[test]
fn more_than_5_redirects_is_refused_exactly_5_is_fine() {
    let (f, net) = (fix(), Net::new());
    for i in 0..8 {
        net.route(
            &format!("https://ok.example/{i}"),
            redirect(&format!("https://ok.example/{}", i + 1)),
        );
    }
    net.route("https://ok.example/5", plain("end"));
    assert!(!f.url(&net, "https://ok.example/0").is_error);
    net.route("https://ok.example/5", redirect("https://ok.example/6"));
    assert!(f.url(&net, "https://ok.example/0").is_error);
}

#[test]
fn fetch_allow_lets_an_internal_host_through_case_insensitive_exact_host_only() {
    let (f, mut net) = (fix(), Net::new());
    write_config(&f.cfg, json!({"fetch_allow": ["GitLab.Example.Local"]}));
    net.hosts
        .insert("gitlab.example.local".into(), vec!["10.0.0.5".into()]);
    net.hosts
        .insert("evil.gitlab.example.local".into(), vec!["10.0.0.6".into()]);
    net.route("https://gitlab.example.local/x", plain("internal page"));
    assert!(!f.url(&net, "https://gitlab.example.local/x").is_error);
    assert!(!f.url(&net, "https://GITLAB.example.local/x").is_error);
    assert!(f.url(&net, "https://evil.gitlab.example.local/x").is_error);
}

#[test]
fn an_allowed_host_does_not_whitelist_the_redirect_target() {
    let (f, mut net) = (fix(), Net::new());
    write_config(&f.cfg, json!({"fetch_allow": ["gitlab.example.local"]}));
    net.hosts
        .insert("gitlab.example.local".into(), vec!["10.0.0.5".into()]);
    net.route(
        "https://gitlab.example.local/",
        redirect("http://169.254.169.254/"),
    );
    assert!(f.url(&net, "https://gitlab.example.local/").is_error);
}

#[test]
fn non_text_content_is_refused_text_like_types_are_accepted() {
    let (f, net) = (fix(), Net::new());
    net.route("https://ok.example/img", text_resp("PNG", "image/png", 200));
    net.route(
        "https://ok.example/bin",
        text_resp("x", "application/octet-stream", 200),
    );
    net.route(
        "https://ok.example/none",
        Route::Resp {
            status: 200,
            headers: vec![],
            body: b"x".to_vec(),
            length: true,
        },
    );
    net.route(
        "https://ok.example/json",
        text_resp(r#"{"k":"jsonval"}"#, "application/json; charset=utf-8", 200),
    );
    net.route(
        "https://ok.example/ld",
        text_resp(r#"{"k":"ldval"}"#, "application/ld+json", 200),
    );
    net.route(
        "https://ok.example/xml",
        text_resp("<a>xmlval</a>", "application/xml", 200),
    );
    net.route(
        "https://ok.example/atom",
        text_resp("<a>atomval</a>", "application/atom+xml", 200),
    );
    for p in ["img", "bin", "none"] {
        assert!(
            f.url(&net, &format!("https://ok.example/{p}")).is_error,
            "{p}"
        );
    }
    for p in ["json", "ld", "xml", "atom"] {
        assert!(
            !f.url(&net, &format!("https://ok.example/{p}")).is_error,
            "{p}"
        );
    }
}

#[test]
fn over_5_mb_is_refused_by_content_length_and_by_streamed_size() {
    let (f, net) = (fix(), Net::new());
    let big = 5 * 1024 * 1024 + 1;
    net.route(
        "https://ok.example/cl",
        Route::Resp {
            status: 200,
            headers: vec![
                ("content-type".into(), "text/plain".into()),
                ("content-length".into(), big.to_string()),
            ],
            body: b"tiny".to_vec(),
            length: true,
        },
    );
    // no content-length: the body is read to the end of the connection and counted as it comes
    net.route(
        "https://ok.example/stream",
        Route::Resp {
            status: 200,
            headers: vec![("content-type".into(), "text/plain".into())],
            body: vec![b'a'; big],
            length: false,
        },
    );
    net.route(
        "https://ok.example/edge",
        Route::Resp {
            status: 200,
            headers: vec![("content-type".into(), "text/plain".into())],
            body: vec![b'b'; big - 1],
            length: false,
        },
    );
    assert!(f.url(&net, "https://ok.example/cl").is_error);
    assert!(f.url(&net, "https://ok.example/stream").is_error);
    assert!(!f.url(&net, "https://ok.example/edge").is_error);
}

#[test]
fn html_loses_script_style_comments_and_tags() {
    let (f, net) = (fix(), Net::new());
    let html = "<html><head><style>.x{color:red}</style><script>var leaked=1;</script></head><body><!-- hidden-comment --><h1>Title&amp;Co</h1><p>Body <b>text</b>&nbsp;here</p></body></html>";
    net.route(
        "https://ok.example/h",
        text_resp(html, "text/html; charset=utf-8", 200),
    );
    let j = reply(&f.url(&net, "https://ok.example/h"));
    let stored = f
        .find("Title", j["id"].as_str())
        .iter()
        .map(|h| h.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(stored.contains("Title&Co"), "{stored}");
    assert!(stored.contains("Body text"), "{stored}");
    for bad in ["leaked", "color:red", "hidden-comment", "<h1>", "<p>"] {
        assert!(!stored.contains(bad), "{bad}");
    }
}

#[test]
fn http_errors_and_network_errors_are_errors() {
    let (f, net) = (fix(), Net::new());
    net.route(
        "https://ok.example/500",
        text_resp("oops", "text/plain", 500),
    );
    assert!(f.url(&net, "https://ok.example/500").is_error);
    assert!(f.url(&net, "https://ok.example/404").is_error);
    // a connection that cannot be made
    let get = || Some(&f.store as &dyn ToolStore);
    let resolve = |_: &str| Ok(vec!["93.184.216.34".to_string()]);
    let boom = |_: &str| "http://127.0.0.1:1/".to_string();
    let deps = FetchDeps {
        resolve: Some(&resolve),
        transport: Some(&boom),
        ..Default::default()
    };
    assert!(
        fetch_tool(
            &json!({"url": "https://ok.example/"}),
            &ToolCtx::new(&f.cfg, &f.cfg, "s1", &get),
            &deps
        )
        .is_error
    );
    // a name that does not resolve
    let no_dns = |_: &str| Err("ENOTFOUND".to_string());
    let deps = FetchDeps {
        resolve: Some(&no_dns),
        ..Default::default()
    };
    assert!(
        fetch_tool(
            &json!({"url": "https://ok.example/"}),
            &ToolCtx::new(&f.cfg, &f.cfg, "s1", &get),
            &deps
        )
        .is_error
    );
}

#[test]
fn a_request_that_never_answers_is_aborted() {
    let (f, mut net) = (fix(), Net::new());
    net.hang
        .lock()
        .unwrap()
        .push("https://slow.example/".into());
    net.timeout = Some(Duration::from_millis(100));
    let t0 = Instant::now();
    assert!(f.url(&net, "https://slow.example/").is_error);
    assert!(t0.elapsed() < Duration::from_millis(2000));
}

#[test]
fn secrets_in_the_page_are_masked_in_the_store() {
    let (f, net) = (fix(), Net::new());
    net.route(
        "https://ok.example/s",
        plain("api_key = abcdef1234567890abcdef\nmarker-line\n"),
    );
    let j = reply(&f.url(&net, "https://ok.example/s"));
    let stored = f
        .find("marker-line", j["id"].as_str())
        .iter()
        .map(|h| h.text.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!stored.contains("abcdef1234567890abcdef"), "{stored}");
}

#[test]
fn records_local_usage_and_the_reply_fits_the_limit_with_a_long_url() {
    let (f, net) = (fix(), Net::new());
    let long = format!("https://ok.example/{}", "p".repeat(3000));
    net.route(&long, plain("body"));
    let r = f.url(&net, &long);
    assert!(r.text.len() <= 4096, "{}", r.text.len());
    let rows = f.store.usage_since(0, Some("s1")).unwrap();
    assert_eq!(
        rows.iter().find(|u| u.tool == "hub_fetch").map(|u| u.calls),
        Some(1)
    );
}
