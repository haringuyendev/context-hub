//! One-time migration of a Bun hub (user_version 1 or unset) to the unified schema: back up, keep the user tables,
//! move the discovery graph (fs_*) into node/edge/community, drop every other derived table, then re-ingest the
//! current code-index submission of each repo_state through [Reingest] (the real ingest plugs in with Task 11).
use crate::db::Store;
use crate::schema::SCHEMA_VERSION;
use anyhow::{bail, Context, Result};
use rusqlite::{Connection, ErrorCode, Transaction};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Tables that hold user data; the migration leaves them as they are.
const USER_TABLES: [&str; 14] = [
    "users", "projects", "submissions", "repo_state", "repos", "tool_log", "usage", "work_notes", "note_refs", "knowledge", "session",
    "session_record", "session_record_fts", "candidate",
];

/// Derived Bun tables (and their FTS tables), replaced by node/edge/community/summary/chunk and the *_fts tables.
const DERIVED_TABLES: [&str; 37] = [
    "features", "endpoints", "handlers", "services", "entities", "migrations", "reports", "tests", "symbols", "calls", "commits", "files",
    "chunks", "feature_search", "chunks_fts", "features_fts", "symbols_fts", "paths_fts", "commits_fts", "feature_search_fts", "g_file",
    "g_symbol", "g_edge", "g_route", "g_entity", "g_flow", "g_flow_step", "g_unresolved", "g_contract", "g_link", "g_symbol_fts", "fs_meta",
    "fs_community", "fs_node", "fs_edge", "fs_node_fts", "fs_node_trigram",
];

/// Re-reads one stored payload into the new graph tables.
pub trait Reingest {
    fn reingest(&self, store: &Store, submission_id: i64, payload: &Path) -> Result<()>;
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
    let probe = Connection::open(&db_path).with_context(|| format!("open {}", db_path.display()))?;
    ensure_not_in_use(&probe)?;
    let version: i64 = probe.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version >= SCHEMA_VERSION {
        return Ok(MigrateReport::default());
    }
    let backup = back_up(&probe, data_dir)?;
    drop(probe);

    let store = Store::open(&db_path)?;
    let (kept_tables, discovery_nodes) = store.write(|c| {
        let tx = c.transaction()?;
        let nodes = convert_discovery(&tx)?;
        for t in DERIVED_TABLES {
            tx.execute_batch(&format!("DROP TABLE IF EXISTS {t}"))?;
        }
        let kept = kept_user_tables(&tx)?;
        tx.commit()?;
        Ok((kept, nodes))
    })?;

    let mut reingested = 0;
    for (id, payload) in current_payloads(&store)? {
        reingest.reingest(&store, id, &data_dir.join(payload)).with_context(|| format!("re-ingest submission {id}"))?;
        reingested += 1;
    }
    // Last, so a failed re-ingest leaves the file at its old version and the migration can be run again.
    store.write(|c| Ok(c.pragma_update(None, "user_version", SCHEMA_VERSION)?))?;
    Ok(MigrateReport { kept_tables, discovery_nodes, reingested, backup })
}

