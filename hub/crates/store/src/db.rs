//! `Store`: one writer connection behind a mutex plus a small pool of read connections (WAL lets them run beside the writer).
use crate::schema::{SCHEMA, SCHEMA_VERSION};
use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::sync::atomic::AtomicI64;
use std::sync::{Mutex, TryLockError};

/// A write that was not worth waiting for (a log line); it runs when the writer is next free.
type Deferred = Box<dyn FnOnce(&mut Connection) -> Result<()> + Send>;

const READ_POOL: usize = 4;
const BUSY_TIMEOUT_MS: u32 = 5000;

pub struct Store {
    writer: Mutex<Connection>,
    /// Empty for an in-memory store (each connection would be its own database): reads then use the writer.
    readers: Vec<Mutex<Connection>>,
    /// When the session log was last purged on a read or a write (epoch ms): the purge runs at most once an hour per store.
    pub(crate) last_purge: AtomicI64,
    deferred: Mutex<Vec<Deferred>>,
}

fn configure(c: &Connection) -> Result<()> {
    c.pragma_update(None, "foreign_keys", "ON")?;
    c.busy_timeout(std::time::Duration::from_millis(BUSY_TIMEOUT_MS as u64))?;
    Ok(())
}

impl Store {
    /// Opens (creating the file, its parent directories and the schema when missing); safe on an existing file.
    pub fn open(path: &Path) -> Result<Store> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        let mut writer =
            Connection::open(path).with_context(|| format!("open {}", path.display()))?;
        configure(&writer)?;
        writer.pragma_update(None, "journal_mode", "WAL")?;
        init_schema(&writer)?;
        // Items stored before their search text was written become searchable; records past the retention window go. A Bun file not
        // migrated yet is left alone: the migration copies its chunks and the session log as they are.
        let version: i64 = writer.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let mut purged_at = 0;
        if version == SCHEMA_VERSION {
            crate::knowledge::ensure_knowledge_chunks(&mut writer, None)?;
            crate::feature_search::ensure_feature_search(&mut writer)?;
            crate::sessions::on_open(&mut writer)?;
            purged_at = crate::sessions::now_ms(); // the open purged: the first read need not take the writer for it
        }
        let mut readers = Vec::with_capacity(READ_POOL);
        for _ in 0..READ_POOL {
            let c = Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            configure(&c)?;
            readers.push(Mutex::new(c));
        }
        Ok(Store {
            writer: Mutex::new(writer),
            readers,
            last_purge: AtomicI64::new(purged_at),
            deferred: Mutex::new(Vec::new()),
        })
    }

    pub fn open_memory() -> Result<Store> {
        let writer = Connection::open_in_memory()?;
        configure(&writer)?;
        init_schema(&writer)?;
        Ok(Store {
            writer: Mutex::new(writer),
            readers: Vec::new(),
            last_purge: AtomicI64::new(0),
            deferred: Mutex::new(Vec::new()),
        })
    }

    /// Runs `f` on the single writer connection.
    pub fn write<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let out = {
            let mut c = self.writer.lock().unwrap_or_else(|e| e.into_inner());
            self.run_deferred(&mut c);
            let out = f(&mut c);
            self.run_deferred(&mut c); // what was left to wait while `f` held the writer (an ingest) goes in at once
            out
        };
        self.flush_stranded(); // a line parked after that last drain, before the guard went
        out
    }

    /// Like `write`, but never waits for the writer: when another write holds it (a long ingest), `f` is left to run as soon as it is free.
    /// For lines of a log, which no reply may wait for. An error of `f` is printed (its kind only), not returned.
    pub fn write_or_defer(&self, f: impl FnOnce(&mut Connection) -> Result<()> + Send + 'static) {
        self.deferred
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Box::new(f));
        self.flush_stranded();
    }

    /// Runs what is parked if the writer is free; when it is busy the holder runs it after it lets go (every holder calls this after its
    /// guard is dropped, and re-checks the queue, so a line parked in the last moment of a hold is not left for the next write).
    fn flush_stranded(&self) {
        loop {
            if self
                .deferred
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty()
            {
                return;
            }
            match self.writer.try_lock() {
                Ok(mut c) => self.run_deferred(&mut c),
                Err(TryLockError::Poisoned(p)) => self.run_deferred(&mut p.into_inner()),
                Err(TryLockError::WouldBlock) => return,
            }
        }
    }

    /// Runs the parked lines on `c`. A panic in one of them is caught: it must not poison the writer of an unrelated write.
    fn run_deferred(&self, c: &mut Connection) {
        let batch: Vec<Deferred> =
            std::mem::take(&mut *self.deferred.lock().unwrap_or_else(|e| e.into_inner()));
        for f in batch {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(c))) {
                Ok(Ok(())) => {}
                Ok(Err(e)) => eprintln!("deferred write: {e:#}"),
                Err(_) => eprintln!("deferred write: panicked"),
            }
        }
    }

    /// Runs `f` on a pooled read connection (the first one free, else waits on the first).
    pub fn read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        if self.readers.is_empty() {
            let c = self.writer.lock().unwrap_or_else(|e| e.into_inner());
            return f(&c);
        }
        for r in &self.readers {
            if let Ok(c) = r.try_lock() {
                return f(&c);
            }
        }
        let c = self.readers[0].lock().unwrap_or_else(|e| e.into_inner());
        f(&c)
    }
}

