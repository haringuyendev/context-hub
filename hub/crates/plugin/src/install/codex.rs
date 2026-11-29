//! Port of codex/install.ts: installs the Context Hub hooks, MCP server and skill into a Codex home, along the route docs/hook-contract.md
//! ("Codex CLI", item 8) exercised: user-level `<home>/hooks.json`, trust granted through `codex app-server` `config/batchWrite`, and
//! `[mcp_servers.ctxhub]` in `config.toml`. The commands written launch the ctxhub binary (`'<binary>' hook --agent codex`,
//! `'<binary>' stop --agent codex`, `<binary> bridge`) where the Bun version wrote `bun <script>`. The user's own entries are kept; installing twice
//! changes nothing; uninstall removes only what install added. No token goes into Codex's config: the bridge reads it from the hub's config directory.
//! Entries the Bun version wrote are recognised too, so installing over them replaces them where they stand (their trust keys do not move).
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

pub const MCP_NAME: &str = "ctxhub";
/// The line that marks the skill file as this installer's (the text the TS installer wrote, so a skill it installed is recognised).
const SKILL_MARK: &str = "<!-- ctxhub: cài bởi codex/install.ts -->";
const SKILL_SOURCE: &str = include_str!("../../assets/install/codex-skill.md");

#[derive(Debug, Clone, PartialEq)]
pub struct HookInfo {
    pub key: String,
    pub command: String,
    pub current_hash: String,
    pub source_path: String,
    pub trust_status: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Merge {
    Replace,
    Upsert,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConfigEdit {
    pub key_path: String,
    pub merge_strategy: Merge,
    pub value: Value,
}

/// The three `codex app-server` requests the installer needs; a stand-in replaces it in tests.
pub trait AppServer {
    fn hooks_list(&mut self) -> Result<Vec<HookInfo>>;
    fn read_config(&mut self) -> Result<Value>;
    fn batch_write(&mut self, edits: &[ConfigEdit]) -> Result<()>;
}

/// `s` as one shell word (the TS `sq`).
fn sq(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn command(bin: &Path, sub: &str) -> String {
    format!("{} {sub} --agent codex", sq(&bin.to_string_lossy()))
}

/// A hook command of this installer: `'<binary>' hook|stop --agent codex`, or the Bun version's `bun '<root>/plugin/hooks/hook|stop.ts' --agent codex`.
fn is_ours(cmd: &str) -> bool {
    let Some(rest) = cmd.strip_suffix(" --agent codex") else {
        return false;
    };
    if let Some(script) = rest.strip_prefix("bun '") {
        return script.len() > 1
            && (script.ends_with("/plugin/hooks/hook.ts'")
                || script.ends_with("/plugin/hooks/stop.ts'"));
    }
    rest.starts_with('\'')
        && (rest.ends_with("' hook") || rest.ends_with("' stop"))
        && rest.len() > "'' hook".len()
}

type Groups = Vec<(&'static str, Value)>;

/// Timeouts in seconds; SessionEnd is clamped to 3 by Codex and its work runs detached anyway.
fn registration(bin: &Path) -> Groups {
    let hook = |sub: &str, timeout: i64| json!([{"type": "command", "command": command(bin, sub), "timeout": timeout}]);
    vec![
        ("SessionStart", json!({"hooks": hook("hook", 5)})),
        ("UserPromptSubmit", json!({"hooks": hook("hook", 5)})),
        (
            "PreToolUse",
            json!({"matcher": "^Bash$", "hooks": hook("hook", 5)}),
        ),
        (
            "PostToolUse",
            json!({"matcher": "apply_patch|^Bash$", "hooks": hook("hook", 5)}),
        ),
        ("Stop", json!({"hooks": hook("stop", 30)})),
        ("SessionEnd", json!({"hooks": hook("hook", 3)})),
    ]
}

fn mcp_entry(bin: &Path) -> Value {
    json!({"command": bin.to_string_lossy(), "args": ["bridge"], "env_vars": ["CTXHUB_CONFIG_DIR"]})
}

fn real(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| {
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|c| c.join(p))
                .unwrap_or_else(|_| p.to_path_buf())
        }
    })
}

fn is_our_bridge(e: Option<&Value>) -> bool {
    let Some(e) = e else { return false };
    let args: Vec<&str> = e
        .get("args")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let command = e.get("command").and_then(Value::as_str).unwrap_or("");
    let ours_now = !command.is_empty()
        && command != "bun"
        && args == ["bridge"]
        && e.get("env_vars")
            .and_then(Value::as_array)
            .is_some_and(|v| v.iter().any(|x| x == "CTXHUB_CONFIG_DIR"));
    let ours_bun = command == "bun"
        && args
            .first()
            .is_some_and(|a| a.ends_with("/plugin/bin/mcp-bridge.ts"));
    ours_now || ours_bun
}

fn in_hooks_file(home: &Path, h: &HookInfo) -> bool {
    real(Path::new(&h.source_path)) == real(&home.join("hooks.json"))
}

fn our_hooks(home: &Path, list: &[HookInfo]) -> Vec<HookInfo> {
    list.iter()
        .filter(|h| is_ours(&h.command) && in_hooks_file(home, h))
        .cloned()
        .collect()
}

/// Old key -> new key of the user's hooks in `<home>/hooks.json` whose position changed; paired by hash, in order.
fn moved_keys(
    home: &Path,
    before: &[HookInfo],
    after: &[HookInfo],
    our_keys: &BTreeSet<String>,
) -> BTreeMap<String, String> {
    let theirs = before
        .iter()
        .filter(|h| in_hooks_file(home, h) && !our_keys.contains(&h.key));
    let now: Vec<&HookInfo> = after.iter().filter(|h| in_hooks_file(home, h)).collect();
    let mut moved = BTreeMap::new();
    let mut used = BTreeSet::new();
    for h in theirs {
        let Some(m) = now
            .iter()
            .find(|n| n.current_hash == h.current_hash && !used.contains(&n.key))
        else {
            continue;
        };
        used.insert(m.key.clone());
        if m.key != h.key {
            moved.insert(h.key.clone(), m.key.clone());
        }
    }
    moved
}

fn read_hooks(file: &Path) -> Result<Option<Value>> {
    if !file.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(file)
        .with_context(|| format!("không đọc được {}", file.display()))?;
    Ok(Some(serde_json::from_str(&text).with_context(|| {
        format!("{} không phải JSON", file.display())
    })?))
}

fn group_hooks(g: &Value) -> &[Value] {
    g.get("hooks")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn hook_is_ours(h: &Value) -> bool {
    h.get("command")
        .and_then(Value::as_str)
        .is_some_and(is_ours)
}

/// `file` without this installer's hooks; groups and events left empty go too.
fn without_ours(file: &Value) -> Value {
    let mut hooks = Map::new();
    for (event, groups) in file
        .get("hooks")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let kept: Vec<Value> = groups
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|g| {
                let Some(list) = g.get("hooks").and_then(Value::as_array) else {
                    return Some(g.clone());
                }; // not a group of hooks: not ours to touch
                let rest: Vec<Value> = list.iter().filter(|h| !hook_is_ours(h)).cloned().collect();
                if rest.is_empty() {
                    return None;
                }
                let mut g = g.clone();
                g["hooks"] = Value::Array(rest);
                Some(g)
            })
            .collect();
        if !kept.is_empty() {
            hooks.insert(event.clone(), Value::Array(kept));
        }
    }
    let mut out = file.clone();
    out["hooks"] = Value::Object(hooks);
    out
}

