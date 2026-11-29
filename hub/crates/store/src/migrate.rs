//! One-time migration of a Bun hub (user_version 1 or unset) to the unified schema: back up, keep the user tables,
//! move the discovery graph (fs_*) into node/edge/community, drop every other derived table, then re-ingest the
//! current code-index submission of each repo_state through [Reingest] ([IngestReingest] is the real one).
use crate::db::Store;
use crate::ingest::{ingest_index_with, IngestOptions};
use crate::schema::SCHEMA_VERSION;
use anyhow::{bail, Context, Result};
use ctxhub_core::format::IndexJson;
use rusqlite::{Connection, ErrorCode, Transaction};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Tables that hold user data; the migration leaves them as they are.
const USER_TABLES: [&str; 14] = [
    "users",
    "projects",
    "submissions",
    "repo_state",
    "repos",
    "tool_log",
    "usage",
    "work_notes",
    "note_refs",
    "knowledge",
    "session",
    "session_record",
    "session_record_fts",
    "candidate",
];

/// Derived Bun tables (and their FTS tables), replaced by node/edge/community/summary/chunk and the *_fts tables.
const DERIVED_TABLES: [&str; 37] = [
    "features",
    "endpoints",
    "handlers",
    "services",
    "entities",
    "migrations",
    "reports",
    "tests",
    "symbols",
    "calls",
    "commits",
    "files",
    "chunks",
    "feature_search",
    "chunks_fts",
    "features_fts",
    "symbols_fts",
    "paths_fts",
    "commits_fts",
    "feature_search_fts",
    "g_file",
    "g_symbol",
    "g_edge",
    "g_route",
    "g_entity",
    "g_flow",
    "g_flow_step",
    "g_unresolved",
    "g_contract",
    "g_link",
    "g_symbol_fts",
    "fs_meta",
    "fs_community",
    "fs_node",
    "fs_edge",
    "fs_node_fts",
    "fs_node_trigram",
];

/// Key prefix of nodes made from discovery (fs_node) rows: "discovery:<original node id>". Keeps them apart from ingested nodes in UNIQUE(rsk, kind, key).
pub const DISCOVERY_KEY_PREFIX: &str = "discovery:";

/// Re-reads one stored payload into the new graph tables.
pub trait Reingest {
    /// `skip_discovery` is true when the migration already converted the fs_* discovery graph of this submission's repo state
    /// into node/edge/community; the implementation must then not ingest the payload's `discovery_graph` again.
    /// Everything else in the payload is ingested as usual.
    fn reingest(
        &self,
        store: &Store,
        submission_id: i64,
        payload: &Path,
        skip_discovery: bool,
    ) -> Result<()>;
}

/// Reads "index.json.gz" and "summary.md" of a stored payload folder and ingests them (see [crate::ingest]). Rows of the
/// repo-branch are replaced, so a second run changes nothing; with `skip_discovery` the converted discovery nodes stay.
pub struct IngestReingest;

impl Reingest for IngestReingest {
    fn reingest(
        &self,
        store: &Store,
        submission_id: i64,
        payload: &Path,
        skip_discovery: bool,
    ) -> Result<()> {
        let gz = std::fs::read(payload.join("index.json.gz"))
            .with_context(|| format!("read {}", payload.join("index.json.gz").display()))?;
        let mut json = Vec::new();
        flate2::read::GzDecoder::new(gz.as_slice())
            .read_to_end(&mut json)
            .context("gunzip index.json.gz")?;
        let idx: IndexJson = serde_json::from_slice(&json).context("parse index.json")?;
        let summary = std::fs::read_to_string(payload.join("summary.md")).ok();
        let project_id: i64 = store.read(|c| {
            Ok(c.query_row(
                "SELECT project_id FROM submissions WHERE id = ?1",
                [submission_id],
                |r| r.get(0),
            )?)
        })?;
        ingest_index_with(
            store,
            project_id,
            submission_id,
            &idx,
            IngestOptions {
                skip_discovery,
                summary: summary.as_deref(),
            },
        )?;
        Ok(())
    }
}

