import type { Database } from "bun:sqlite";
import { rmSync } from "node:fs";
import { join } from "node:path";
import { HttpError } from "./auth.ts";
import { clearFastSearchGraph } from "./ingest-fast-search.ts";
import { clearGraph, relinkContracts } from "./ingest-graph.ts";
import { clearIndexRows } from "./ingest-rows.ts";
import { rebuildFeatureSearch } from "./feature-search.ts";
import { ensureKnowledgeChunks, latestFeatureRefs } from "./knowledge.ts";

/**
 * Admin removal of one submission: its chunks (and FTS rows), the row itself and, when it is the
 * current index of its repo-branch, that repo-branch's index rows and `repo_state` (so the next
 * submission is treated as first). `tool_log` is left alone. The payload dir is removed after commit.
 */
export function deleteSubmission(
  db: Database, dataDir: string, id: number,
): { kind: string; project: string; clearedRepoState: boolean } {
  const sub = db
    .query(
      `SELECT s.kind, s.project_id, s.repo, s.branch, s.payload_path, p.slug AS project
       FROM submissions s JOIN projects p ON p.id = s.project_id WHERE s.id = ?`,
    )
    .get(id) as { kind: string; project_id: number; repo: string; branch: string; payload_path: string | null; project: string } | null;
  if (!sub) throw new HttpError(404, "submission_not_found");

  const clearedRepoState = db.transaction(() => {
    // Features that lose a heading or a name with this submission.
    const affected = new Set<string>();
    for (const c of db.query("SELECT features_json FROM chunks WHERE submission_id = ?").all(id) as { features_json: string }[]) {
      for (const code of JSON.parse(c.features_json) as string[]) affected.add(code);
    }
    const named = db.query("SELECT key, refs_json FROM knowledge WHERE submission_id = ?").get(id) as { key: string; refs_json: string } | null;
    for (const code of (named ? (JSON.parse(named.refs_json).features as string[] | undefined) : undefined) ?? []) affected.add(code);
    db.query("DELETE FROM chunks_fts WHERE rowid IN (SELECT id FROM chunks WHERE submission_id = ?)").run(id);
    db.query("DELETE FROM chunks WHERE submission_id = ?").run(id);

    const current = db.query("SELECT 1 FROM repo_state WHERE submission_id = ?").get(id);
    if (current) {
      const rsk = `${sub.project_id}|${sub.repo}|${sub.branch}`;
      clearIndexRows(db, rsk);
      db.query("DELETE FROM repo_state WHERE submission_id = ?").run(id);
    }
    clearGraph(db, id);
    clearFastSearchGraph(db, id);
    db.query("DELETE FROM work_notes WHERE submission_id = ?").run(id);
    const item = db.query("SELECT key FROM knowledge WHERE submission_id = ?").get(id) as { key: string } | null;
    db.query("DELETE FROM knowledge WHERE submission_id = ?").run(id);
    db.query("DELETE FROM note_refs WHERE submission_id = ?").run(id);
    db.query("DELETE FROM submissions WHERE id = ?").run(id);
    relinkContracts(db, sub.project_id);
    // The version that is newest now may have lost its search text when the deleted one was written.
    if (item) {
      ensureKnowledgeChunks(db, { projectId: sub.project_id, scope: sub.repo, key: item.key });
      // The version that is newest now names its own features.
      for (const code of latestFeatureRefs(db, sub.project_id, sub.repo, item.key)) affected.add(code);
    }
    if (affected.size) rebuildFeatureSearch(db, sub.project_id, [...affected]);
    return !!current;
  })();

  if (sub.payload_path) rmSync(join(dataDir, sub.payload_path), { recursive: true, force: true });
  return { kind: sub.kind, project: sub.project, clearedRepoState };
}