fn write_json(file: &Path, value: &Value) -> Result<()> {
    super::write_atomic(
        file,
        (serde_json::to_string_pretty(value)? + "\n").as_bytes(),
    )
    .with_context(|| format!("không ghi được {}", file.display()))
}

fn skill_file(home: &Path) -> PathBuf {
    home.join("skills").join("ctxhub").join("SKILL.md")
}

fn skill_is_ours(file: &Path) -> bool {
    std::fs::read_to_string(file).is_ok_and(|t| t.contains(SKILL_MARK))
}

/// Installs into `home` with the commands launching `bin`, through `app`.
pub fn install_with(home: &Path, bin: &Path, app: &mut dyn AppServer) -> Result<()> {
    let config = app.read_config()?;
    let existing = config
        .get("mcp_servers")
        .and_then(|m| m.get(MCP_NAME))
        .filter(|v| !v.is_null());
    if existing.is_some() && !is_our_bridge(existing) {
        bail!("config.toml đã có [mcp_servers.{MCP_NAME}] không phải của Context Hub; không ghi đè. Gỡ hoặc đổi tên mục đó rồi cài lại.");
    }
    let skill = skill_file(home);
    if skill.exists() && !skill_is_ours(&skill) {
        bail!(
            "{} đã có và không phải của Context Hub; không ghi đè.",
            skill.display()
        );
    }

    // trust keys are positional (`<file>:<event>:<group>:<hook>`): a group of ours already there is replaced where it
    // stands, a new one goes after the user's groups, so no hook of the user's changes its key
    let hooks_path = home.join("hooks.json");
    let mut file = read_hooks(&hooks_path)?.unwrap_or_else(|| json!({"hooks": {}}));
    let obj = file
        .as_object_mut()
        .ok_or_else(|| anyhow!("{} không phải một đối tượng JSON", hooks_path.display()))?;
    if obj.get("hooks").is_none_or(Value::is_null) {
        obj.insert("hooks".into(), json!({}));
    }
    let hooks = obj["hooks"].as_object_mut().ok_or_else(|| {
        anyhow!(
            "\"hooks\" của {} không phải đối tượng",
            hooks_path.display()
        )
    })?;
    for (event, group) in registration(bin) {
        if hooks.get(event).is_none_or(Value::is_null) {
            hooks.insert(event.into(), json!([]));
        }
        let groups = hooks[event]
            .as_array_mut()
            .ok_or_else(|| anyhow!("\"{event}\" của {} không phải mảng", hooks_path.display()))?;
        let at = groups
            .iter()
            .position(|g| group_hooks(g).iter().any(hook_is_ours));
        match at {
            Some(i) if group_hooks(&groups[i]).iter().all(hook_is_ours) => groups[i] = group,
            Some(i) => {
                // a hand-edited mixed group
                let kept: Vec<Value> = group_hooks(&groups[i])
                    .iter()
                    .filter(|h| !hook_is_ours(h))
                    .cloned()
                    .collect();
                groups[i]["hooks"] = Value::Array(kept);
                groups.push(group);
            }
            None => groups.push(group),
        }
    }
    write_json(&hooks_path, &file)?;

    std::fs::create_dir_all(skill.parent().expect("skill file has a parent"))?;
    super::write_atomic(&skill, SKILL_SOURCE.as_bytes())?;

    app.batch_write(&[ConfigEdit {
        key_path: format!("mcp_servers.{MCP_NAME}"),
        merge_strategy: Merge::Replace,
        value: mcp_entry(bin),
    }])?;
    let grants: Map<String, Value> = our_hooks(home, &app.hooks_list()?)
        .into_iter()
        .map(|h| (h.key, json!({"trusted_hash": h.current_hash})))
        .collect();
    app.batch_write(&[ConfigEdit {
        key_path: "hooks.state".into(),
        merge_strategy: Merge::Upsert,
        value: Value::Object(grants),
    }])
}

