//! Content-addressed cache of per-file parse results, under `<workdir>/cache/`. Port of engine/cache.ts.
//!
//! C# entries are stored path-free (parsed as file "", the real path put back on read, as engine/cache.ts
//! does), so identical content at two paths, or a moved file, shares one entry. TS/JS and the other
//! languages embed the path in more places, so their key includes it. Entries are never deleted (as in TS):
//! `CTXHUB_WORKDIR` may be shared by several repos.

use crate::csharp::{parse_csharp, CsFile};
use crate::lang::LangSpec;
use crate::tags::{extract, FileFacts, SkipReason};
use crate::typescript::{parse_ts, TsFile};
use anyhow::{Context, Result};
use serde::de::DeserializeOwned;
use serde::Serialize;
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Bumped when a framework layer changes what facts it needs from the parse (part of every cache key).
pub const FRAMEWORK_LAYER_VERSION: &str = "fw4";

/// Hash of the inputs that shape cached facts besides file content: the query texts (every language's
/// tags.scm) and the framework-layer version. Query or layer changes therefore invalidate cached facts.
pub fn query_hash(queries: &[&str], framework_version: &str) -> String {
    let mut sha = Sha1::new();
    for q in queries {
        sha.update((q.len() as u64).to_le_bytes());
        sha.update(q.as_bytes());
    }
    sha.update(framework_version.as_bytes());
    sha.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// File name of the cache entry for one parse result.
pub fn cache_key(
    engine_version: &str,
    query_hash: &str,
    kind: &str,
    path: Option<&str>,
    content: &[u8],
) -> String {
    let mut sha = Sha1::new();
    for part in [
        engine_version.as_bytes(),
        query_hash.as_bytes(),
        kind.as_bytes(),
        path.unwrap_or("").as_bytes(),
        content,
    ] {
        sha.update(part);
        sha.update([0]);
    }
    format!(
        "{}.json",
        sha.finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}

pub struct ParseCache {
    dir: PathBuf,
    engine_version: String,
    queries: String,
    bypass: bool,
    hits: AtomicUsize,
    misses: AtomicUsize,
    cs_parsed: AtomicUsize,
}

impl ParseCache {
    /// The cache under `workdir`; with `bypass` every file is parsed again (and the entry rewritten).
    pub fn open(workdir: &Path, engine_version: &str, bypass: bool) -> Result<Self> {
        let dir = workdir.join("cache");
        ctxhub_core::config::make_workdir(workdir)
            .and_then(|()| std::fs::create_dir_all(&dir))
            .with_context(|| format!("cannot create {}", dir.display()))?;
        let texts: Vec<&str> = crate::lang::all().iter().map(|l| l.tags_query).collect();
        let queries = query_hash(&texts, FRAMEWORK_LAYER_VERSION);
        Ok(ParseCache {
            dir,
            engine_version: engine_version.into(),
            queries,
            bypass,
            hits: 0.into(),
            misses: 0.into(),
            cs_parsed: 0.into(),
        })
    }

    /// Files answered from the cache so far.
    pub fn hits(&self) -> usize {
        self.hits.load(Ordering::Relaxed)
    }

    /// Files parsed (not found in the cache, or bypassed) so far.
    pub fn misses(&self) -> usize {
        self.misses.load(Ordering::Relaxed)
    }

    /// C# files parsed (not answered from the cache) so far: the count `engine/cache.ts` calls `parsed`.
    pub fn csharp_parsed(&self) -> usize {
        self.cs_parsed.load(Ordering::Relaxed)
    }

    pub fn csharp(&self, path: &str, src: &str) -> CsFile {
        let mut file = self.cached("cs", None, src.as_bytes(), || {
            self.cs_parsed.fetch_add(1, Ordering::Relaxed);
            parse_csharp("", src)
        });
        place_at(&mut file, path);
        file
    }

    pub fn typescript(&self, path: &str, src: &str) -> TsFile {
        self.cached("ts", Some(path), src.as_bytes(), || parse_ts(path, src))
    }

    pub fn generic(
        &self,
        lang: &LangSpec,
        path: &str,
        bytes: &[u8],
    ) -> Result<FileFacts, SkipReason> {
        self.cached(lang.id, Some(path), bytes, || extract(lang, path, bytes))
    }

    fn cached<T: Serialize + DeserializeOwned>(
        &self,
        kind: &str,
        path: Option<&str>,
        content: &[u8],
        parse: impl FnOnce() -> T,
    ) -> T {
        let name = cache_key(&self.engine_version, &self.queries, kind, path, content);
        let file = self.dir.join(&name);
        if !self.bypass {
            // a missing or unreadable entry means: parse again
            if let Some(hit) = std::fs::read(&file)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
            {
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
}

/// Puts the real path into a result parsed as file "".
fn place_at(f: &mut CsFile, path: &str) {
    for s in f.symbols.iter_mut() {
        s.id.insert_str(0, path);
        s.loc.file = path.to_string();
    }
    for c in f.raw_calls.iter_mut() {
        c.from.insert_str(0, path);
        c.loc.file = path.to_string();
    }
    if let Some(w) = f.warning.as_mut() {
        w.file = path.to_string();
    }
}