/// What a run did; the default (empty) value means there was nothing to migrate.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct MigrateReport {
    /// User tables present in the file and left untouched.
    pub kept_tables: Vec<String>,
    /// Nodes created from the fs_node rows.
    pub discovery_nodes: usize,
    /// Submissions passed to [Reingest].
    pub reingested: usize,
    /// Note, document and knowledge chunks of the Bun hub whose submission no longer exists (a deleted submission leaves its chunks
    /// behind in Bun). They are not copied: nothing could find or open them, since a hit needs its submission.
    pub orphans_dropped: usize,
    /// Directory "<data>/backup-<timestamp>" holding the copy of hub.sqlite.
    pub backup: PathBuf,
}

/// Migrates "<data_dir>/hub.sqlite". Refuses while another process holds the database. A file already at
/// the current schema version (or no file) is a no-op.
pub fn migrate_from_bun(data_dir: &Path, reingest: &dyn Reingest) -> Result<MigrateReport> {
    let db_path = data_dir.join("hub.sqlite");
    if !db_path.exists() {
        return Ok(MigrateReport::default());
    }
    let probe =
        Connection::open(&db_path).with_context(|| format!("open {}", db_path.display()))?;
    ensure_not_in_use(&probe)?;
    let version: i64 = probe.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version >= SCHEMA_VERSION {
        return Ok(MigrateReport::default());
    }
    let kept_tables = present_user_tables(&probe)?;
    let backup = back_up(&probe, data_dir)?;
    drop(probe);

    let store = Store::open(&db_path)?;
    let (discovery_nodes, discovery_rsks, orphans_dropped) = store.write(|c| {
        let tx = c.transaction()?;
        let (nodes, rsks) = convert_discovery(&tx)?;
        let orphans = convert_chunks(&tx)?;
        for t in DERIVED_TABLES {
            tx.execute_batch(&format!("DROP TABLE IF EXISTS {t}"))?;
        }
        tx.commit()?;
        Ok((nodes, rsks, orphans))
    })?;

    // From the file, not only this run: a run again after a failed re-ingest finds fs_* gone, yet the graphs the first run converted
    // are in node and must not be replaced by the payload's older copy.
    let mut discovery_rsks = discovery_rsks;
    discovery_rsks.extend(store.read(|c| {
        let mut q =
            c.prepare("SELECT DISTINCT rsk FROM node WHERE substr(key, 1, 10) = 'discovery:'")?;
        let rows = q.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    })?);
    let mut reingested = 0;
    for (id, payload, rsk) in current_payloads(&store)? {
        reingest
            .reingest(
                &store,
                id,
                &data_dir.join(payload),
                discovery_rsks.contains(&rsk),
            )
            .with_context(|| format!("re-ingest submission {id}"))?;
        reingested += 1;
    }
    // Last, so a failed re-ingest leaves the file at its old version and the migration can be run again.
    store.write(|c| Ok(c.pragma_update(None, "user_version", SCHEMA_VERSION)?))?;
    Ok(MigrateReport {
        kept_tables,
        discovery_nodes,
        reingested,
        orphans_dropped,
        backup,
    })
}

/// The `user_version` of "<path>" when it is a hub that `ctxhub admin migrate` has not moved to the current schema yet (a Bun hub: tables
/// and a version below SCHEMA_VERSION, unset counts as 0); None for no file, an empty file or a migrated one. Opens the file read-only.
pub fn unmigrated_version(path: &Path) -> Result<Option<i64>> {
    if !path.exists() {
        return Ok(None);
    }
    let c = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("open {}", path.display()))?;
    let tables: i64 = c.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))?;
    let version: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    Ok((tables > 0 && version < SCHEMA_VERSION).then_some(version))
}

/// The refusal of a server asked to open an unmigrated hub: what it is and the command that fixes it.
pub fn unmigrated_message(path: &Path, version: i64) -> String {
    format!(
        "{} là hub Bun chưa chuyển sang schema mới (user_version {version}, cần {SCHEMA_VERSION}): dừng server Bun rồi chạy `ctxhub admin migrate` (cùng CTXHUB_DATA) trước khi chạy `ctxhub serve`",
        path.display()
    )
}

/// Best effort: the operator stops the Bun server first (runbook). A server that is mid-write holds the write lock, and
/// taking (then at once releasing) it with no wait shows that; an idle server is not detected.
fn ensure_not_in_use(c: &Connection) -> Result<()> {
    c.busy_timeout(Duration::ZERO)?;
    match c.execute_batch("BEGIN IMMEDIATE; ROLLBACK;") {
        Ok(()) => Ok(()),
        Err(rusqlite::Error::SqliteFailure(e, _))
            if matches!(e.code, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) =>
        {
            bail!("hub.sqlite đang được dùng: dừng server Bun rồi chạy lại")
        }
        Err(e) => Err(e.into()),
    }
}

