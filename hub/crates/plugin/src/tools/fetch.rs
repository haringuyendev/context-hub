//! plugin/core/tools/fetch.ts: a text page under the SSRF guard (internal addresses, `fetch_allow`, redirects re-checked), which the script
//! SDK shares, and the hub_fetch tool that stores the page in the output store.
use super::{fail, ok, ToolCtx, ToolResult};
use crate::config::read_config;
use crate::output_store::{OutputKind, Put};
use crate::usage::report_usage;
use fancy_regex::Regex as FancyRegex;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::sync::LazyLock;
use std::time::Duration;
use url::Url;

pub const FETCH_MAX_BYTES: usize = 5 * 1024 * 1024;
const FETCH_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_REDIRECTS: usize = 5;
const LABEL_SHOWN: usize = 200;

/// How a host name resolves (addresses as text), or why it does not.
pub type Resolve<'a> = dyn Fn(&str) -> Result<Vec<String>, String> + 'a;

/// Test seams of `fetch_text` (the TS `deps`): how a host name resolves, how long the whole call may take, and where a request really goes
/// (the guard always sees the asked URL; `transport` maps it to what is sent).
#[derive(Default)]
pub struct FetchDeps<'a> {
    pub resolve: Option<&'a Resolve<'a>>,
    pub timeout: Option<Duration>,
    #[cfg(feature = "test-seams")]
    pub transport: Option<&'a dyn Fn(&str) -> String>,
}

fn blocked_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    a == 0 || a == 10 || a == 127 || a >= 224 // this-net, RFC1918, loopback, multicast/reserved
        || (a == 100 && (64..=127).contains(&b)) // CGNAT
        || (a == 169 && b == 254) // link-local, cloud metadata
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 168)
        || (a == 192 && b == 0 && c == 0) // IETF protocol assignments
}

fn blocked_v6(ip: Ipv6Addr) -> bool {
    let g = ip.segments();
    let first = g[0];
    if g[..5].iter().all(|x| *x == 0) && g[5] == 0xffff {
        return true; // ::ffff:0:0/96 (IPv4-mapped)
    }
    if g[..6].iter().all(|x| *x == 0) {
        return true; // ::, ::1 and IPv4-compatible
    }
    if first == 0x64 && g[1] == 0xff9b && g[2..6].iter().all(|x| *x == 0) {
        return blocked_v4(Ipv4Addr::new(
            (g[6] >> 8) as u8,
            (g[6] & 255) as u8,
            (g[7] >> 8) as u8,
            (g[7] & 255) as u8,
        )); // NAT64
    }
    (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80 || (first & 0xff00) == 0xff00
}

/// True for addresses a fetch must not reach: loopback, link-local, private, ULA, multicast, IPv4-mapped, unspecified, and anything that
/// does not parse.
pub fn is_blocked_address(ip: &str) -> bool {
    let addr = ip.trim().trim_start_matches('[').trim_end_matches(']');
    let addr = addr.split('%').next().unwrap_or(addr);
    match addr.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => blocked_v4(v4),
        Ok(IpAddr::V6(v6)) => blocked_v6(v6),
        Err(_) => true,
    }
}

fn media_type(header: Option<&str>) -> String {
    header
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase()
}

fn is_text_type(t: &str) -> bool {
    t.starts_with("text/")
        || t == "application/json"
        || t == "application/xml"
        || t.ends_with("+json")
        || t.ends_with("+xml")
}

fn is_html(t: &str) -> bool {
    t == "text/html" || t == "application/xhtml+xml"
}

