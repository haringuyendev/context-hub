//! The submission wrappers of the hub: a code index (ancestry, payload files, pruning, engine major, secrets), a spec document and a
//! session note. Each validates first, then in one transaction records the submission row, writes the payload files and the rows.
//! Mirrors ingestCodeIndex, ingestDocument and ingestSessionNote of src/ingest.ts. Failures are `HttpError`s (the status a
//! server answers with; mapping them is the server's job): 404 project_not_found, 422 invalid_index | engine_version_mismatch |
//! secret_found | unsupported | invalid_document.
use crate::auth::HttpError;
use crate::documents::{extract, Reason};
use crate::feature_scope::{feature_vocab, previous_features};
use crate::ingest::{add_chunk, ingest_tx, rsk_of, run, IngestOptions, NewChunk};
use crate::Store;
use anyhow::{Context, Result};
use ctxhub_core::docs::chunk_markdown_in;
use ctxhub_core::features::{
    carried_codes, codes_in, file_links, move_files, rename_codes, sticky_files,
};
use ctxhub_core::format::{is_valid_index, IndexJson};
use ctxhub_core::secrets::contains_secret;
use rusqlite::{params, OptionalExtension, Transaction};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Version of this server; an index whose engine major differs is refused.
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Payload files are kept for this many newest code-index submissions per project + repo + branch.
pub const KEEP_PAYLOADS: i64 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestStatus {
    Replaced,
    Stale,
    Divergent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestResult {
    pub id: i64,
    pub status: IngestStatus,
    /// "<file>: <reason>" of the index's warnings.
    pub warnings: Vec<String>,
    /// Feature codes of the index the hub keeps under the code it already held (index code -> held code).
    pub kept_codes: BTreeMap<String, String>,
}

pub struct CodeIndexSubmission<'a> {
    pub user_id: i64,
    pub project: &'a str,
    pub index_gz: &'a [u8],
    pub summary: &'a str,
}

fn http(status: u16, message: &str) -> anyhow::Error {
    HttpError::new(status, message).into()
}

fn project_id_of(store: &Store, slug: &str) -> Result<i64> {
    store
        .read(|c| {
            Ok(
                c.query_row("SELECT id FROM projects WHERE slug = ?1", [slug], |r| {
                    r.get(0)
                })
                .optional()?,
            )
        })
        .and_then(|p| p.ok_or_else(|| http(404, "project_not_found")))
}

fn major(version: &str) -> &str {
    version
        .strip_prefix("rust-")
        .unwrap_or(version)
        .split('.')
        .next()
        .unwrap_or("")
}

fn parse_index(gz: &[u8]) -> Result<IndexJson> {
    let mut json = Vec::new();
    flate2::read::GzDecoder::new(gz)
        .read_to_end(&mut json)
        .map_err(|_| http(422, "invalid_index"))?;
    let value: Value = serde_json::from_slice(&json).map_err(|_| http(422, "invalid_index"))?;
    if !is_valid_index(&value) {
        return Err(http(422, "invalid_index"));
    }
    serde_json::from_value(value).map_err(|_| http(422, "invalid_index"))
}

fn walk_has_secret(v: &Value) -> bool {
    match v {
        Value::String(s) => contains_secret(s),
        Value::Array(a) => a.iter().any(walk_has_secret),
        Value::Object(o) => o.values().any(walk_has_secret),
        _ => false,
    }
}

/// Every string leaf of the index (except "warnings") and the summary. Never reports matched text.
fn assert_no_secrets(idx: &IndexJson, summary: &str) -> Result<()> {
    let mut value = serde_json::to_value(idx).context("serialise index")?;
    if let Some(o) = value.as_object_mut() {
        o.remove("warnings");
    }
    if contains_secret(summary) || walk_has_secret(&value) {
        return Err(http(422, "secret_found"));
    }
    Ok(())
}

fn ancestry(idx: &IndexJson, state: Option<(String, String)>) -> IngestStatus {
    let Some((commit, ancestors_json)) = state else {
        return IngestStatus::Replaced;
    };
    if commit == idx.commit || idx.ancestors.contains(&commit) {
        return IngestStatus::Replaced;
    }
    let theirs: Vec<String> = serde_json::from_str(&ancestors_json).unwrap_or_default();
    if theirs.contains(&idx.commit) {
        IngestStatus::Stale
    } else {
        IngestStatus::Divergent
    }
}

