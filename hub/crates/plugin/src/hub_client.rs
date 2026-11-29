//! The blocking client of the hub (plugin/core/hub.ts, hub-call.ts): address and token from the config dir, a 2 s timeout, no kept-alive
//! connection pool between calls (every call opens its own connection), no async runtime. Nothing here prints, and no error or reply it
//! returns carries the token: it only travels in the `authorization` header.
use crate::config::{read_config_in, read_token_in};
use anyhow::{anyhow, bail, Result};
use ctxhub_core::config::config_dir;
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

/// How long a call may take by default.
pub const TIMEOUT: Duration = Duration::from_millis(2000);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
}

/// What the hub answered; `status` is None when no answer came (no config, refused, timeout), `body` None for a non-2xx answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub status: Option<u16>,
    pub body: Option<Value>,
}

#[derive(Clone)]
pub struct HubClient {
    base: String,
    token: String,
    timeout: Duration,
}

// the token never prints, not even through `{:?}`
impl std::fmt::Debug for HubClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HubClient")
            .field("base", &self.base)
            .field("token", &"<hidden>")
            .field("timeout", &self.timeout)
            .finish()
    }
}

/// `encodeURIComponent`: everything but letters, digits and `-_.!~*'()` is percent-encoded.
pub fn encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn url_of(base: &str, path: &str, q: &[(&str, &str)]) -> String {
    let mut url = format!("{}{path}", base.trim_end_matches('/'));
    for (i, (k, v)) in q.iter().enumerate() {
        url.push(if i == 0 && !path.contains('?') {
            '?'
        } else {
            '&'
        });
        url.push_str(&format!("{}={}", encode_component(k), encode_component(v)));
    }
    url
}

impl HubClient {
    /// The client for the config dir `dir`; None without a config or a token (then no call is made).
    pub fn from_dir_with(dir: &Path, env_token: Option<&str>) -> Option<HubClient> {
        let cfg = read_config_in(dir)?;
        let token = read_token_in(dir, env_token)?;
        Some(HubClient {
            base: cfg.server_url,
            token,
            timeout: TIMEOUT,
        })
    }

    pub fn from_dir(dir: &Path) -> Option<HubClient> {
        HubClient::from_dir_with(dir, std::env::var("CTXHUB_TOKEN").ok().as_deref())
    }

    /// The client of `CTXHUB_CONFIG_DIR`.
    pub fn from_env() -> Option<HubClient> {
        HubClient::from_dir(&config_dir())
    }

    pub fn with_timeout(mut self, timeout: Duration) -> HubClient {
        self.timeout = timeout;
        self
    }

    fn agent(&self) -> ureq::Agent {
        // a fresh agent per call keeps no connection alive; a proxy in the environment never stands between the plugin and its own hub
        ureq::Agent::config_builder()
            .timeout_global(Some(self.timeout))
            .http_status_as_error(false)
            .max_idle_connections(0)
            .proxy(None)
            .build()
            .into()
    }

    /// One request; the status and the JSON body of a 2xx answer.
    pub fn call(
        &self,
        method: Method,
        path: &str,
        q: &[(&str, &str)],
        body: Option<&Value>,
    ) -> Call {
        let url = url_of(&self.base, path, q);
        let agent = self.agent();
        let auth = format!("Bearer {}", self.token);
        let sent = match (method, body) {
            (Method::Get, _) => agent
                .get(&url)
                .header("authorization", &auth)
                .header("accept", "application/json")
                .call(),
            (Method::Post, None) => agent
                .post(&url)
                .header("authorization", &auth)
                .header("accept", "application/json")
                .send_empty(),
            (Method::Post, Some(b)) => agent
                .post(&url)
                .header("authorization", &auth)
                .header("accept", "application/json")
                .header("content-type", "application/json")
                .send(b.to_string()),
        };
        let Ok(mut res) = sent else {
            return Call {
                status: None,
                body: None,
            };
        };
        let status = res.status().as_u16();
        if !(200..300).contains(&status) {
            return Call {
                status: Some(status),
                body: None,
            };
        }
        let body = res
            .body_mut()
            .read_to_string()
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok());
        Call {
            status: Some(status),
            body,
        }
    }

    pub fn get(&self, path: &str, q: &[(&str, &str)]) -> Result<Value> {
        self.expect(self.call(Method::Get, path, q, None), path)
    }

    pub fn post(&self, path: &str, body: &Value) -> Result<Value> {
        self.expect(self.call(Method::Post, path, &[], Some(body)), path)
    }

    fn expect(&self, c: Call, path: &str) -> Result<Value> {
        match (c.status, c.body) {
            (_, Some(b)) => Ok(b),
            (Some(s), None) if (200..300).contains(&s) => {
                Err(anyhow!("hub: {path} answered {s} without JSON"))
            }
            (Some(s), None) => bail!("hub: {path} answered HTTP {s}"),
            (None, _) => bail!("hub: no answer for {path}"),
        }
    }
}

