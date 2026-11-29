//! The stdio bridge as a real process (the TS `startBridge`): one line in, one answer line out. Include with `#[path = "common/bridge.rs"] mod bridge;`.
#![allow(dead_code)]

use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

pub struct BridgeProc {
    pub child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
}

impl BridgeProc {
    /// `bin bridge` on the config dir `cfg`, started in `cwd`; HOME stays inside `cfg` and no token comes from the environment.
    pub fn start(bin: &Path, cfg: &Path, cwd: &Path) -> BridgeProc {
        std::fs::create_dir_all(cfg.join("home")).unwrap();
        let mut child = Command::new(bin)
            .arg("bridge")
            .current_dir(cwd)
            .env("CTXHUB_CONFIG_DIR", cfg)
            .env("HOME", cfg.join("home"))
            .env_remove("CTXHUB_TOKEN")
            .env_remove("CLAUDE_SESSION_ID")
            .env_remove("CTXHUB_SANDBOX")
            // the user settings come from the test HOME only, not from the profile of whoever runs the tests
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CLAUDE_SETTINGS_PATH")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let out = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for l in BufReader::new(out).lines() {
                let Ok(l) = l else { break };
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
        BridgeProc {
            child,
            stdin,
            lines,
        }
    }

    pub fn send(&mut self, line: &str) {
        let s = self.stdin.as_mut().unwrap();
        writeln!(s, "{line}").unwrap();
        s.flush().unwrap();
    }

    /// The next answer line; None when none came within `secs` or the bridge closed its stdout.
    pub fn next_line(&self, secs: u64) -> Option<String> {
        self.lines.recv_timeout(Duration::from_secs(secs)).ok()
    }

    pub fn ask(&mut self, msg: &Value) -> Value {
        self.send(&msg.to_string());
        serde_json::from_str(&self.next_line(15).expect("no answer from the bridge")).unwrap()
    }

    pub fn close_stdin(&mut self) {
        self.stdin.take();
    }
}

impl Drop for BridgeProc {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn initialize() -> Value {
    serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}})
}
