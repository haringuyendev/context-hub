//! `ctxhub serve` as a process: CTXHUB_DATA and PORT (0 picks a free port; the line it prints says which).
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// "HTTP/1.1 200 OK ..." of a GET, whole.
fn get(addr: &str, path: &str) -> String {
    let mut s = TcpStream::connect(addr).unwrap();
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: hub\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

#[test]
fn serve_listens_on_the_port_and_keeps_its_data_under_ctxhub_data() {
    let data = tempfile::tempdir().unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_ctxhub"))
        .arg("serve")
        .env("CTXHUB_DATA", data.path())
        .env("PORT", "0")
        .env("HOST", "127.0.0.1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut server = Server(child);
    let mut line = String::new();
    BufReader::new(server.0.stdout.as_mut().unwrap())
        .read_line(&mut line)
        .unwrap();
    let addr = line
        .split("http://")
        .nth(1)
        .and_then(|r| r.split_whitespace().next())
        .unwrap_or_else(|| panic!("no address in {line:?}"))
        .to_string();
    assert!(
        addr.starts_with("127.0.0.1:") && !addr.ends_with(":0"),
        "{addr}"
    );

    let health = get(&addr, "/health");
    assert!(health.starts_with("HTTP/1.1 200"), "{health}");
    assert!(health.ends_with(r#"{"ok":true}"#), "{health}");
    let anon = get(&addr, "/api/format");
    assert!(anon.starts_with("HTTP/1.1 401"), "{anon}");
    assert!(
        anon.ends_with(r#"{"error":401,"reason":"unauthorized"}"#),
        "{anon}"
    );
    assert!(data.path().join("hub.sqlite").exists());
}

const BUN_SCHEMA: &str = include_str!("../../store/tests/fixtures/bun-schema.sql");

#[test]
fn serve_refuses_an_unmigrated_bun_hub_and_names_admin_migrate() {
    let data = tempfile::tempdir().unwrap();
    let db = data.path().join("hub.sqlite");
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch(BUN_SCHEMA).unwrap();
    c.execute(
        "INSERT INTO projects(id, slug, name, default_branch) VALUES (1, 'his', 'HIS', 'main')",
        [],
    )
    .unwrap();
    drop(c);
    let child = Command::new(env!("CARGO_BIN_EXE_ctxhub"))
        .arg("serve")
        .env("CTXHUB_DATA", data.path())
        .env("PORT", "0")
        .env("HOST", "127.0.0.1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut server = Server(child);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let status = loop {
        if let Some(s) = server.0.try_wait().unwrap() {
            break s;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "serve kept running on an unmigrated Bun hub"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let mut err = String::new();
    server
        .0
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    assert_eq!(status.code(), Some(1), "{err}");
    assert!(err.contains("ctxhub admin migrate"), "{err}");
    let c = rusqlite::Connection::open(&db).unwrap();
    let chunk: i64 = c
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name = 'chunk'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(chunk, 0, "the refused file is not given the new schema");
}
