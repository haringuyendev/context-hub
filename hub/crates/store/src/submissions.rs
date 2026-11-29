//! Admin removal of a submission.
use crate::auth::HttpError;
use crate::knowledge::{drop_item_chunks, ensure_knowledge_chunks_in, OneItem};
use crate::Store;
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use std::path::{Component, Path};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedSubmission {
    pub kind: String,
    pub project: String,
    pub cleared_repo_state: bool,
}

/// Drops the whole graph of one repo-branch (nodes, edges, communities, summaries, chunks and their FTS rows).
fn clear_rsk(c: &Connection, rsk: &str) -> Result<()> {
    let ids = "SELECT id FROM node WHERE rsk = ?1";
    for fts in [
        "node_fts",
        "node_trigram",
        "commit_fts",
        "symbol_fts",
        "feature_fts",
        "path_trigram",
    ] {
        c.execute(&format!("DELETE FROM {fts} WHERE rowid IN ({ids})"), [rsk])?;
    }
    c.execute(
        &format!("DELETE FROM edge WHERE src IN ({ids}) OR dst IN ({ids})"),
        [rsk],
    )?;
    c.execute("DELETE FROM node WHERE rsk = ?1", [rsk])?;
    c.execute("DELETE FROM community WHERE rsk = ?1", [rsk])?;
    c.execute("DELETE FROM summary WHERE rsk = ?1", [rsk])?;
    // Chunks that a submission brought (documents, notes, summaries, migrated ones too) go with their submission, see
    // delete_submission; only chunks with no submission go with the repo-branch.
    c.execute("DELETE FROM chunk_fts WHERE rowid IN (SELECT id FROM chunk WHERE rsk = ?1 AND submission_id IS NULL)", [rsk])?;
    c.execute(
        "DELETE FROM chunk WHERE rsk = ?1 AND submission_id IS NULL",
        [rsk],
    )?;
    Ok(())
}

/// Removes one submission: its work note, knowledge row, refs and the row itself; when it is the current index of its
/// repo-branch, that repo-branch's graph and `repo_state` too (so the next submission is treated as first). `tool_log` is
/// left alone. The payload directory is removed after commit.
pub fn delete_submission(store: &Store, data_dir: &Path, id: i64) -> Result<DeletedSubmission> {
    type Sub = (String, i64, String, String, Option<String>, String);
    let (deleted, payload) = store.write(|c| {
        let tx = c.transaction()?;
        let sub: Option<Sub> = tx
            .query_row(
                "SELECT s.kind, s.project_id, s.repo, s.branch, s.payload_path, p.slug
                 FROM submissions s JOIN projects p ON p.id = s.project_id WHERE s.id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .optional()?;
        let Some((kind, project_id, repo, branch, payload, project)) = sub else {
            return Err(HttpError::new(404, "submission_not_found").into());
        };
        // Features that lose a heading, a name or their own row with this submission.
        let mut affected: Vec<String> = Vec::new();
        {
            let mut q = tx.prepare("SELECT j.value FROM chunk ch, json_each(ch.features) j WHERE ch.submission_id = ?1")?;
            affected.extend(q.query_map([id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?);
            let refs: Option<String> = tx.query_row("SELECT refs_json FROM knowledge WHERE submission_id = ?1", [id], |r| r.get(0)).optional()?;
            if let Some(refs) = refs.and_then(|j| serde_json::from_str::<crate::knowledge::KnowledgeRefs>(&j).ok()) {
                affected.extend(refs.features);
            }
        }
        let current = tx.query_row("SELECT count(*) FROM repo_state WHERE submission_id = ?1", [id], |r| r.get::<_, i64>(0))? > 0;
        if current {
            let rsk = format!("{project_id}|{repo}|{branch}");
            let mut q = tx.prepare("SELECT key FROM node WHERE rsk = ?1 AND kind = 'feature' AND substr(key, 1, 10) <> 'discovery:'")?;
            affected.extend(q.query_map([&rsk], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?);
            drop(q);
            clear_rsk(&tx, &format!("{project_id}|{repo}|{branch}"))?;
            tx.execute("DELETE FROM repo_state WHERE submission_id = ?1", [id])?;
        }
        let item: Option<String> = tx.query_row("SELECT key FROM knowledge WHERE submission_id = ?1", [id], |r| r.get(0)).optional()?;
        tx.execute("DELETE FROM chunk_fts WHERE rowid IN (SELECT id FROM chunk WHERE submission_id = ?1)", [id])?;
        tx.execute("DELETE FROM chunk WHERE submission_id = ?1", [id])?;
        for table in ["work_notes", "knowledge", "note_refs"] {
            tx.execute(&format!("DELETE FROM {table} WHERE submission_id = ?1"), [id])?;
        }
        tx.execute("DELETE FROM submissions WHERE id = ?1", [id])?;
        // A consumer that matched the cleared repo by "{}" segments may now match another provider exactly.
        crate::ingest::relink_contracts(&tx, project_id)?;
        // The version that is newest now may have lost its search text when the deleted one was written; it names its own features.
        if let Some(key) = item {
            drop_item_chunks(&tx, project_id, &repo, &key, None)?;
            ensure_knowledge_chunks_in(&tx, &OneItem { project_id, scope: &repo, key: &key })?;
            affected.extend(crate::knowledge::latest_feature_refs(&tx, project_id, &repo, &key)?);
        }
        affected.sort();
        affected.dedup();
        if !affected.is_empty() {
            crate::feature_search::rebuild_feature_search(&tx, project_id, Some(&affected))?;
        }
        tx.commit()?;
        Ok((DeletedSubmission { kind, project, cleared_repo_state: current }, payload))
    })?;
    if let Some(rel) = payload {
        // Only a path inside the data dir is removed; an absolute or `..` path in a row is ignored.
        let rel = Path::new(&rel);
        if rel.components().all(|c| matches!(c, Component::Normal(_))) {
            let _ = std::fs::remove_dir_all(data_dir.join(rel));
        }
    }
    Ok(deleted)
}
