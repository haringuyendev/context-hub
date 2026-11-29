//! The loopback server behind the `hub` object of hub_exec scripts (plugin/core/script-sdk.ts did this work inside the script process; the
//! script now only holds assets/sdk-prelude.js and asks this server). Choice: a small blocking server, one thread per connection, no async
//! runtime. It listens on 127.0.0.1 on a free port, every request needs this run's random bearer token, and it stops when the handle drops.
//! Each call opens its own store file (default location, no sweep of expired rows), as the TS SDK did.
use crate::hub_client::{call_hub_tool_with, HubClient};
use crate::output_store::{FindOpts, Store};
use crate::tool_text::utf16_prefix;
use crate::tools::fetch::fetch_text;
use crate::tools::index::read_project_file;
use anyhow::{anyhow, Result};
use regex::Regex;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

const CALL_TIMEOUT: Duration = Duration::from_millis(5_000);
const MAX_BODY: usize = 8 * 1024 * 1024;
const SEARCH_BYTES: usize = (1usize << 53) - 1; // Number.MAX_SAFE_INTEGER

/// A running SDK server: `url` and the one-run bearer `token` go to the script through its environment. Dropping it stops the server.
pub struct SdkHandle {
    pub url: String,
    pub token: String,
    stop: Arc<AtomicBool>,
    addr: SocketAddr,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for SdkHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(500)); // wakes the accept loop
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Ctx {
    dir: PathBuf,
    /// The project root and start directory the script's calls work in, fixed when the run starts (a request cannot name others).
    project: PathBuf,
    cwd: PathBuf,
    client: Option<HubClient>,
    token: String,
}

/// Starts the server on the directory of `store` and with `client` for the hub tool; the project and cwd are the process's current directory.
pub fn start(store: &Store, client: &HubClient) -> Result<SdkHandle> {
    let here = std::env::current_dir()?;
    start_in(
        store.dir().ok_or_else(|| anyhow!("the store is closed"))?,
        Some(client.clone()),
        here.clone(),
        here,
    )
}

/// Starts the server on the default store directory and the hub of CTXHUB_CONFIG_DIR (no client when there is no config or token: the
/// hub.find/symbol/impact calls then say the hub is off). `project` and `cwd` are what the script's `hub.*` calls work in. Nothing is opened
/// until a script asks.
pub fn start_lazy(project: &Path, cwd: &Path) -> Result<SdkHandle> {
    start_in(
        Store::default_dir(),
        HubClient::from_env(),
        project.to_path_buf(),
        cwd.to_path_buf(),
    )
}

fn start_in(
    dir: PathBuf,
    client: Option<HubClient>,
    project: PathBuf,
    cwd: PathBuf,
) -> Result<SdkHandle> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let mut raw = [0u8; 24];
    getrandom::fill(&mut raw).map_err(|e| anyhow!("no random bytes: {e}"))?;
    let token: String = raw.iter().map(|b| format!("{b:02x}")).collect();
    let ctx = Arc::new(Ctx {
        dir,
        project,
        cwd,
        token: token.clone(),
        client,
    });
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let thread = std::thread::spawn(move || {
        for stream in listener.incoming() {
            if stopped.load(Ordering::SeqCst) {
                break;
            }
            let Ok(stream) = stream else { continue };
            let ctx = ctx.clone();
            std::thread::spawn(move || handle(stream, &ctx));
        }
    });
    Ok(SdkHandle {
        url: format!("http://{addr}"),
        token,
        stop,
        addr,
        thread: Some(thread),
    })
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

/// The request line's method and path, the bearer header and the body; None for anything malformed.
fn read_request(stream: &mut TcpStream) -> Option<(String, String, String, Vec<u8>)> {
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .ok()?;
    let mut buf: Vec<u8> = vec![];
    let mut chunk = [0u8; 16 * 1024];
    let end = loop {
        if let Some(i) = find_header_end(&buf) {
            break i;
        }
        if buf.len() > 64 * 1024 {
            return None;
        }
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
    let (mut auth, mut len) = (String::new(), 0usize);
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "authorization" => auth = v.trim().to_string(),
                "content-length" => len = v.trim().parse().ok()?,
                _ => {}
            }
        }
    }
    if len > MAX_BODY {
        return None;
    }
    let mut body = buf[end + 4..].to_vec();
    while body.len() < len {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(len);
    Some((method, path, auth, body))
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) {
    let _ = write!(stream, "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
    let _ = stream.flush();
}

fn handle(mut stream: TcpStream, ctx: &Ctx) {
    let Some((method, path, auth, body)) = read_request(&mut stream) else {
        return respond(&mut stream, "400 Bad Request", "{}");
    };
    if auth != format!("Bearer {}", ctx.token) {
        return respond(
            &mut stream,
            "401 Unauthorized",
            &json!({"ok": false, "error": "hub SDK từ chối"}).to_string(),
        );
    }
    if method != "POST" || path != "/call" {
        return respond(&mut stream, "404 Not Found", "{}");
    }
    let answer = match serde_json::from_slice::<Value>(&body)
        .map_err(|_| "yêu cầu không đọc được".to_string())
        .and_then(|req| dispatch(ctx, &req))
    {
        Ok(a) => a,
        Err(error) => json!({"ok": false, "error": error}),
    };
    respond(&mut stream, "200 OK", &answer.to_string());
}

/// `v` as a non-blank string, else the Vietnamese "thiếu <name>".
fn need<'a>(v: Option<&'a Value>, name: &str) -> Result<&'a str, String> {
    match v.and_then(Value::as_str) {
        Some(s) if !s.trim().is_empty() => Ok(s),
        _ => Err(format!("thiếu {name}")),
    }
}

