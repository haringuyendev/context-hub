//! The stdio MCP bridge (plugin/bin/mcp-bridge.ts): one JSON-RPC message per stdin line goes to `<server_url>/mcp` with the user's bearer token, the
//! answer goes to stdout. `tools/list` gets the nine local tools added; a `tools/call` of a local tool is served here and never reaches the hub; with
//! the hub out of reach `initialize` and `tools/list` still answer, anything else gets a JSON-RPC error. Address and token come from the config dir.
//!
//! Blocking: one thread reads stdin, every message runs on its own thread (a slow call never holds up the next line), no async runtime and no
//! SQLite until a local tool needs the output store. Local tools take turns on one `LocalCtx` (it keeps the store once opened).
use crate::config::{read_config, read_token, HubConfig};
use crate::hub_client::reply_json;
use crate::local_tools::{call, is_local_tool, tool_list, LocalCtx};
use crate::server::{ensure_server, EnsureOutcome};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

/// What the bridge needs besides the config dir: the binary that starts the server, the session id and the project root (fixed at start).
pub struct BridgeOpts {
    pub bin: PathBuf,
    pub session: String,
    pub project_dir: PathBuf,
}

impl BridgeOpts {
    /// This process: its own binary, `CLAUDE_SESSION_ID` (else a random id) and the current directory.
    pub fn from_env() -> BridgeOpts {
        BridgeOpts {
            bin: std::env::current_exe().unwrap_or_else(|_| PathBuf::from("ctxhub")),
            session: std::env::var("CLAUDE_SESSION_ID")
                .ok()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(random_session),
            project_dir: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        }
    }
}

/// A random UUID (version 4) in text.
fn random_session() -> String {
    let mut b = [0u8; 16];
    if getrandom::fill(&mut b).is_err() {
        b = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos().to_le_bytes())
            .unwrap_or([7; 16]);
    }
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