/// Removes what `install_with` added from `home` and from Codex's config.
pub fn uninstall_with(home: &Path, app: &mut dyn AppServer) -> Result<()> {
    let before = app.hooks_list()?;
    let our_keys: BTreeSet<String> = our_hooks(home, &before)
        .into_iter()
        .map(|h| h.key)
        .collect();

    let hooks_path = home.join("hooks.json");
    let file = read_hooks(&hooks_path)?;
    let mut after: Vec<HookInfo> = vec![];
    if let Some(file) = file {
        let rest = without_ours(&file);
        let empty = rest["hooks"].as_object().is_some_and(Map::is_empty)
            && rest.as_object().is_some_and(|o| o.len() == 1);
        if empty {
            std::fs::remove_file(&hooks_path)?;
        } else if serde_json::to_string(&rest)? != serde_json::to_string(&file)? {
            // compared as text, as the TS did: a change of key order is a change
            write_json(&hooks_path, &rest)?;
        }
        if !empty && !our_keys.is_empty() {
            after = app.hooks_list()?;
        }
    }

    let config = app.read_config()?;
    let mut edits = vec![];
    let state: Map<String, Value> = config
        .get("hooks")
        .and_then(|h| h.get("state"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let moved = moved_keys(home, &before, &after, &our_keys);
    if state
        .keys()
        .any(|k| our_keys.contains(k) || moved.contains_key(k))
    {
        // a dotted key path cannot name one entry (the keys hold a path), so the table is written back without ours, and
        // a grant of the user's whose hook moved up when ours left goes with it to the new key
        let mut rest = Map::new();
        for (k, v) in &state {
            if !our_keys.contains(k) && !moved.contains_key(k) {
                rest.insert(k.clone(), v.clone());
            }
        }
        for (from, to) in &moved {
            if let Some(v) = state.get(from) {
                rest.insert(to.clone(), v.clone());
            }
        }
        let value = if rest.is_empty() {
            Value::Null
        } else {
            Value::Object(rest)
        };
        edits.push(ConfigEdit {
            key_path: "hooks.state".into(),
            merge_strategy: Merge::Replace,
            value,
        });
    }
    if is_our_bridge(config.get("mcp_servers").and_then(|m| m.get(MCP_NAME))) {
        edits.push(ConfigEdit {
            key_path: format!("mcp_servers.{MCP_NAME}"),
            merge_strategy: Merge::Replace,
            value: Value::Null,
        });
    }
    if !edits.is_empty() {
        app.batch_write(&edits)?;
    }

    let skill = skill_file(home);
    if skill.exists() && skill_is_ours(&skill) {
        std::fs::remove_file(&skill)?;
        let dir = skill.parent().expect("skill file has a parent");
        if std::fs::read_dir(dir)?.next().is_none() {
            std::fs::remove_dir(dir)?;
        }
    }
    Ok(())
}

/// `codex app-server` over stdio for one Codex home; refuses to write anywhere but `home`.
pub struct CodexAppServer {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<Value>,
    next: i64,
    home: PathBuf,
}

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

impl CodexAppServer {
    pub fn start(home: &Path) -> Result<CodexAppServer> {
        let mut child = Command::new("codex")
            .args(["app-server", "--listen", "stdio://"])
            .current_dir(home)
            .env("CODEX_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| anyhow!("không chạy được codex: {e}"))?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let (tx, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(|l| l.ok()) {
                // not a response line: ignored
                if let Ok(m) = serde_json::from_str::<Value>(&line) {
                    if m.get("id").is_some_and(Value::is_i64) && tx.send(m).is_err() {
                        break;
                    }
                }
            }
        });
        let mut app = CodexAppServer {
            child,
            stdin,
            lines,
            next: 0,
            home: home.to_path_buf(),
        };
        let init = app.request(
            "initialize",
            json!({"clientInfo": {"name": "ctxhub-install", "version": "0"}, "capabilities": {}}),
        )?;
        let used = init.get("codexHome").and_then(Value::as_str).unwrap_or("");
        if real(Path::new(used)) != real(home) {
            bail!(
                "codex app-server dùng {used}, không phải {}; dừng, không ghi gì.",
                home.display()
            );
        }
        writeln!(
            app.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "method": "initialized"})
        )?;
        Ok(app)
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next += 1;
        let id = self.next;
        writeln!(
            self.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        )?;
        let end = Instant::now() + REQUEST_TIMEOUT;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(m) if m["id"] == id => {
                    if let Some(err) = m.get("error") {
                        bail!(
                            "codex app-server: {method}: {}",
                            err.get("message").and_then(Value::as_str).unwrap_or("")
                        );
                    }
                    return Ok(m.get("result").cloned().unwrap_or(Value::Null));
                }
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {
                    bail!("codex app-server: {method} không trả lời sau 30 giây")
                }
                Err(RecvTimeoutError::Disconnected) => {
                    bail!("codex app-server: {method}: codex đã thoát")
                }
            }
        }
    }
}