/// Page text without script/style blocks, comments and tags.
pub fn html_to_text(html: &str) -> String {
    static COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<!--[\s\S]*?-->").unwrap());
    static BLOCK: LazyLock<FancyRegex> =
        LazyLock::new(|| FancyRegex::new(r"(?i)<(script|style)\b[\s\S]*?</\1\s*>").unwrap());
    static BREAKS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)</?(p|div|br|li|tr|h[1-6]|section|article|header|footer|table|ul|ol|pre)\b[^>]*>",
        )
        .unwrap()
    });
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());
    static ENTITY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)&(#x[0-9a-f]+|#\d+|[a-z]+);").unwrap());
    static BLANKS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("[ \t\u{000c}\u{000b}\u{00a0}]+").unwrap());
    static AROUND_NL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" *\n *").unwrap());
    static MANY_NL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n{3,}").unwrap());
    let s = COMMENT.replace_all(html, " ");
    let s = BLOCK.replace_all(&s, " ");
    let s = BREAKS.replace_all(&s, "\n");
    let s = TAG.replace_all(&s, "");
    let s = ENTITY.replace_all(&s, |c: &regex::Captures| {
        let e = &c[1];
        if let Some(num) = e.strip_prefix('#') {
            let n = match num.strip_prefix(['x', 'X']) {
                Some(h) => u32::from_str_radix(h, 16).ok(),
                None => num.parse::<u32>().ok(),
            };
            return n
                .filter(|n| *n > 0)
                .and_then(char::from_u32)
                .map_or(" ".to_string(), |c| c.to_string());
        }
        match e.to_lowercase().as_str() {
            "amp" => "&".into(),
            "lt" => "<".into(),
            "gt" => ">".into(),
            "quot" => "\"".into(),
            "apos" => "'".into(),
            "nbsp" => " ".into(),
            _ => c[0].to_string(),
        }
    });
    let s = BLANKS.replace_all(&s, " ");
    let s = AROUND_NL.replace_all(&s, "\n");
    let s = MANY_NL.replace_all(&s, "\n\n");
    s.trim().to_string()
}

/// `location` resolved against the page it came from (WHATWG rules: absolute, scheme-relative, absolute-path, relative, query-only).
pub fn resolve_location(base: &str, location: &str) -> Option<String> {
    Some(Url::parse(base).ok()?.join(location).ok()?.to_string())
}

/// Downloads a text page under the SSRF guard and returns its text (HTML reduced to page text) and status. Errors are Vietnamese messages;
/// nothing is stored.
pub fn fetch_text(asked: &str) -> Result<(String, u16), String> {
    fetch_text_with(asked, &FetchDeps::default())
}