/// One `hub` tool call: the parsed answer, or the reason it failed.
fn ask(ctx: &Ctx, project: &Path, mode: &str, q: Option<&Value>) -> Result<Value, String> {
    let q = need(q, "q")?.trim().to_string();
    let result = ctx
        .client
        .as_ref()
        .and_then(|c| call_hub_tool_with(c, project, &json!({"mode": mode, "q": q}), CALL_TIMEOUT));
    let Some(r) = result else {
        return Err("hub không phản hồi trong 5 giây hoặc chưa cấu hình (hub tắt?)".into());
    };
    if r.get("content").is_none_or(Value::is_null) {
        if let Some(e) = r.get("error").and_then(Value::as_str) {
            return Err(format!("hub từ chối: {}", utf16_prefix(e, 200, true)));
        }
    }
    let raw = r
        .pointer("/content/0/text")
        .and_then(Value::as_str)
        .unwrap_or("");
    if r.get("isError").and_then(Value::as_bool) == Some(true) {
        return Err(format!("hub từ chối: {}", utf16_prefix(raw, 200, true)));
    }
    serde_json::from_str(raw).map_err(|_| "hub trả lời không đọc được".to_string())
}

/// Runs `f` on a freshly opened store; every failure but our own Vietnamese messages becomes `fail`.
fn with_store<T>(ctx: &Ctx, fail: &str, f: impl FnOnce(&Store) -> Result<T>) -> Result<T, String> {
    static OWN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(tên|giá trị|thiếu|kết quả đã lưu) ").unwrap());
    let run = || -> Result<T> { f(&Store::open(&ctx.dir)?) };
    run().map_err(|e| {
        let m = e.to_string();
        if OWN.is_match(&m) {
            m
        } else {
            fail.to_string()
        }
    })
}

fn whole_number(v: Option<&Value>) -> Option<i64> {
    let f = v?.as_f64()?;
    (f.fract() == 0.0 && f.abs() < 9e15).then_some(f as i64)
}

fn dispatch(ctx: &Ctx, req: &Value) -> Result<Value, String> {
    let args = req.get("args").cloned().unwrap_or(Value::Null);
    let a = |k: &str| args.get(k);
    let (project, cwd) = (ctx.project.clone(), ctx.cwd.clone());
    let value = |v: Value| Ok(json!({"ok": true, "value": v}));
    match req.get("op").and_then(Value::as_str).unwrap_or("") {
        op @ ("find" | "symbol" | "impact") => value(ask(ctx, &project, op, a("q"))?),
        "search" => {
            let q = need(a("q"), "q")?;
            let id = a("id").and_then(Value::as_str).map(String::from);
            let opts = FindOpts {
                id,
                limit: Some(100),
                max_bytes: Some(SEARCH_BYTES),
                ..Default::default()
            };
            let hits = with_store(ctx, "tìm trong kho output cục bộ lỗi", |s| {
                s.search(q, &opts)
            })?
            .hits;
            value(json!({"hits": hits}))
        }
        "read" => {
            let path = need(a("path"), "path")?;
            let text = read_project_file(path, &cwd, &project)?;
            let (offset, limit) = (whole_number(a("offset")), whole_number(a("limit")));
            if a("offset").is_none() && a("limit").is_none() {
                return value(Value::String(text));
            }
            let skip = offset.filter(|o| *o > 0).unwrap_or(0) as usize;
            let lines: Vec<&str> = text.split('\n').skip(skip).collect();
            let kept: Vec<&str> = match limit.filter(|l| *l >= 0) {
                Some(l) => lines.into_iter().take(l as usize).collect(),
                None => lines,
            };
            value(Value::String(kept.join("\n")))
        }
        "fetch" => {
            let url = need(a("url"), "url")?.trim().to_string();
            let (text, status) = fetch_text(&url)?;
            value(json!({"text": text, "status": status}))
        }
        "save" => {
            let name = a("name").and_then(Value::as_str).unwrap_or("");
            let v: Value = serde_json::from_str(a("json").and_then(Value::as_str).unwrap_or(""))
                .map_err(|_| "giá trị không chuyển được sang JSON".to_string())?;
            let saved = with_store(ctx, "lưu kết quả có tên lỗi", |s| {
                s.save(&project.to_string_lossy(), name, &v)
            })?;
            value(json!({"bytes": saved.bytes}))
        }
        "load" => {
            let name = need(a("name"), "name")?;
            match with_store(ctx, "đọc kết quả có tên lỗi", |s| {
                s.load(&project.to_string_lossy(), name)
            })? {
                Some(v) => Ok(json!({"ok": true, "found": true, "value": v})),
                None => Ok(json!({"ok": true, "found": false})),
            }
        }
        "list" => {
            let rows = with_store(ctx, "liệt kê kết quả có tên lỗi", |s| {
                s.list(&project.to_string_lossy())
            })?;
            value(Value::Array(
                rows.into_iter()
                    .map(|r| json!({"name": r.name, "bytes": r.bytes, "updated_at": r.updated_at}))
                    .collect(),
            ))
        }
        _ => Err("yêu cầu không hợp lệ".into()),
    }
}
