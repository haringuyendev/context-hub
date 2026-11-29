//! Port of tests/desktop-bridge.test.ts, and the smoke of the listener (port 0, no fixed port). The three bridge cases need `mcp-remote` built into desktop/
//! (not in the repo yet: "desktop/ (Claude Desktop): chưa có") (the /mcp endpoint they would talk to exists since Task 17), so they are ignored with that reason; as in the TS file they
//! would also skip when `desktop/node_modules/mcp-remote/dist/proxy.js` is absent.
mod common;

use common::Http;
use std::path::Path;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

fn proxy_present() -> bool {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../desktop/node_modules/mcp-remote/dist/proxy.js")
        .exists()
}

#[test]
#[ignore = "needs desktop/ built with mcp-remote (not in the repo yet)"]
fn initialize_tools_list_and_hub_projects_work_through_the_bridge() {
    if !proxy_present() {
        eprintln!("SKIP desktop-bridge: mcp-remote not found; run \"sh desktop/build.sh\" first");
        return;
    }
    eprintln!("SKIP desktop-bridge: needs mcp-remote");
}

#[test]
#[ignore = "needs desktop/ built with mcp-remote (not in the repo yet)"]
fn wrong_token_does_not_give_a_working_session() {
    if !proxy_present() {
        eprintln!("SKIP desktop-bridge: mcp-remote not found; run \"sh desktop/build.sh\" first");
        return;
    }
    eprintln!("SKIP desktop-bridge: needs mcp-remote");
}

#[test]
#[ignore = "needs desktop/ built with mcp-remote (not in the repo yet)"]
fn unreachable_server_makes_the_bridge_exit_non_zero() {
    if !proxy_present() {
        eprintln!("SKIP desktop-bridge: mcp-remote not found; run \"sh desktop/build.sh\" first");
        return;
    }
    eprintln!("SKIP desktop-bridge: needs mcp-remote");
}

/// One request over a real socket: the status line and the body.
async fn fetch(addr: std::net::SocketAddr, path: &str, token: Option<&str>) -> (u16, String) {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let auth = token
        .map(|t| format!("Authorization: Bearer {t}\r\n"))
        .unwrap_or_default();
    s.write_all(
        format!("GET {path} HTTP/1.1\r\nHost: hub\r\n{auth}Connection: close\r\n\r\n").as_bytes(),
    )
    .await
    .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    let status = out.split_whitespace().nth(1).unwrap().parse().unwrap();
    (
        status,
        out.split("\r\n\r\n").nth(1).unwrap_or("").to_string(),
    )
}

#[tokio::test]
async fn the_server_listens_on_a_free_port_and_answers_over_a_socket() {
    let h = Http::new();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    assert_ne!(addr.port(), 0);
    let state = ctxhub_server::AppState {
        store: h.store.clone(),
        data_dir: h.dir.path().to_path_buf(),
    };
    let server = tokio::spawn(ctxhub_server::serve_on(listener, state));
    assert_eq!(
        fetch(addr, "/health", None).await,
        (200, r#"{"ok":true}"#.to_string())
    );
    assert_eq!(
        fetch(addr, "/api/format", None).await,
        (401, r#"{"error":401,"reason":"unauthorized"}"#.to_string())
    );
    let (status, body) = fetch(addr, "/api/format", Some(&h.dev)).await;
    assert_eq!(status, 200);
    assert!(body.contains(r#""format_version":"1""#), "{body}");
    server.abort();
}