/// A Bun server holds write locks while it works; taking (and at once releasing) the write lock with no wait shows it.
fn ensure_not_in_use(c: &Connection) -> Result<()> {
    c.busy_timeout(Duration::ZERO)?;
    match c.execute_batch("BEGIN IMMEDIATE; ROLLBACK;") {
        Ok(()) => Ok(()),
        Err(rusqlite::Error::SqliteFailure(e, _)) if matches!(e.code, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => {
            bail!("hub.sqlite đang được dùng: dừng server Bun rồi chạy lại")
        }
        Err(e) => Err(e.into()),
    }
}

/// Copies the database to "<data>/backup-<timestamp>/hub.sqlite" with VACUUM INTO; returns the directory.
fn back_up(c: &Connection, data_dir: &Path) -> Result<PathBuf> {
    let stamp: String = c.query_row("SELECT strftime('%Y%m%dT%H%M%SZ','now')", [], |r| r.get(0))?;
    let dir = data_dir.join(format!("backup-{stamp}"));
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let file = dir.join("hub.sqlite");
    c.execute("VACUUM INTO ?1", [file.to_string_lossy().as_ref()]).with_context(|| format!("back up to {}", file.display()))?;
    Ok(dir)
}

fn table_exists(tx: &Transaction, name: &str) -> Result<bool> {
    Ok(tx.query_row("SELECT count(*) > 0 FROM sqlite_master WHERE name = ?1", [name], |r| r.get(0))?)
}

fn kept_user_tables(tx: &Transaction) -> Result<Vec<String>> {
    let mut kept = Vec::new();
    for t in USER_TABLES {
        if table_exists(tx, t)? {
            kept.push(t.to_string());
        }
    }
    Ok(kept)
}

/// Moves the newest fs_* graph of each repo state into node/edge/community. node.attrs carries
/// {"origin":"discovery","community":<community.id>,"degree":n}; the FTS rows are written with rowid = node.id.
fn convert_discovery(tx: &Transaction) -> Result<usize> {
    if !table_exists(tx, "fs_node")? {
        return Ok(0);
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
    for (rsk, sub) in newest {
        let mut community_ids: HashMap<i64, i64> = HashMap::new();
        let communities: Vec<(i64, String, i64)> = {
            let mut q = tx.prepare("SELECT community_id, label, node_count FROM fs_community WHERE submission_id = ?1 ORDER BY community_id")?;
            let rows = q.query_map([sub], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for (old, label, size) in communities {
            tx.execute("INSERT INTO community(rsk, level, label, size) VALUES (?1, 0, ?2, ?3)", rusqlite::params![rsk, label, size])?;
            community_ids.insert(old, tx.last_insert_rowid());
        }

        let mut node_ids: HashMap<String, i64> = HashMap::new();
        let mut q = tx.prepare("SELECT node_id, label, file, line, kind, community_id, degree, search_text FROM fs_node WHERE submission_id = ?1 ORDER BY id")?;
        let mut rows = q.query([sub])?;
        while let Some(r) = rows.next()? {
            let (key, label, file): (String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
            let (line, kind, community, degree, search_text): (i64, String, i64, i64, String) = (r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?);
            let attrs = serde_json::json!({
                "origin": "discovery",
                "community": community_ids.get(&community),
                "degree": degree,
            });
            tx.execute(
                "INSERT INTO node(rsk, kind, key, name, file, line, attrs) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![rsk, kind, key, label, file, line, attrs.to_string()],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute("INSERT INTO node_fts(rowid, name, qualified, text) VALUES (?1, ?2, '', ?3)", rusqlite::params![id, label, search_text])?;
            tx.execute("INSERT INTO node_trigram(rowid, name, file) VALUES (?1, ?2, ?3)", rusqlite::params![id, label, file])?;
            node_ids.insert(key, id);
            total += 1;
        }

        let mut q = tx.prepare("SELECT src, dst, relation, confidence, weight FROM fs_edge WHERE submission_id = ?1")?;
        let mut rows = q.query([sub])?;
        while let Some(r) = rows.next()? {
            let (src, dst): (String, String) = (r.get(0)?, r.get(1)?);
            let (Some(a), Some(b)) = (node_ids.get(&src), node_ids.get(&dst)) else { continue };
            tx.execute(
                "INSERT OR IGNORE INTO edge(src, dst, kind, confidence, weight) VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![a, b, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, f64>(4)?],
            )?;
        }
    }
    Ok(total)
}

/// The submission each repo_state points at, with its payload folder relative to the data dir.
/// Discovery submissions have no payload file (their graph came from fs_*), so they do not appear.
fn current_payloads(store: &Store) -> Result<Vec<(i64, String)>> {
    store.read(|c| {
        let mut q = c.prepare(
            "SELECT s.id, s.payload_path FROM repo_state rs JOIN submissions s ON s.id = rs.submission_id
             WHERE s.kind = 'code-index' AND s.payload_path IS NOT NULL ORDER BY rs.project_id, rs.repo, rs.branch",
        )?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}
