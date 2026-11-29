//! Shared by the Task 24 tests: the lock and guard for the environment the script SDK reads (CTXHUB_CONFIG_DIR, HOME, CTXHUB_TOKEN), and a
//! tiny HTTP server on 127.0.0.1 standing in for the hub (or a web page). Include with `#[path = "common/sdk.rs"] mod sdk;`.
#![allow(dead_code)]

use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

static ENV: Mutex<()> = Mutex::new(());

/// Holds the env lock; sets CTXHUB_CONFIG_DIR and HOME, clears CTXHUB_TOKEN and CTXHUB_SANDBOX; restores them on drop.
pub struct EnvGuard {
    _lock: MutexGuard<'static, ()>,
    saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
}

impl EnvGuard {
    pub fn new(cfg: &Path, home: &Path) -> EnvGuard {
        let lock = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let keys = [
            "CTXHUB_CONFIG_DIR",
            "HOME",
            "CTXHUB_TOKEN",
            "CTXHUB_SANDBOX",
            "CLAUDE_CONFIG_DIR",
            "CLAUDE_SETTINGS_PATH",
        ];
        let saved = keys.iter().map(|k| (*k, std::env::var_os(k))).collect();
        std::env::set_var("CTXHUB_CONFIG_DIR", cfg);
        std::env::set_var("HOME", home);
        std::env::remove_var("CTXHUB_TOKEN");
        std::env::remove_var("CTXHUB_SANDBOX");
        // the user settings the Bash rules read are the test home's only, not the profile of whoever runs the tests
        std::env::remove_var("CLAUDE_CONFIG_DIR");
        std::env::remove_var("CLAUDE_SETTINGS_PATH");
        EnvGuard { _lock: lock, saved }
    }

    pub fn set_config_dir(&self, cfg: &Path) {
        std::env::set_var("CTXHUB_CONFIG_DIR", cfg);
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (k, v) in &self.saved {
            match v {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
    }
}

pub struct Request {
    pub path: String,
    pub auth: Option<String>,
    pub body: String,
}

pub struct Response {
    pub content_type: &'static str,
    pub body: String,
}

pub fn json_response(v: &Value) -> Response {
    Response {
        content_type: "application/json",
        body: v.to_string(),
    }
}

/// A server whose handler returns None to leave the request hanging. Stops (and closes the port) on drop.
pub struct FakeHttp {
    pub port: u16,
    stop: Arc<AtomicBool>,
}

impl FakeHttp {
    pub fn start(
        handler: impl Fn(Request) -> Option<Response> + Send + Sync + 'static,
    ) -> FakeHttp {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let (flag, handler) = (stop.clone(), Arc::new(handler));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if flag.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(mut stream) = stream else { continue };
                let handler = handler.clone();
                std::thread::spawn(move || {
                    let mut buf: Vec<u8> = vec![];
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
                    let req = Request {
                        path,
                        auth,
                        body: String::from_utf8_lossy(&body).into_owned(),
                    };
                    match handler(req) {
                        Some(r) => {
                            let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: {}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", r.content_type, r.body.len(), r.body);
                        }
                        None => std::thread::sleep(std::time::Duration::from_secs(60)),
                    }
                });
            }
        });
        FakeHttp { port, stop }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

impl Drop for FakeHttp {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = std::net::TcpStream::connect(("127.0.0.1", self.port));
    }
}