/// Calls the hub of `CTXHUB_CONFIG_DIR`; None for no config, no token, a non-2xx answer, an error or a timeout. Never panics, never prints.
pub fn hub(method: Method, path: &str, body: Option<&Value>, timeout_ms: u64) -> Option<Value> {
    hub_call(method, path, body, timeout_ms).body
}

/// As `hub`, with the HTTP status the hub answered; `status` is None when no answer came.
pub fn hub_call(method: Method, path: &str, body: Option<&Value>, timeout_ms: u64) -> Call {
    match HubClient::from_env() {
        Some(c) => c
            .with_timeout(Duration::from_millis(timeout_ms))
            .call(method, path, &[], body),
        None => Call {
            status: None,
            body: None,
        },
    }
}

/// The `hub` tool called with a bearer token: the JSON-RPC `result`, None on timeout, network failure or missing config, or
/// `{ "error": ... }` when the hub answered with a refusal. It never starts the server; the repo comes from the cache the hooks keep,
/// with no hub request and no process.
pub fn call_hub_tool(project_dir: &Path, args: &Value, timeout: Duration) -> Option<Value> {
    call_hub_tool_with(&HubClient::from_env()?, project_dir, args, timeout)
}

/// The JSON-RPC message of an /mcp reply: the body itself, or for `text/event-stream` the last `data:` event that is JSON.
pub fn reply_json(content_type: &str, body: &str) -> Option<Value> {
    if !content_type
        .to_ascii_lowercase()
        .contains("text/event-stream")
    {
        return serde_json::from_str(body).ok();
    }
    body.lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str(d.trim()).ok())
        .next_back()
}

/// `call_hub_tool` through a given client (the script SDK server holds the client it was started with).
pub fn call_hub_tool_with(
    client: &HubClient,
    project_dir: &Path,
    args: &Value,
    timeout: Duration,
) -> Option<Value> {
    let client = client.clone().with_timeout(timeout);
    let root = crate::repo::root_of_dir(project_dir);
    let scope = root
        .as_deref()
        .and_then(crate::repo::cached_context)
        .map(|c| json!({"project": c.cfg.project, "repo": c.cfg.repo}));
    let mut arguments = scope.unwrap_or_else(|| json!({}));
    if let (Some(a), Some(extra)) = (arguments.as_object_mut(), args.as_object()) {
        a.extend(extra.clone());
    }
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "hub", "arguments": arguments}});
    let url = url_of(&client.base, "/mcp", &[]);
    let res = client
        .agent()
        .post(&url)
        .header("authorization", format!("Bearer {}", client.token))
        .header("content-type", "application/json")
        .header("accept", "application/json, text/event-stream")
        .send(body.to_string());
    let mut res = res.ok()?;
    let status = res.status().as_u16();
    let content_type = res
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    // a refusal is a value, not None, so the caller can say why
    if !(200..300).contains(&status) {
        return Some(json!({"error": format!("HTTP {status}")}));
    }
    let answer = reply_json(&content_type, &res.body_mut().read_to_string().ok()?)?;
    if answer.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(json!({"error": "hub trả lời không phải JSON-RPC"}));
    }
    if let Some(err) = answer.get("error").filter(|e| !e.is_null()) {
        return Some(
            json!({"error": err.get("message").and_then(Value::as_str).unwrap_or("lỗi JSON-RPC")}),
        );
    }
    answer.get("result").filter(|r| !r.is_null()).cloned()
}