impl Drop for CodexAppServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl AppServer for CodexAppServer {
    fn hooks_list(&mut self) -> Result<Vec<HookInfo>> {
        let r = self.request("hooks/list", json!({"cwds": [self.home.to_string_lossy()]}))?;
        let text = |h: &Value, k: &str| h.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        Ok(r.get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .flat_map(|e| {
                e.get("hooks")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
            })
            .filter(|h| h.get("command").is_some_and(Value::is_string))
            .map(|h| HookInfo {
                key: text(&h, "key"),
                command: text(&h, "command"),
                current_hash: text(&h, "currentHash"),
                source_path: text(&h, "sourcePath"),
                trust_status: text(&h, "trustStatus"),
            })
            .collect())
    }

    fn read_config(&mut self) -> Result<Value> {
        Ok(self
            .request("config/read", json!({}))?
            .get("config")
            .cloned()
            .unwrap_or_else(|| json!({})))
    }

    fn batch_write(&mut self, edits: &[ConfigEdit]) -> Result<()> {
        let edits: Vec<Value> = edits
            .iter()
            .map(|e| json!({"keyPath": e.key_path, "mergeStrategy": if e.merge_strategy == Merge::Replace { "replace" } else { "upsert" }, "value": e.value}))
            .collect();
        self.request("config/batchWrite", json!({"edits": edits}))
            .map(|_| ())
    }
}

