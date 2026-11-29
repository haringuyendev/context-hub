//! plugin/core/output-store.ts: the local store of what the sandbox keeps off the context (big outputs, indexed files and pages), the
//! named results of hub.save, the sizes of what the tools served and which session is live in a repo. One SQLite file,
//! `<CTXHUB_CONFIG_DIR>/sandbox/outputs.db`, byte-compatible with the Bun store's: same tables, same FTS5 indexes, same 7-day and 500 MB
//! retention. Nothing opens it until an event needs it.
use crate::clip_window::clip_around;
use anyhow::{anyhow, bail, Result};
use ctxhub_core::config::config_dir;
use ctxhub_core::secrets::redact_lines;
use regex::Regex;
use rusqlite::types::Value as Sql;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

/// A stored label: `hub_exec <language> [<fingerprint>] ` plus a first line of up to 120 chars.
pub const LABEL_MAX_CHARS: usize = 150;
pub const STORE_CHUNK_BYTES: usize = 4096;
pub const STORE_MAX_BYTES: i64 = 500 * 1024 * 1024;
pub const STORE_KEEP_DAYS: i64 = 7;
/// Named results (hub.save): a value's JSON may be at most 1 MB; names are 1-80 chars of [A-Za-z0-9_.-].
pub const NAMED_MAX_BYTES: usize = 1_048_576;

const DAY_MS: i64 = 86_400_000;
const RETENTION_BATCH: i64 = 20;
const PAGE_ROWS: usize = 100;
const USAGE_KEEP_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutputKind {
    #[default]
    Exec,
    Batch,
    File,
    Url,
    Text,
    Mcp,
}

impl OutputKind {
    pub fn as_str(self) -> &'static str {
        match self {
            OutputKind::Exec => "exec",
            OutputKind::Batch => "batch",
            OutputKind::File => "file",
            OutputKind::Url => "url",
            OutputKind::Text => "text",
            OutputKind::Mcp => "mcp",
        }
    }

    /// Re-indexing the same label and kind replaces the old entry (exec, batch and mcp outputs are kept side by side).
    fn replaces(self) -> bool {
        matches!(self, OutputKind::File | OutputKind::Url | OutputKind::Text)
    }
}

/// What `Store::put` stores.
#[derive(Debug, Clone)]
pub struct Put<'a> {
    pub session: &'a str,
    pub label: &'a str,
    pub text: &'a str,
    pub kind: OutputKind,
}

impl<'a> Put<'a> {
    pub fn new(session: &'a str, label: &'a str, text: &'a str) -> Self {
        Put {
            session,
            label,
            text,
            kind: OutputKind::Exec,
        }
    }