fn failure(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// What a message is: its id (null when it has none), whether it is a request (has an `id` member) and the object itself.
struct Message {
    id: Value,
    is_request: bool,
    body: Value,
}

struct Bridge<W: Write + Send> {
    out: Mutex<W>,
    local: Mutex<LocalCtx>,
    /// Whether the first forwarded message has checked (and maybe started) the server; held while that happens.
    checked: Mutex<bool>,
    bin: PathBuf,
}

impl<W: Write + Send> Bridge<W> {
    fn write(&self, message: &Value) {
        let mut out = self.out.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(out, "{message}");
        let _ = out.flush();
    }

    /// What the bridge can still answer when the hub cannot be reached: its own tools.
    fn unreachable(&self, m: &Message, why: &str) {
        if !m.is_request {
            return;
        }
        let method = m.body.get("method").and_then(Value::as_str);
        let answer = match method {
            Some("initialize") => json!({"jsonrpc": "2.0", "id": m.id, "result": {
                "protocolVersion": m.body.pointer("/params/protocolVersion").cloned().unwrap_or(Value::Null),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "context-hub", "version": env!("CARGO_PKG_VERSION")}}}),
            Some("tools/list") => {
                json!({"jsonrpc": "2.0", "id": m.id, "result": {"tools": tool_list()}})
            }
            _ => failure(&m.id, -32000, why),
        };
        self.write(&answer);
    }

    fn serve_local(&self, m: &Message, name: &str) {
        let args = m
            .body
            .pointer("/params/arguments")
            .cloned()
            .unwrap_or(Value::Null);
        let ctx = self.local.lock().unwrap_or_else(|e| e.into_inner());
        let result = call(name, &args, &ctx).unwrap_or_else(|e| json!({"content": [{"type": "text", "text": format!("{name}: {e}")}], "isError": true}));
        drop(ctx);
        self.write(&json!({"jsonrpc": "2.0", "id": m.id, "result": result}));
    }

    /// The first message that goes to the hub makes sure it is up (once); a hub that went away later is brought back by `retry`.
    fn ensure(&self, cfg: &HubConfig, retry: bool) -> bool {
        let mut checked = self.checked.lock().unwrap_or_else(|e| e.into_inner());
        if *checked && !retry {
            return true;
        }
        *checked = true;
        matches!(
            ensure_server(cfg, &self.bin),
            Ok(EnsureOutcome::Running | EnsureOutcome::Started { .. })
        )
    }

    fn forward(&self, line: &str) {
        let body: Value = match serde_json::from_str(line) {
            Ok(v @ Value::Object(_)) => v,
            _ => {
                return self.write(&failure(
                    &Value::Null,
                    -32700,
                    "dòng không phải JSON-RPC hợp lệ",
                ))
            }
        };
        let m = Message {
            id: body.get("id").cloned().unwrap_or(Value::Null),
            is_request: body.get("id").is_some(),
            body,
        };
        if m.is_request && m.body.get("method").and_then(Value::as_str) == Some("tools/call") {
            if let Some(name) = m
                .body
                .pointer("/params/name")
                .and_then(Value::as_str)
                .filter(|n| is_local_tool(n))
            {
                return self.serve_local(&m, name);
            }
        }
        let (Some(cfg), Some(token)) = (read_config(), read_token()) else {
            return self.unreachable(
                &m,
                "chưa có cấu hình hub: chạy `ctxhub admin init` hoặc enrol",
            );
        };
        let url = format!("{}/mcp", cfg.server_url.trim_end_matches('/'));
        self.ensure(&cfg, false);
        let mut res = post(&url, &token, line);
        if res.is_none() && self.ensure(&cfg, true) {
            res = post(&url, &token, line); // the hub went away mid-session and came back
        }
        let Some(res) = res else {
            return self.unreachable(&m, &format!("không kết nối được hub {}", cfg.server_url));
        };
        if !m.is_request {
            return; // a notification gets no answer
        }
        let Some(mut answer) = reply_json(&res.content_type, &res.body) else {
            return self.unreachable(
                &m,
                &format!("hub trả lời không đọc được (HTTP {})", res.status),
            );
        };
        if answer.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return self.unreachable(&m, &format!("hub từ chối yêu cầu (HTTP {})", res.status));
        }
        if m.body.get("method").and_then(Value::as_str) == Some("tools/list") {
            if let Some(tools) = answer
                .pointer_mut("/result/tools")
                .and_then(Value::as_array_mut)
            {
                tools.extend(tool_list());
            }
        }
        self.write(&answer);
    }
}

struct Posted {
    status: u16,
    content_type: String,
    body: String,
}

/// Posts one message; None when the hub could not be reached. The token only ever travels in the bearer header.
fn post(url: &str, token: &str, line: &str) -> Option<Posted> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(REQUEST_TIMEOUT))
        .http_status_as_error(false)
        .max_idle_connections(0)
        .proxy(None)
        .build()
        .into();
    let mut res = agent
        .post(url)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .send(line)
        .ok()?;
    let content_type = res
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    Some(Posted {
        status: res.status().as_u16(),
        content_type,
        body: res.body_mut().read_to_string().unwrap_or_default(),
    })
}

/// Reads `stdin` line by line until it ends, answering on `stdout`; returns when every message has been answered.
pub fn run<R: BufRead, W: Write + Send + 'static>(
    stdin: R,
    stdout: W,
    opts: BridgeOpts,
) -> anyhow::Result<()> {
    let local = LocalCtx::new(&opts.project_dir, &opts.project_dir, opts.session).with_hub();
    let bridge = Arc::new(Bridge {
        out: Mutex::new(stdout),
        local: Mutex::new(local),
        checked: Mutex::new(false),
        bin: opts.bin,
    });
    let mut jobs: Vec<std::thread::JoinHandle<()>> = vec![];
    for line in stdin.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let b = bridge.clone();
        // a bridge outlives any single message: a panic ends that message's thread only
        jobs.push(std::thread::spawn(move || b.forward(&line)));
        jobs.retain(|j| !j.is_finished());
    }
    for j in jobs {
        let _ = j.join();
    }
    Ok(())
}

/// `ctxhub bridge`.
pub fn cli() -> ExitCode {
    match run(
        std::io::stdin().lock(),
        std::io::stdout(),
        BridgeOpts::from_env(),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