/// Copies the database to "<data>/backup-<timestamp>/hub.sqlite" with VACUUM INTO; returns the directory.
fn back_up(c: &Connection, data_dir: &Path) -> Result<PathBuf> {
    let stamp: String = c.query_row("SELECT strftime('%Y%m%dT%H%M%S','now')", [], |r| r.get(0))?;
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_millis())
        .unwrap_or(0);
    let dir = data_dir.join(format!("backup-{stamp}{millis:03}Z"));
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let file = dir.join("hub.sqlite");
    c.execute("VACUUM INTO ?1", [file.to_string_lossy().as_ref()])
        .with_context(|| format!("back up to {}", file.display()))?;
    Ok(dir)
}

fn table_exists(tx: &Transaction, name: &str) -> Result<bool> {
    Ok(tx.query_row(
        "SELECT count(*) > 0 FROM sqlite_master WHERE name = ?1",
        [name],
        |r| r.get(0),
    )?)
}

/// The user tables that exist in the file as it came, before the new schema is added to it.
fn present_user_tables(c: &Connection) -> Result<Vec<String>> {
    let mut kept = Vec::new();
    for t in USER_TABLES {
        if c.query_row(
            "SELECT count(*) > 0 FROM sqlite_master WHERE name = ?1",
            [t],
            |r| r.get::<_, bool>(0),
        )? {
            kept.push(t.to_string());
        }
    }
    Ok(kept)
}