fn remove_quietly(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

/// Writes the payload files of submission `id` under data_dir/submissions/<id>; returns the dataDir-relative path.
fn write_payload(
    data_dir: &Path,
    id: i64,
    files: &[(&str, &[u8])],
    created: &mut Option<PathBuf>,
) -> Result<String> {
    let rel = format!("submissions/{id}");
    let dir = data_dir.join(&rel);
    *created = Some(dir.clone());
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    for (name, data) in files {
        std::fs::write(dir.join(name), data)
            .with_context(|| format!("write {}", dir.join(name).display()))?;
    }
    Ok(rel)
}

/// The single entry point for code submissions. Validates everything first (shape, project, engine major, secrets), then in one
/// transaction records the submission and, unless it is stale, replaces the repo-branch data. Payload files are written inside that
/// transaction; if it fails they are removed and every row rolls back.
pub fn ingest_code_index(
    store: &Store,
    data_dir: &Path,
    sub: &CodeIndexSubmission,
) -> Result<IngestResult> {
    let mut idx = parse_index(sub.index_gz)?;
    let project_id = project_id_of(store, sub.project)?;
    // `|` separates project, repo and branch in the hub's keys
    if idx.repo.contains('|') || idx.branch.contains('|') {
        return Err(http(422, "invalid_repo_or_branch"));
    }
    if major(&idx.engine_version) != major(SERVER_VERSION) {
        return Err(http(422, "engine_version_mismatch"));
    }
    assert_no_secrets(&idx, sub.summary)?;

    let mut created: Option<PathBuf> = None;
    let mut kept_codes: BTreeMap<String, String> = BTreeMap::new();
    let result = store.write(|c| {
        let tx = c.transaction()?;
        // Feature codes come from each index's clustering: keep the codes the hub already holds for this repo, so
        // notes, knowledge and questions that name a feature still find it after the code moves on; and the feature
        // of each file, unless its links now clearly point elsewhere. Read inside the write, so two submits of one
        // repo cannot both carry from the same older index.
        let previous = previous_features(&tx, project_id, &idx.repo, &idx.branch)?;
        let renamed = carried_codes(&idx.features, &previous);
        rename_codes(&mut idx, &renamed);
        kept_codes = renamed;
        if let Some(graph) = idx.graph.as_ref() {
            let (_, links) = file_links(graph);
            let back = sticky_files(&idx.features, &previous, &links);
            move_files(&mut idx, &back);
        }
        let r = record(&tx, data_dir, project_id, &idx, sub, &mut created)?;
        tx.commit()?;
        Ok(r)
    });
    let (id, status) = match result {
        Ok(r) => r,
        Err(e) => {
            if let Some(dir) = created {
                remove_quietly(&dir);
            }
            return Err(e);
        }
    };
    // The submission is stored: a failure to prune old payloads must not report it as failed. Only the kind of error is logged.
    if let Err(e) = prune_payloads(store, data_dir, project_id, &idx.repo, &idx.branch) {
        let kind = match e.downcast_ref::<std::io::Error>() {
            Some(io) => format!("io:{:?}", io.kind()),
            None => {
                if e.downcast_ref::<rusqlite::Error>().is_some() {
                    "sqlite".to_string()
                } else {
                    "other".to_string()
                }
            }
        };
        eprintln!("ctxhub: prune_payloads failed after submission {id}: {kind}");
    }
    Ok(IngestResult {
        id,
        status,
        warnings: idx
            .warnings
            .iter()
            .map(|w| format!("{}: {}", w.file, w.reason))
            .collect(),
        kept_codes,
    })
}

fn record(
    tx: &Transaction,
    data_dir: &Path,
    project_id: i64,
    idx: &IndexJson,
    sub: &CodeIndexSubmission,
    created: &mut Option<PathBuf>,
) -> Result<(i64, IngestStatus)> {
    let state: Option<(String, String)> = tx
        .query_row("SELECT \"commit\", ancestors_json FROM repo_state WHERE project_id = ?1 AND repo = ?2 AND branch = ?3", params![project_id, idx.repo, idx.branch], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let status = ancestry(idx, state);
    let meta = json!({ "warnings": idx.warnings.len(), "conventions": idx.conventions, "indexed_at": idx.indexed_at });
    run(
        tx,
        "INSERT INTO submissions(project_id, kind, submitter_id, repo, branch, \"commit\", ancestors_json, engine_version, summary, divergent, meta_json)
         VALUES (?1, 'code-index', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![project_id, sub.user_id, idx.repo, idx.branch, idx.commit, json!(idx.ancestors).to_string(), idx.engine_version, sub.summary, (status == IngestStatus::Divergent) as i64, meta.to_string()],
    )?;
    let id = tx.last_insert_rowid();
    let path = write_payload(
        data_dir,
        id,
        &[
            ("index.json.gz", sub.index_gz),
            ("summary.md", sub.summary.as_bytes()),
        ],
        created,
    )?;
    tx.execute(
        "UPDATE submissions SET payload_path = ?1 WHERE id = ?2",
        params![path, id],
    )?;
    if status == IngestStatus::Stale {
        return Ok((id, status));
    }
    ingest_tx(
        tx,
        project_id,
        id,
        idx,
        IngestOptions {
            skip_discovery: false,
            summary: Some(sub.summary),
        },
    )?;
    tx.execute(
        "INSERT INTO repo_state(project_id, repo, branch, submission_id, \"commit\", ancestors_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(project_id, repo, branch) DO UPDATE SET submission_id = excluded.submission_id, \"commit\" = excluded.\"commit\",
           ancestors_json = excluded.ancestors_json, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')",
        params![project_id, idx.repo, idx.branch, id, idx.commit, json!(idx.ancestors).to_string()],
    )?;
    Ok((id, status))
}

/// Older payloads beyond the newest KEEP_PAYLOADS lose their files; their rows stay.
fn prune_payloads(
    store: &Store,
    data_dir: &Path,
    project_id: i64,
    repo: &str,
    branch: &str,
) -> Result<()> {
    let old: Vec<(i64, String)> = store.read(|c| {
        let mut q = c.prepare(
            "SELECT id, payload_path FROM (
               SELECT id, payload_path FROM submissions WHERE kind = 'code-index' AND project_id = ?1 AND repo = ?2 AND branch = ?3
               ORDER BY id DESC LIMIT -1 OFFSET ?4
             ) WHERE payload_path IS NOT NULL",
        )?;
        let rows = q.query_map(params![project_id, repo, branch, KEEP_PAYLOADS], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })?;
    for (id, path) in old {
        remove_quietly(&data_dir.join(path));
        store.write(|c| {
            Ok(c.execute(
                "UPDATE submissions SET payload_path = NULL, payload_pruned = 1 WHERE id = ?1",
                [id],
            )
            .map(|_| ())?)
        })?;
    }
    Ok(())
}

pub struct DocumentSubmission<'a> {
    pub user_id: i64,
    pub project: &'a str,
    pub filename: &'a str,
    pub bytes: &'a [u8],
    pub note: Option<&'a str>,
}

pub struct SessionNoteSubmission<'a> {
    pub user_id: i64,
    pub project: &'a str,
    pub repo: &'a str,
    pub branch: &'a str,
    pub commit: &'a str,
    pub text: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentResult {
    pub id: i64,
    pub chunks: usize,
    /// Set (with 0 chunks) for a file with no text layer.
    pub reason: Option<Reason>,
}

pub(crate) struct PendingChunk {
    pub file: String,
    pub heading: String,
    pub text: String,
    pub features: Vec<String>,
    pub line: i64,
}

pub(crate) struct NewSubmission<'a> {
    pub project_id: i64,
    pub kind: &'a str,
    pub user_id: i64,
    pub repo: &'a str,
    pub branch: &'a str,
    pub commit: &'a str,
    pub meta: Option<Value>,
    pub files: Vec<(&'a str, &'a [u8])>,
    pub chunks: Vec<PendingChunk>,
    pub origin: &'a str,
}

/// Submission row, payload files and chunks inside the caller's transaction, then `extra` (the rows of a note or an item, which
/// need the submission id and run after the chunks). The payload directory made is left in `created` for the caller to remove
/// when the transaction does not commit.
pub(crate) fn store_submission_in(
    tx: &Transaction,
    data_dir: &Path,
    n: &NewSubmission,
    created: &mut Option<PathBuf>,
    extra: impl FnOnce(&Transaction, i64) -> Result<()>,
) -> Result<i64> {
    run(
        tx,
        "INSERT INTO submissions(project_id, kind, submitter_id, repo, branch, \"commit\", meta_json) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![n.project_id, n.kind, n.user_id, n.repo, n.branch, n.commit, n.meta.as_ref().map(Value::to_string)],
    )?;
    let id = tx.last_insert_rowid();
    let path = write_payload(data_dir, id, &n.files, created)?;
    tx.execute(
        "UPDATE submissions SET payload_path = ?1 WHERE id = ?2",
        params![path, id],
    )?;
    let rsk = rsk_of(n.project_id, n.repo, n.branch);
    for ch in &n.chunks {
        add_chunk(
            tx,
            &rsk,
            id,
            &NewChunk {
                file: &ch.file,
                heading: &ch.heading,
                text: &ch.text,
                features: &ch.features,
                line: ch.line,
            },
            n.origin,
        )?;
    }
    extra(tx, id)?;
    Ok(id)
}

/// Removes a payload directory left by a transaction that did not commit.
pub(crate) fn discard_payload(created: Option<PathBuf>) {
    if let Some(dir) = created {
        remove_quietly(&dir);
    }
}

/// Submission row, payload files and chunks in one transaction; files are removed if it fails. `extra` runs inside it.
pub(crate) fn store_submission_with(
    store: &Store,
    data_dir: &Path,
    n: NewSubmission,
    extra: impl FnOnce(&Transaction, i64) -> Result<()>,
) -> Result<i64> {
    let mut created: Option<PathBuf> = None;
    let result = store.write(|c| {
        let tx = c.transaction()?;
        let id = store_submission_in(&tx, data_dir, &n, &mut created, extra)?;
        tx.commit()?;
        Ok(id)
    });
    if result.is_err() {
        discard_payload(created);
    }
    result
}

fn store_submission(store: &Store, data_dir: &Path, n: NewSubmission) -> Result<i64> {
    store_submission_with(store, data_dir, n, |_, _| Ok(()))
}

/// Stores a spec file dropped into chat. Text is extracted and checked for secrets before anything is written; a file with no
/// text layer is stored with 0 chunks and `reason: NoText`.
pub fn ingest_document(
    store: &Store,
    data_dir: &Path,
    sub: &DocumentSubmission,
) -> Result<DocumentResult> {
    let project_id = project_id_of(store, sub.project)?;
    let filename = sub
        .filename
        .rsplit(['/', '\\'])
        .next()
        .filter(|f| !f.is_empty())
        .unwrap_or("document");
    let extracted = extract(filename, sub.bytes)?;
    if extracted.reason == Some(Reason::Unsupported) {
        return Err(http(422, "unsupported"));
    }
    if contains_secret(&extracted.text) || sub.note.is_some_and(contains_secret) {
        return Err(http(422, "secret_found"));
    }
    let chunks: Vec<PendingChunk> = if extracted.reason.is_some() {
        vec![]
    } else {
        // a document belongs to the project, not to one repo: every feature of the project can be named
        let vocab = store.read(|c| feature_vocab(c, Some(project_id), None))?;
        chunk_markdown_in(filename, &extracted.text, &vocab)
            .into_iter()
            .map(|c| PendingChunk {
                file: filename.to_string(),
                heading: c.heading,
                text: c.text,
                features: c.features,
                line: c.loc.line as i64,
            })
            .collect()
    };
    let mut meta = json!({ "filename": filename, "bytes": sub.bytes.len() });
    if let Some(note) = sub.note.filter(|n| !n.is_empty()) {
        meta["note"] = json!(note);
    }
    let count = chunks.len();
    let mut codes: Vec<String> = chunks
        .iter()
        .flat_map(|c| c.features.iter().cloned())
        .collect();
    codes.sort();
    codes.dedup();
    let id = store_submission_with(
        store,
        data_dir,
        NewSubmission {
            project_id,
            kind: "document",
            user_id: sub.user_id,
            repo: "",
            branch: "",
            commit: "",
            meta: Some(meta),
            files: vec![(filename, sub.bytes)],
            chunks,
            origin: "document",
        },
        // A heading of the document now names the features it carries.
        |tx, _| {
            if codes.is_empty() {
                Ok(())
            } else {
                crate::feature_search::rebuild_feature_search(tx, project_id, Some(&codes))
            }
        },
    )?;
    Ok(DocumentResult {
        id,
        chunks: count,
        reason: extracted.reason,
    })
}

/// Stores a dev's end-of-session note as a single searchable chunk.
pub fn ingest_session_note(
    store: &Store,
    data_dir: &Path,
    sub: &SessionNoteSubmission,
) -> Result<i64> {
    let project_id = project_id_of(store, sub.project)?;
    if contains_secret(sub.text) {
        return Err(http(422, "secret_found"));
    }
    let repo = (!sub.repo.is_empty()).then_some(sub.repo);
    let vocab = store.read(|c| feature_vocab(c, Some(project_id), repo))?;
    let chunk = PendingChunk {
        file: "note.md".into(),
        heading: String::new(),
        text: sub.text.to_string(),
        features: codes_in(sub.text, &vocab),
        line: 1,
    };
    store_submission(
        store,
        data_dir,
        NewSubmission {
            project_id,
            kind: "session-note",
            user_id: sub.user_id,
            repo: sub.repo,
            branch: sub.branch,
            commit: sub.commit,
            meta: None,
            files: vec![("note.md", sub.text.as_bytes())],
            chunks: vec![chunk],
            origin: "note",
        },
    )
}