/// `fetch_text` with its seams.
pub fn fetch_text_with(asked: &str, deps: &FetchDeps) -> Result<(String, u16), String> {
    let mut url = Url::parse(asked).map_err(|_| "url không hợp lệ".to_string())?;
    let allow: HashSet<String> = read_config()
        .and_then(|c| c.fetch_allow)
        .unwrap_or_default()
        .into_iter()
        .collect();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .max_redirects_will_error(false)
        .http_status_as_error(false)
        .timeout_global(Some(deps.timeout.unwrap_or(FETCH_TIMEOUT)))
        .build()
        .into();
    let timeout_msg = || "quá 15 giây, đã hủy".to_string();
    let net = |e: ureq::Error| {
        if matches!(e, ureq::Error::Timeout(_)) {
            timeout_msg()
        } else {
            format!("tải lỗi: {e}")
        }
    };
    let mut response = None;
    for hop in 0..=MAX_REDIRECTS {
        if !matches!(url.scheme(), "http" | "https") {
            return Err("chỉ nhận http hoặc https".into());
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err("url không được chứa tài khoản".into());
        }
        let host = url
            .host_str()
            .unwrap_or("")
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_lowercase();
        if !allow.contains(&host) {
            let addrs: Vec<String> = match host.parse::<IpAddr>() {
                Ok(ip) => vec![ip.to_string()],
                Err(_) => match deps.resolve {
                    Some(resolve) => resolve(&host).map_err(|e| format!("tải lỗi: {e}"))?,
                    None => (host.as_str(), 80)
                        .to_socket_addrs()
                        .map_err(|e| format!("tải lỗi: {e}"))?
                        .map(|a| a.ip().to_string())
                        .collect(),
                },
            };
            if addrs.is_empty() || addrs.iter().any(|a| is_blocked_address(a)) {
                return Err(
                    "từ chối: địa chỉ nội bộ; thêm host vào fetch_allow trong config nếu cần"
                        .into(),
                );
            }
        }
        #[cfg(feature = "test-seams")]
        let target = deps
            .transport
            .map_or_else(|| url.to_string(), |send_to| send_to(url.as_str()));
        #[cfg(not(feature = "test-seams"))]
        let target = url.to_string();
        let res = agent
            .get(&target)
            .header("accept", "text/*, application/json, application/xml")
            .header("user-agent", "ctxhub-plugin")
            .call()
            .map_err(net)?;
        let next = if (300..400).contains(&res.status().as_u16()) {
            res.headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .map(String::from)
        } else {
            None
        };
        let Some(next) = next else {
            response = Some(res);
            break;
        };
        if hop == MAX_REDIRECTS {
            return Err("quá 5 lần chuyển hướng".into());
        }
        url = url
            .join(&next)
            .map_err(|_| "chuyển hướng tới url không hợp lệ".to_string())?;
    }
    let mut res = response.ok_or_else(|| "không tải được".to_string())?;
    let status = res.status().as_u16();
    if status >= 400 {
        return Err(format!("máy chủ trả HTTP {status}"));
    }
    let kind = media_type(
        res.headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok()),
    );
    if !is_text_type(&kind) {
        return Err(format!(
            "loại nội dung không nhận: {}",
            if kind.is_empty() { "không rõ" } else { &kind }
        ));
    }
    let declared = res
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    if declared.is_some_and(|n| n > FETCH_MAX_BYTES) {
        return Err("trang lớn hơn 5 MB".into());
    }
    let body = res
        .body_mut()
        .with_config()
        .limit(FETCH_MAX_BYTES as u64 + 1)
        .read_to_vec()
        .map_err(|e| match e {
            ureq::Error::BodyExceedsLimit(_) => "trang lớn hơn 5 MB".to_string(),
            other => net(other),
        })?;
    if body.len() > FETCH_MAX_BYTES {
        return Err("trang lớn hơn 5 MB".into());
    }
    let raw = String::from_utf8_lossy(&body).into_owned();
    let content = if is_html(&kind) {
        html_to_text(&raw)
    } else {
        raw
    };
    if content.trim().is_empty() {
        return Err("trang không có nội dung chữ".into());
    }
    Ok((content, status))
}

/// hub_fetch: downloads a page, stores its text under the label (default: the URL) and answers with the id, chunk count, size and status.
pub fn fetch_tool(args: &Value, ctx: &ToolCtx, deps: &FetchDeps) -> ToolResult {
    let asked = args
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if asked.is_empty() {
        return fail("thiếu url");
    }
    let (content, status) = match fetch_text_with(asked, deps) {
        Ok(page) => page,
        Err(e) => return fail(e),
    };
    let Some(s) = (ctx.store)() else {
        return fail("không mở được kho output cục bộ");
    };
    let label = args
        .get("label")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .unwrap_or(asked);
    let put = match s.put(&Put::new(&ctx.session, label, &content).kind(OutputKind::Url)) {
        Ok(p) => p,
        Err(e) => return fail(format!("tải lỗi: {e}")),
    };
    let bytes = content.len();
    let reply = json!({"id": put.id, "label": label.chars().take(LABEL_SHOWN).collect::<String>(), "chunks": put.chunks, "bytes": bytes, "status": status}).to_string();
    report_usage("hub_fetch", reply.len() as u64, bytes as u64);
    let _ = s.record_usage(&ctx.session, "hub_fetch", reply.len() as i64, bytes as i64); // best effort
    ok(reply)
}
