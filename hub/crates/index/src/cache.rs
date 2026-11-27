//! Content-addressed cache of per-file parse results, under `<workdir>/cache/`. Port of engine/cache.ts.
//!
//! An entry is keyed by the engine version, the kind of parse, the path and the content: a parse result
//! carries the path in its symbol ids, so the same text at two paths does not share an entry.

use crate::csharp::{parse_csharp, CsFile};
use crate::lang::LangSpec;
use crate::tags::{extract, FileFacts, SkipReason};
use crate::typescript::{parse_ts, TsFile};
use anyhow::{Context, Result};
use serde::de::DeserializeOwned;
use serde::Serialize;
use sha1::{Digest, Sha1};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

pub struct ParseCache {
    dir: PathBuf,
    engine_version: String,
    bypass: bool,
    hits: AtomicUsize,
    misses: AtomicUsize,
    live: Mutex<HashSet<String>>,
}

impl ParseCache {
    /// The cache under `workdir`; with `bypass` every file is parsed again (and the entry rewritten).
    pub fn open(workdir: &Path, engine_version: &str, bypass: bool) -> Result<Self> {
        let dir = workdir.join("cache");
        std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
        Ok(ParseCache { dir, engine_version: engine_version.into(), bypass, hits: 0.into(), misses: 0.into(), live: Mutex::default() })
    }

    /// Files answered from the cache so far.
    pub fn hits(&self) -> usize {
        self.hits.load(Ordering::Relaxed)
    }

    /// Files parsed (not found in the cache, or bypassed) so far.
    pub fn misses(&self) -> usize {
        self.misses.load(Ordering::Relaxed)
    }

    pub fn csharp(&self, path: &str, src: &str) -> CsFile {
        self.cached("cs", path, src.as_bytes(), || parse_csharp(path, src))
    }

    pub fn typescript(&self, path: &str, src: &str) -> TsFile {
        self.cached("ts", path, src.as_bytes(), || parse_ts(path, src))
    }

    pub fn generic(&self, lang: &LangSpec, path: &str, bytes: &[u8]) -> Result<FileFacts, SkipReason> {
        self.cached(lang.id, path, bytes, || extract(lang, path, bytes))
    }

    fn cached<T: Serialize + DeserializeOwned>(&self, kind: &str, path: &str, content: &[u8], parse: impl FnOnce() -> T) -> T {
        let mut sha = Sha1::new();
        for part in [self.engine_version.as_bytes(), kind.as_bytes(), path.as_bytes(), content] {
            sha.update(part);
            sha.update([0]);
        }
        let name = format!("{}.json", sha.finalize().iter().map(|b| format!("{b:02x}")).collect::<String>());
        let file = self.dir.join(&name);
        self.live.lock().unwrap_or_else(|e| e.into_inner()).insert(name);
        if !self.bypass {
            // a missing or unreadable entry means: parse again
            if let Some(hit) = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
                self.hits.fetch_add(1, Ordering::Relaxed);
                return hit;
            }
        }
        let parsed = parse();
        self.misses.fetch_add(1, Ordering::Relaxed);
        if let Ok(json) = serde_json::to_vec(&parsed) {
            let _ = std::fs::write(&file, json); // a full disk costs only the next run a reparse
        }
        parsed
    }

    /// Drops the entries of deleted files and older contents: a finished run touched every live one.
    pub fn prune(&self) {
        let live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return };
        for entry in entries.flatten() {
            if !live.contains(entry.file_name().to_string_lossy().as_ref()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}