    pub fn kind(mut self, kind: OutputKind) -> Self {
        self.kind = kind;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PutResult {
    pub id: String,
    pub bytes: usize,
    pub chunks: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoreHit {
    pub id: String,
    pub label: String,
    pub seq: i64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FindResult {
    pub hits: Vec<StoreHit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct FindOpts {
    pub id: Option<String>,
    pub ids: Option<Vec<String>>,
    pub cursor: Option<String>,
    pub max_bytes: Option<usize>,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageRow {
    pub tool: String,
    pub calls: i64,
    pub served: i64,
    pub source: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedRow {
    pub name: String,
    pub bytes: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stats {
    pub outputs: i64,
    pub bytes: i64,
    pub by_kind: BTreeMap<String, i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purge {
    Session(String),
    Label(String),
    All,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub bytes: usize,
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Cuts on line boundaries into pieces of at most STORE_CHUNK_BYTES; a longer line is cut hard (on a character boundary).
pub fn chunk_text(text: &str) -> Vec<String> {
    let buf = text.as_bytes();
    let piece = |from: usize, to: usize| String::from_utf8_lossy(&buf[from..to]).into_owned();
    let mut out = vec![];
    let (mut start, mut line_start) = (0, 0);
    while line_start < buf.len() {
        let line_end = buf[line_start..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(buf.len(), |p| line_start + p + 1);
        if line_end - start > STORE_CHUNK_BYTES {
            if line_start > start {
                out.push(piece(start, line_start));
                start = line_start;
            }
            // hard cut: walk byte offsets, backing off to a UTF-8 character boundary
            while line_end - start > STORE_CHUNK_BYTES {
                let mut cut = start + STORE_CHUNK_BYTES;
                while cut > start && (buf[cut] & 0xc0) == 0x80 {
                    cut -= 1;
                }
                out.push(piece(start, cut));
                start = cut;
            }
        }
        line_start = line_end;
    }
    if start < buf.len() {
        out.push(piece(start, buf.len()));
    }
    out
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn marker_for(rule: &str) -> String {
    format!("[REDACTED:{rule}]")
}

fn rule_of(masked: &str) -> String {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[REDACTED:([^\]]*)\]").unwrap());
    RE.captures(masked)
        .map_or_else(|| "secret".to_string(), |c| c[1].to_string())
}

/// The store's secret masking, for text that goes back to the model without passing through the store.
pub fn mask(text: &str) -> String {
    redact_lines(text, marker_for).text
}

/// One line of a string leaf: the line alone first (keeps surrounding text), then with its key as context (`password: x`); a key-context
/// hit blanks the whole line.
fn mask_line(line: &str, keys: &[String]) -> String {
    let alone = mask(line);
    if alone != line {
        return alone;
    }
    for key in keys {
        let probe = format!("{key}: {line}");
        let ctx = mask(&probe);
        if ctx != probe {
            return marker_for(&rule_of(&ctx));
        }
    }
    line.to_string()
}

/// Walks the decoded value (so JSON escaping cannot hide a secret); a secret leaf becomes [REDACTED:rule], a multi-line string keeps its
/// other lines, a secret key is renamed to a marker.
fn mask_value(v: &Value, keys: &[String]) -> Value {
    match v {
        Value::String(s) => Value::String(
            s.split('\n')
                .map(|l| mask_line(l, keys))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        Value::Number(_) | Value::Bool(_) => {
            let shown = match v {
                Value::Number(n) => n.to_string(),
                other => other.to_string(),
            };
            for key in keys {
                let probe = format!("{key}: {shown}");
                let ctx = mask(&probe);
                if ctx != probe {
                    return Value::String(marker_for(&rule_of(&ctx)));
                }
            }
            v.clone()
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| mask_value(x, keys)).collect()),
        Value::Object(m) => {
            let mut out = Map::new();
            for (k, x) in m {
                let kk = mask(k);
                let mut out_key = if kk != *k {
                    marker_for(&rule_of(&kk))
                } else {
                    k.clone()
                };
                if out.contains_key(&out_key) {
                    let mut i = 2;
                    while out.contains_key(&format!("{out_key}#{i}")) {
                        i += 1;
                    }
                    out_key = format!("{out_key}#{i}");
                }
                let inner: Vec<String> = if kk != *k {
                    keys.to_vec()
                } else {
                    std::iter::once(k.clone())
                        .chain(keys.iter().cloned())
                        .collect()
                };
                out.insert(out_key, mask_value(x, &inner));
            }
            Value::Object(out)
        }
        Value::Null => Value::Null,
    }
}

fn valid_name(name: &str) -> bool {
    (1..=80).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

/// The project key is its real path, so a symlinked and a plain spelling of one directory share their saved results.
fn project_key(p: &str) -> String {
    std::fs::canonicalize(p).map_or_else(|_| p.to_string(), |r| r.to_string_lossy().into_owned())
}

fn label_of(label: &str) -> String {
    crate::tool_text::utf16_prefix(&mask(label), LABEL_MAX_CHARS, false)
}

fn new_id() -> Result<String> {
    let mut b = [0u8; 6];
    getrandom::fill(&mut b).map_err(|e| anyhow!("no random bytes: {e}"))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Files opened with retention in this process: the 7-day sweep runs once per file.
static SWEPT: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

pub struct Store {
    conn: Option<Connection>,
}

impl Store {
    /// `<CTXHUB_CONFIG_DIR>/sandbox`.
    pub fn default_dir() -> PathBuf {
        config_dir().join("sandbox")
    }

    /// Opens (creating, upgrading an older file) the store in `dir`. No retention sweep: hooks are short-lived and must not hold the write lock.
    pub fn open(dir: &Path) -> Result<Store> {
        Store::open_with(dir, false)
    }

    /// As `open`, and sweeps what is past its retention once per process for this file (the bridge's opener).
    pub fn open_with_retention(dir: &Path) -> Result<Store> {
        Store::open_with(dir, true)
    }

    /// `open` on the default directory.
    pub fn open_default() -> Result<Store> {
        Store::open(&Store::default_dir())
    }

    fn open_with(dir: &Path, retention: bool) -> Result<Store> {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let file = dir.join("outputs.db");
        if !file.exists() {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&file)
            {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e.into()),
            }
        }
        let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)); // best effort
                                                                                         // two openers on a fresh file (the hook's session note and an output being stored) race to set up the tables and the journal mode:
                                                                                         // SQLite answers the loser "busy" at once, without waiting, so setting up is retried for as long as a busy timeout would have waited
        let deadline = std::time::Instant::now() + Duration::from_millis(2000);
        let conn = loop {
            match Self::set_up(&file) {
                Err(e)
                    if std::time::Instant::now() < deadline
                        && matches!(
                            e.sqlite_error_code(),
                            Some(
                                rusqlite::ErrorCode::DatabaseBusy
                                    | rusqlite::ErrorCode::DatabaseLocked
                            )
                        ) =>
                {
                    std::thread::sleep(Duration::from_millis(10))
                }
                other => break other?,
            }
        };
        let store = Store { conn: Some(conn) };
        if retention
            && SWEPT
                .lock()
                .map(|mut s| s.insert(file.clone()))
                .unwrap_or(false)
        {
            let _ = store.cleanup(now_ms(), None); // busy or read-only: retention is best effort
        }
        Ok(store)
    }

    /// Opens the file, sets the journal mode and creates what is missing (also upgrades a 0.3.0 file).
    fn set_up(file: &Path) -> rusqlite::Result<Connection> {
        let conn = Connection::open(file)?;
        conn.busy_timeout(Duration::from_millis(2000))?;
        let mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
        if !mode.eq_ignore_ascii_case("wal") {
            conn.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))?;
        }
        for sql in [
            "CREATE TABLE IF NOT EXISTS outputs(id TEXT PRIMARY KEY, session TEXT NOT NULL, label TEXT NOT NULL, bytes INTEGER NOT NULL, created_at INTEGER NOT NULL)",
            "CREATE TABLE IF NOT EXISTS chunks(output_id TEXT NOT NULL, seq INTEGER NOT NULL, text TEXT NOT NULL, PRIMARY KEY(output_id, seq))",
        ] {
            conn.execute(sql, [])?;
        }
        // 0.3.0 stores have no kind column
        let has_kind = conn
            .prepare("PRAGMA table_info(outputs)")?
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .iter()
            .any(|c| c == "kind");
        if !has_kind {
            // another opener may have added it since the check above
            match conn.execute(
                "ALTER TABLE outputs ADD COLUMN kind TEXT DEFAULT 'exec'",
                [],
            ) {
                Err(e) if e.to_string().contains("duplicate column name") => {}
                other => {
                    other?;
                }
            }
        }
        for sql in [
            "CREATE TABLE IF NOT EXISTS named(project TEXT NOT NULL, name TEXT NOT NULL, value TEXT NOT NULL, bytes INTEGER NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY(project, name))",
            "CREATE INDEX IF NOT EXISTS outputs_created ON outputs(created_at)",
            "CREATE TABLE IF NOT EXISTS usage_local(session TEXT NOT NULL, tool TEXT NOT NULL, served INTEGER NOT NULL, source INTEGER NOT NULL, created_at INTEGER NOT NULL)",
            "CREATE INDEX IF NOT EXISTS usage_local_created ON usage_local(created_at)",
            "CREATE TABLE IF NOT EXISTS current_session(repo TEXT PRIMARY KEY, session TEXT NOT NULL, updated_at INTEGER NOT NULL)",
            // FTS rows share the rowid of the chunk they index
            "CREATE VIRTUAL TABLE IF NOT EXISTS chunks_words USING fts5(text, tokenize='porter unicode61')",
            "CREATE VIRTUAL TABLE IF NOT EXISTS chunks_frag USING fts5(text, tokenize='trigram')",
        ] {
            conn.execute(sql, [])?;
        }
        Ok(conn)
    }

    /// The directory of the open store file (what the SDK server reopens per call); None once closed.
    pub fn dir(&self) -> Option<PathBuf> {
        self.conn.as_ref()?.path().map(|p| {
            Path::new(p)
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_default()
        })
    }

    /// Closes the database: every later call fails.
    pub fn close(&mut self) {
        self.conn = None;
    }

    fn conn(&self) -> Result<&Connection> {
        self.conn
            .as_ref()
            .ok_or_else(|| anyhow!("the store is closed"))
    }

    /// Runs `f` in one write transaction (BEGIN IMMEDIATE), rolled back on an error.
    fn immediate<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let c = self.conn()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        match f(c) {
            Ok(v) => {
                c.execute_batch("COMMIT")?;
                Ok(v)
            }
            Err(e) => {
                let _ = c.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    fn total_bytes(&self) -> Result<i64> {
        Ok(self
            .conn()?
            .query_row("SELECT COALESCE(SUM(bytes),0) FROM outputs", [], |r| {
                r.get(0)
            })?)
    }

    fn drop_output(c: &Connection, id: &str) -> Result<()> {
        c.execute(
            "DELETE FROM chunks_words WHERE rowid IN (SELECT rowid FROM chunks WHERE output_id=?)",
            [id],
        )?;
        c.execute(
            "DELETE FROM chunks_frag WHERE rowid IN (SELECT rowid FROM chunks WHERE output_id=?)",
            [id],
        )?;
        c.execute("DELETE FROM chunks WHERE output_id=?", [id])?;
        c.execute("DELETE FROM outputs WHERE id=?", [id])?;
        Ok(())
    }

    fn ids(c: &Connection, sql: &str, args: impl rusqlite::Params) -> Result<Vec<String>> {
        Ok(c.prepare(sql)?
            .query_map(args, |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?)
    }

    /// Drops outputs and named rows past 7 days, then enforces the size cap, in transactions of at most 20 rows; `max_batches` stops early
    /// (a test hook for an interrupted run). Returns how many outputs went.
    pub fn cleanup(&self, now: i64, max_batches: Option<usize>) -> Result<usize> {
        let (mut removed, mut batches) = (0usize, 0usize);
        let more = |b: usize| max_batches.is_none_or(|m| b < m);
        // each batch is its own short transaction: a killed process keeps every finished batch and never holds the write lock for long
        while more(batches) {
            let n = self.immediate(|c| {
                let old = Self::ids(
                    c,
                    "SELECT id FROM outputs WHERE created_at < ? LIMIT ?",
                    params![now - STORE_KEEP_DAYS * DAY_MS, RETENTION_BATCH],
                )?;
                for id in &old {
                    Self::drop_output(c, id)?;
                }
                Ok(old.len())
            })?;
            if n == 0 {
                break;
            }
            removed += n;
            batches += 1;
        }
        while more(batches) && self.total_bytes()? > STORE_MAX_BYTES {
            let n = self.immediate(|c| {
                let oldest = Self::ids(
                    c,
                    "SELECT id FROM outputs ORDER BY created_at ASC, rowid ASC LIMIT ?",
                    [RETENTION_BATCH],
                )?;
                for id in &oldest {
                    Self::drop_output(c, id)?;
                }
                Ok(oldest.len())
            })?;
            if n == 0 {
                break;
            }
            removed += n;
            batches += 1;
        }
        for (table, col, days) in [
            ("usage_local", "created_at", USAGE_KEEP_DAYS),
            ("named", "updated_at", STORE_KEEP_DAYS),
        ] {
            let cutoff = now - days * DAY_MS;
            while more(batches) {
                let changes = self.conn()?.execute(&format!("DELETE FROM {table} WHERE rowid IN (SELECT rowid FROM {table} WHERE {col} < ? LIMIT ?)"), params![cutoff, RETENTION_BATCH * 25])?;
                if changes == 0 {
                    break;
                }
                batches += 1;
            }
        }
        Ok(removed)
    }

    /// Saves `value` (as JSON, each string leaf masked) under `name` for `project`. Fails on a bad name or a value over 1 MB.
    pub fn save(&self, project: &str, name: &str, value: &Value) -> Result<Saved> {
        if !valid_name(name) {
            bail!("tên phải dài 1-80 ký tự, chỉ gồm chữ, số, _ . -");
        }
        let json = serde_json::to_string(value)
            .map_err(|_| anyhow!("giá trị không chuyển được sang JSON"))?;
        if json.len() > NAMED_MAX_BYTES {
            bail!("giá trị quá lớn: tối đa 1 MB JSON");
        }
        let masked = serde_json::to_string(&mask_value(value, &[]))?;
        let bytes = masked.len();
        self.conn()?.execute(
            "INSERT INTO named(project, name, value, bytes, updated_at) VALUES (?,?,?,?,?) ON CONFLICT(project, name) DO UPDATE SET value=excluded.value, bytes=excluded.bytes, updated_at=excluded.updated_at",
            params![project_key(project), name, masked, bytes as i64, now_ms()],
        )?;
        Ok(Saved { bytes })
    }

    /// Named rows older than STORE_KEEP_DAYS are dropped when touched, so a long-running process never serves a stale one.
    fn drop_stale_named(&self) -> Result<()> {
        self.conn()?.execute(
            "DELETE FROM named WHERE updated_at < ?",
            [now_ms() - STORE_KEEP_DAYS * DAY_MS],
        )?;
        Ok(())
    }

    /// The saved value; None when absent. Fails if the stored text is not JSON (corrupt).
    pub fn load(&self, project: &str, name: &str) -> Result<Option<Value>> {
        self.drop_stale_named()?;
        let text: Option<String> = self
            .conn()?
            .query_row(
                "SELECT value FROM named WHERE project=? AND name=?",
                params![project_key(project), name],
                |r| r.get(0),
            )
            .optional()?;
        match text {
            None => Ok(None),
            Some(t) => serde_json::from_str(&t)
                .map(Some)
                .map_err(|_| anyhow!("kết quả đã lưu \"{name}\" bị hỏng, hãy lưu lại")),
        }
    }

    pub fn list(&self, project: &str) -> Result<Vec<NamedRow>> {
        self.drop_stale_named()?;
        let mut st = self.conn()?.prepare("SELECT name, bytes, updated_at FROM named WHERE project=? ORDER BY updated_at DESC, name ASC")?;
        let rows = st.query_map([project_key(project)], |r| {
            Ok(NamedRow {
                name: r.get(0)?,
                bytes: r.get(1)?,
                updated_at: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Masks the text and the label, cuts the text into chunks and stores them with their FTS rows.
    pub fn put(&self, o: &Put) -> Result<PutResult> {
        let masked = mask(o.text);
        // mask first, then cut: a cut inside a token would leave a fragment the masking rule no longer recognises
        let label = label_of(o.label);
        let pieces = chunk_text(&masked);
        let id = new_id()?;
        let bytes = masked.len();
        self.immediate(|c| {
            if o.kind.replaces() {
                for old in Self::ids(c, "SELECT id FROM outputs WHERE label=? AND kind=?", params![label, o.kind.as_str()])? {
                    Self::drop_output(c, &old)?;
                }
            }
            c.execute("INSERT INTO outputs(id, session, label, bytes, created_at, kind) VALUES (?,?,?,?,?,?)", params![id, o.session, label, bytes as i64, now_ms(), o.kind.as_str()])?;
            for (seq, text) in pieces.iter().enumerate() {
                c.prepare_cached("INSERT INTO chunks(output_id, seq, text) VALUES (?,?,?)")?.execute(params![id, seq as i64, text])?;
                let rid = c.last_insert_rowid();
                c.prepare_cached("INSERT INTO chunks_words(rowid, text) VALUES (?,?)")?.execute(params![rid, text])?;
                c.prepare_cached("INSERT INTO chunks_frag(rowid, text) VALUES (?,?)")?.execute(params![rid, text])?;
            }
            Ok(())
        })?;
        if self.total_bytes()? > STORE_MAX_BYTES {
            self.cleanup(now_ms(), None)?;
        }
        Ok(PutResult {
            id,
            bytes,
            chunks: pieces.len(),
        })
    }

    /// Chunks that match `q` (its words, or the whole text as a fragment), newest first, as many as fit in `max_bytes` of JSON; `next` is
    /// the cursor of the following page. Only a malformed FTS query counts as "no match": a busy, corrupt or closed store is an error.
    pub fn search(&self, q: &str, opts: &FindOpts) -> Result<FindResult> {
        static TERMS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}_]+").unwrap());
        static SYNTAX: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)fts5: syntax error|malformed MATCH|unterminated string|no such column|unknown special query").unwrap()
        });
        let none = || FindResult {
            hits: vec![],
            next: None,
        };
        let page_rows = opts.limit.unwrap_or(PAGE_ROWS).clamp(1, 100);
        let max_bytes = opts.max_bytes.unwrap_or(STORE_CHUNK_BYTES) as i64;
        let terms: Vec<&str> = TERMS.find_iter(q).map(|m| m.as_str()).collect();
        let mut matches: Vec<&str> = vec![];
        let mut params: Vec<Sql> = vec![];
        if !terms.is_empty() {
            matches.push("c.rowid IN (SELECT rowid FROM chunks_words WHERE chunks_words MATCH ?)");
            params.push(Sql::Text(
                terms.iter().map(|t| quote(t)).collect::<Vec<_>>().join(" "),
            ));
        }
        let raw = q.trim();
        if raw.chars().count() >= 3 {
            matches.push("c.rowid IN (SELECT rowid FROM chunks_frag WHERE chunks_frag MATCH ?)");
            params.push(Sql::Text(quote(raw)));
        }
        if matches.is_empty() {
            return Ok(none());
        }
        let mut sql = format!("SELECT c.rowid, c.output_id, o.label, c.seq, c.text FROM chunks c JOIN outputs o ON o.id = c.output_id WHERE ({})", matches.join(" OR "));
        if let Some(id) = &opts.id {
            sql += " AND c.output_id = ?";
            params.push(Sql::Text(id.clone()));
        }
        if let Some(ids) = &opts.ids {
            if ids.is_empty() {
                return Ok(none());
            }
            sql += &format!(" AND c.output_id IN ({})", vec!["?"; ids.len()].join(","));
            params.extend(ids.iter().map(|i| Sql::Text(i.clone())));
        }
        if let Some(cursor) = opts
            .cursor
            .as_deref()
            .and_then(|c| c.trim().parse::<f64>().ok())
            .filter(|c| c.is_finite())
        {
            sql += " AND c.rowid < ?";
            params.push(Sql::Real(cursor));
        }
        sql += &format!(" ORDER BY c.rowid DESC LIMIT {}", page_rows + 1);
        let conn = self.conn()?;
        let rows: Vec<(i64, StoreHit)> = match conn.prepare(&sql).and_then(|mut st| {
            st.query_map(params_from_iter(params.iter()), |r| {
                Ok((
                    r.get(0)?,
                    StoreHit {
                        id: r.get(1)?,
                        label: r.get(2)?,
                        seq: r.get(3)?,
                        text: r.get(4)?,
                    },
                ))
            })
            .and_then(|m| m.collect())
        }) {
            Ok(rows) => rows,
            Err(e) if SYNTAX.is_match(&e.to_string()) => return Ok(none()),
            Err(e) => return Err(e.into()),
        };
        #[derive(Serialize)]
        struct Wire<'a> {
            hits: Vec<&'a StoreHit>,
            #[serde(skip_serializing_if = "Option::is_none")]
            next: Option<&'a str>,
        }
        let size = |hits: &[StoreHit], extra: Option<&StoreHit>, next: Option<&str>| -> i64 {
            let wire = Wire {
                hits: hits.iter().chain(extra).collect(),
                next,
            };
            serde_json::to_string(&wire).map_or(0, |s| s.len() as i64)
        };
        let mut hits: Vec<StoreHit> = vec![];
        let (mut last, mut more) = (0i64, false);
        for (i, (rid, row)) in rows.iter().enumerate() {
            if i == page_rows {
                more = true;
                break;
            }
            let mut hit = row.clone();
            // leave room for a cursor in case more rows follow
            let probe = rid.to_string();
            if size(&hits, Some(&hit), Some(&probe)) > max_bytes {
                let blank = StoreHit {
                    text: String::new(),
                    ..hit.clone()
                };
                let room = max_bytes - size(&hits, Some(&blank), Some(&probe));
                if !hits.is_empty() && room < 64 {
                    more = true;
                    break;
                }
                let base = hit.clone();
                hit.text = clip_around(&row.text, q, room, |t| {
                    size(
                        &hits,
                        Some(&StoreHit {
                            text: t.to_string(),
                            ..base.clone()
                        }),
                        Some(&probe),
                    ) <= max_bytes
                });
                hits.push(hit);
                last = *rid;
                more = i < rows.len() - 1;
                break;
            }
            hits.push(hit);
            last = *rid;
        }
        Ok(if more && !hits.is_empty() {
            FindResult {
                hits,
                next: Some(last.to_string()),
            }
        } else {
            FindResult { hits, next: None }
        })
    }

    /// Chunk `seq` of output `id`.
    pub fn get(&self, id: &str, seq: i64) -> Result<Option<String>> {
        Ok(self
            .conn()?
            .query_row(
                "SELECT text FROM chunks WHERE output_id=? AND seq=?",
                params![id, seq],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn record_usage(&self, session: &str, tool: &str, served: i64, source: i64) -> Result<()> {
        self.conn()?.execute(
            "INSERT INTO usage_local(session, tool, served, source, created_at) VALUES (?,?,?,?,?)",
            params![session, tool, served, source, now_ms()],
        )?;
        Ok(())
    }

    pub fn usage_since(&self, since_ms: i64, session: Option<&str>) -> Result<Vec<UsageRow>> {
        let sql = format!(
            "SELECT tool, COUNT(*) AS calls, SUM(served) AS served, SUM(source) AS source FROM usage_local WHERE created_at >= ?{} GROUP BY tool ORDER BY tool",
            if session.is_some() { " AND session = ?" } else { "" }
        );
        let mut st = self.conn()?.prepare(&sql)?;
        let map = |r: &rusqlite::Row| {
            Ok(UsageRow {
                tool: r.get(0)?,
                calls: r.get(1)?,
                served: r.get(2)?,
                source: r.get(3)?,
            })
        };
        let rows = match session {
            Some(s) => st
                .query_map(params![since_ms, s], map)?
                .collect::<rusqlite::Result<Vec<_>>>()?,
            None => st
                .query_map(params![since_ms], map)?
                .collect::<rusqlite::Result<Vec<_>>>()?,
        };
        Ok(rows)
    }

    pub fn set_current_session(&self, repo_root: &str, session: &str) -> Result<()> {
        self.conn()?.execute(
            "INSERT INTO current_session(repo, session, updated_at) VALUES (?,?,?) ON CONFLICT(repo) DO UPDATE SET session=excluded.session, updated_at=excluded.updated_at",
            params![repo_root, session, now_ms()],
        )?;
        Ok(())
    }

    pub fn current_session(&self, repo_root: &str) -> Result<Option<String>> {
        Ok(self
            .conn()?
            .query_row(
                "SELECT session FROM current_session WHERE repo=?",
                [repo_root],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Removes outputs by session, by label or all; only a full purge clears named results (they belong to a project, not a session).
    /// Returns how many outputs went.
    pub fn purge(&self, scope: Purge) -> Result<usize> {
        self.immediate(|c| {
            let ids = match &scope {
                Purge::All => Self::ids(c, "SELECT id FROM outputs", [])?,
                Purge::Session(s) => Self::ids(c, "SELECT id FROM outputs WHERE session=?", [s])?,
                Purge::Label(l) => Self::ids(c, "SELECT id FROM outputs WHERE label=?", [l])?,
            };
            for id in &ids {
                Self::drop_output(c, id)?;
            }
            if scope == Purge::All {
                c.execute("DELETE FROM named", [])?;
            }
            Ok(ids.len())
        })
    }

    pub fn stats(&self) -> Result<Stats> {
        let c = self.conn()?;
        let mut by_kind = BTreeMap::new();
        for r in c
            .prepare("SELECT COALESCE(kind,'exec') AS kind, COUNT(*) AS n FROM outputs GROUP BY 1")?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        {
            let (kind, n) = r?;
            by_kind.insert(kind, n);
        }
        let (outputs, bytes) = c.query_row(
            "SELECT COUNT(*), COALESCE(SUM(bytes),0) FROM outputs",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(Stats {
            outputs,
            bytes,
            by_kind,
        })
    }
}