/// A file made before the kind-scoped search tables existed: fills them from the all-kinds tables.
fn backfill_kind_tables(c: &Connection) -> Result<()> {
    // One transaction: an interrupted open leaves the tables empty (and the next open backfills again), never half filled.
    let done = c.execute_batch(
        "BEGIN IMMEDIATE;
         INSERT INTO symbol_fts(rowid, name, qualified, text) SELECT f.rowid, f.name, f.qualified, f.text FROM node_fts f JOIN node n ON n.id = f.rowid
           WHERE n.kind = 'symbol' AND substr(n.key, 1, 10) <> 'discovery:' AND json_extract(n.attrs, '$.signature') IS NOT NULL;
         INSERT INTO feature_fts(rowid, name, qualified, text) SELECT f.rowid, f.name, f.qualified, f.text FROM node_fts f JOIN node n ON n.id = f.rowid
           WHERE n.kind = 'feature' AND substr(n.key, 1, 10) <> 'discovery:';
         INSERT INTO path_trigram(rowid, text) SELECT n.id, CASE n.kind WHEN 'file' THEN t.file ELSE t.name END FROM node_trigram t JOIN node n ON n.id = t.rowid
           WHERE substr(n.key, 1, 10) <> 'discovery:' AND (n.kind = 'file' OR (n.kind = 'symbol' AND json_extract(n.attrs, '$.signature') IS NOT NULL));
         COMMIT;",
    );
    if done.is_err() {
        let _ = c.execute_batch("ROLLBACK");
    }
    Ok(done?)
}

fn add_column_if_missing(c: &Connection, table: &str, column: &str, ddl: &str) -> Result<()> {
    let has: bool = c.query_row(
        &format!("SELECT count(*) > 0 FROM pragma_table_info('{table}') WHERE name = ?1"),
        [column],
        |r| r.get(0),
    )?;
    if !has {
        c.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {ddl}"))?;
    }
    Ok(())
}

/// A file that already has tables (a Bun hub) keeps its `user_version`: migrating its data is the migration's job, which then sets it.
fn init_schema(c: &Connection) -> Result<()> {
    let fresh: bool = c.query_row("SELECT count(*) = 0 FROM sqlite_master", [], |r| r.get(0))?;
    let had_kind_tables: bool = c.query_row(
        "SELECT count(*) > 0 FROM sqlite_master WHERE name = 'symbol_fts'",
        [],
        |r| r.get(0),
    )?;
    c.execute_batch(SCHEMA)?;
    if !had_kind_tables && !fresh {
        backfill_kind_tables(c)?;
    }
    // A file whose `chunk` table was created before `origin` existed: CREATE TABLE IF NOT EXISTS left the old shape.
    add_column_if_missing(c, "chunk", "origin", "TEXT NOT NULL DEFAULT 'document'")?;
    add_column_if_missing(c, "chunk", "submission_id", "INTEGER")?;
    c.execute_batch("CREATE INDEX IF NOT EXISTS idx_chunk_submission ON chunk(submission_id)")?;
    // Only knowledge chunks are indexed, so the index stays small; see knowledge::KNOWLEDGE_GAP_SQL.
    c.execute_batch("CREATE INDEX IF NOT EXISTS idx_chunk_knowledge ON chunk(rsk, file) WHERE origin = 'knowledge'")?;
    // Every ingest replaces and reads the chunks of one repo-branch: without this each did a full scan of chunk (45 s on a 208k-chunk hub).
    c.execute_batch("CREATE INDEX IF NOT EXISTS idx_chunk_rsk ON chunk(rsk)")?;
    add_column_if_missing(c, "community", "attrs", "TEXT")?;
    if fresh {
        c.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    }
    Ok(())
}

/// What is still parked when the store goes (the server stops) is written now, if it can be.
impl Drop for Store {
    fn drop(&mut self) {
        let mut c = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        self.run_deferred(&mut c);
    }
}
