//! The blocking HTTP calls of the indexer CLI: no async runtime, one request per call, errors in the hub's own words.

use anyhow::{anyhow, Result};
use serde_json::Value;
use std::time::Duration;

/// What the hub answered: the status and the JSON body when it had one.
pub struct Reply {
    pub status: u16,
    pub body: Option<Value>,
}

impl Reply {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// A string field of the JSON body.
    pub fn text(&self, key: &str) -> Option<&str> {
        self.body.as_ref()?.get(key)?.as_str()
    }
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .build()
        .into()
}

fn reply(mut res: ureq::http::Response<ureq::Body>) -> Reply {
    let status = res.status().as_u16();
    let body = res
        .body_mut()
        .read_to_string()
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok());
    Reply { status, body }
}

pub fn get(url: &str, query: &[(&str, &str)], token: &str, timeout: Duration) -> Result<Reply> {
    let mut req = agent(timeout)
        .get(url)
        .header("authorization", format!("Bearer {token}"));
    for (k, v) in query {
        req = req.query(k, v);
    }
    Ok(reply(req.call().map_err(|e| anyhow!("{e}"))?))
}

pub fn post_json(url: &str, body: &Value, token: &str, timeout: Duration) -> Result<Reply> {
    let req = agent(timeout)
        .post(url)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json");
    Ok(reply(
        req.send(serde_json::to_vec(body)?)
            .map_err(|e| anyhow!("{e}"))?,
    ))
}

/// A `multipart/form-data` body of text fields and one file; returns the content type and the bytes.
fn multipart(fields: &[(&str, &str)], file: (&str, &str, &[u8])) -> (String, Vec<u8>) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let boundary = format!("----ctxhub{}{nanos}", std::process::id());
    let mut body = Vec::new();
    for (name, value) in fields {
        body.extend(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").into_bytes());
    }
    let (name, filename, bytes) = file;
    body.extend(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes(),
    );
    body.extend(bytes);
    body.extend(format!("\r\n--{boundary}--\r\n").into_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

pub fn post_form(
    url: &str,
    fields: &[(&str, &str)],
    file: (&str, &str, &[u8]),
    token: &str,
    timeout: Duration,
) -> Result<Reply> {
    let (content_type, body) = multipart(fields, file);
    let req = agent(timeout)
        .post(url)
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", content_type);
    Ok(reply(req.send(&body[..]).map_err(|e| anyhow!("{e}"))?))
}