/// Moves the newest fs_* graph of each repo state into node/edge/community. node.attrs carries
/// {"origin":"discovery","community":<community.id>,"degree":n}, its key is DISCOVERY_KEY_PREFIX + the fs node id, and
/// community.attrs carries {"cohesion":x,"top_nodes":[..]}; the FTS rows are written with rowid = node.id.
/// Returns the node count and the rsk of every repo state that had a graph converted.
fn convert_discovery(tx: &Transaction) -> Result<(usize, HashSet<String>)> {
    if !table_exists(tx, "fs_node")? {
        return Ok((0, HashSet::new()));
    }
    let newest: Vec<(String, i64)> = {
        let mut q = tx.prepare(
            "SELECT s.project_id || '|' || s.repo || '|' || s.branch, max(n.submission_id)
             FROM (SELECT DISTINCT submission_id FROM fs_node) n JOIN submissions s ON s.id = n.submission_id
             GROUP BY 1 ORDER BY 1",
        )?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut total = 0;
    let converted: HashSet<String> = newest.iter().map(|(rsk, _)| rsk.clone()).collect();
    for (rsk, sub) in newest {
        let mut community_ids: HashMap<i64, i64> = HashMap::new();
        let communities: Vec<(i64, String, i64, f64, String)> = {
            let mut q = tx.prepare("SELECT community_id, label, node_count, cohesion, top_nodes_json FROM fs_community WHERE submission_id = ?1 ORDER BY community_id")?;
            let rows = q.query_map([sub], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (old, label, size, cohesion, top_nodes) in communities {
            let top_nodes: serde_json::Value =
                serde_json::from_str(&top_nodes).unwrap_or(serde_json::Value::Null);
            let attrs = serde_json::json!({ "cohesion": cohesion, "top_nodes": top_nodes });
            tx.execute(
                "INSERT INTO community(rsk, level, label, size, attrs) VALUES (?1, 0, ?2, ?3, ?4)",
                rusqlite::params![rsk, label, size, attrs.to_string()],
            )?;
            community_ids.insert(old, tx.last_insert_rowid());
        }

        let mut node_ids: HashMap<String, i64> = HashMap::new();
        let mut q = tx.prepare("SELECT node_id, label, file, line, kind, community_id, degree, search_text FROM fs_node WHERE submission_id = ?1 ORDER BY id")?;
        let mut rows = q.query([sub])?;
        while let Some(r) = rows.next()? {
            let (key, label, file): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
            let (line, kind, community, degree, search_text): (i64, String, i64, i64, String) =
                (r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?);
            let attrs = serde_json::json!({
                "origin": "discovery",
                "community": community_ids.get(&community),
                "degree": degree,
            });
            tx.execute(
                "INSERT INTO node(rsk, kind, key, name, file, line, attrs) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![rsk, kind, format!("{DISCOVERY_KEY_PREFIX}{key}"), label, file, line, attrs.to_string()],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO node_fts(rowid, name, qualified, text) VALUES (?1, ?2, '', ?3)",
                rusqlite::params![id, label, search_text],
            )?;
            tx.execute(
                "INSERT INTO node_trigram(rowid, name, file) VALUES (?1, ?2, ?3)",
                rusqlite::params![id, label, file],
            )?;
            node_ids.insert(key, id);
            total += 1;
        }

        let mut q = tx.prepare(
            "SELECT src, dst, relation, confidence, weight FROM fs_edge WHERE submission_id = ?1",
        )?;
        let mut rows = q.query([sub])?;
        while let Some(r) = rows.next()? {
            let (src, dst): (String, String) = (r.get(0)?, r.get(1)?);
            let (Some(a), Some(b)) = (node_ids.get(&src), node_ids.get(&dst)) else {
                continue;
            };
            tx.execute(
                "INSERT OR IGNORE INTO edge(src, dst, kind, confidence, weight) VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![a, b, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, f64>(4)?],
            )?;
        }
    }
    Ok((total, converted))
}

/// Copies the chunks no re-ingest brings back (knowledge, note, submitted documents) into chunk/chunk_fts, each keeping the submission that
/// brought it (the migration keeps submission ids), because search, recall and `hub_get` join on it and `delete_submission` clears by it.
/// rsk comes from the chunk's submission ("<project>|<repo>|<branch>"). A knowledge chunk is made as the write path makes it
/// (`knowledge.rs`): rsk "<project>|<scope>|" with an empty branch, file = the item's key, and only for the newest version of an item, so
/// a later supersede or retire replaces it and no item has two chunks. Chunks whose submission is gone are dropped; returns their number.
fn convert_chunks(tx: &Transaction) -> Result<usize> {
    if !table_exists(tx, "chunks")? {
        return Ok(0);
    }
    let orphans: usize = tx.query_row(
        "SELECT count(*) FROM chunks c WHERE c.origin NOT IN ('summary', 'repo-doc') AND NOT EXISTS (SELECT 1 FROM submissions s WHERE s.id = c.submission_id)",
        [],
        |r| r.get(0),
    )?;
    // A Rust server that opened the file before the migration may have written chunks (and their FTS rows) already: only the rows
    // inserted here get FTS rows.
    let before: i64 = tx.query_row("SELECT coalesce(max(id), 0) FROM chunk", [], |r| r.get(0))?;
    tx.execute(
        "INSERT INTO chunk(rsk, file, heading, text, features, line, origin, submission_id)
         SELECT c.project_id || '|' || s.repo || '|' || s.branch, c.file, c.heading, c.text, c.features_json, c.line, c.origin, c.submission_id
         FROM chunks c JOIN submissions s ON s.id = c.submission_id
         WHERE c.origin NOT IN ('summary', 'repo-doc', 'knowledge') ORDER BY c.id",
        [],
    )?;
    tx.execute(
        "INSERT INTO chunk(rsk, file, heading, text, features, line, origin, submission_id)
         SELECT k.project_id || '|' || k.repo || '|', k.key, c.heading, c.text, c.features_json, c.line, c.origin, c.submission_id
         FROM chunks c JOIN knowledge k ON k.submission_id = c.submission_id
         WHERE c.origin = 'knowledge'
           AND k.version = (SELECT max(m.version) FROM knowledge m WHERE m.project_id = k.project_id AND m.repo = k.repo AND m.key = k.key)
         ORDER BY c.id",
        [],
    )?;
    tx.execute(
        "INSERT INTO chunk_fts(rowid, text, heading) SELECT id, text, heading FROM chunk WHERE id > ?1",
        [before],
    )?;
    Ok(orphans)
}

/// The submission each repo_state points at, with its payload folder relative to the data dir.
/// Discovery submissions have no payload file (their graph came from fs_*), so they do not appear.
fn current_payloads(store: &Store) -> Result<Vec<(i64, String, String)>> {
    store.read(|c| {
        let mut q = c.prepare(
            "SELECT s.id, s.payload_path, rs.project_id || '|' || rs.repo || '|' || rs.branch FROM repo_state rs JOIN submissions s ON s.id = rs.submission_id
             WHERE s.kind = 'code-index' AND s.payload_path IS NOT NULL ORDER BY rs.project_id, rs.repo, rs.branch",
        )?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}