/// The binary the Codex hooks and MCP server launch: the installed `~/.local/bin/ctxhub` when there is one, as the git hook uses
/// (a worktree build must not end up in ~/.codex), else the running binary.
pub fn install_binary() -> Result<std::path::PathBuf> {
    ctxhub_core::config::installed_binary()
}

/// `ctxhub install codex install` with [install_binary].
pub fn install(home: &Path) -> Result<()> {
    install_from(home, &install_binary()?)
}

/// Installs into `home` through the real `codex app-server`, the commands launching `bin`; says what it did, and fails when a hook is not trusted afterwards.
pub fn install_from(home: &Path, bin: &Path) -> Result<()> {
    let mut app = CodexAppServer::start(home)?;
    install_with(home, bin, &mut app)?;
    let ours = our_hooks(home, &app.hooks_list()?);
    let untrusted: Vec<&HookInfo> = ours
        .iter()
        .filter(|h| h.trust_status != "trusted")
        .collect();
    println!(
        "Đã cài Context Hub cho Codex vào {}: {} hook ({} đã tin cậy), MCP \"{MCP_NAME}\", skill \"ctxhub\".",
        home.display(),
        ours.len(),
        ours.len() - untrusted.len()
    );
    if !untrusted.is_empty() {
        bail!(
            "Hook chưa được tin cậy: {}",
            untrusted
                .iter()
                .map(|h| h.key.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    Ok(())
}

/// `ctxhub install codex uninstall` through the real `codex app-server`.
pub fn uninstall(home: &Path) -> Result<()> {
    uninstall_with(home, &mut CodexAppServer::start(home)?)
}
