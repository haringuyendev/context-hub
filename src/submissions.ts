import type { Database } from "bun:sqlite";
import { rmSync } from "node:fs";
import { join } from "node:path";
import { HttpError } from "./auth.ts";
import { clearIndexRows } from "./ingest-rows.ts";
import { ensureKnowledgeChunks } from "./knowledge.ts";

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
    db.query("DELETE FROM chunks_fts WHERE rowid IN (SELECT id FROM chunks WHERE submission_id = ?)").run(id);
    db.query("DELETE FROM chunks WHERE submission_id = ?").run(id);

    const current = db.query("SELECT 1 FROM repo_state WHERE submission_id = ?").get(id);
    if (current) {
      const rsk = `${sub.project_id}|${sub.repo}|${sub.branch}`;
      clearIndexRows(db, rsk);
      db.query("DELETE FROM repo_state WHERE submission_id = ?").run(id);
    }
    db.query("DELETE FROM work_notes WHERE submission_id = ?").run(id);
    const item = db.query("SELECT key FROM knowledge WHERE submission_id = ?").get(id) as { key: string } | null;
    db.query("DELETE FROM knowledge WHERE submission_id = ?").run(id);
    db.query("DELETE FROM note_refs WHERE submission_id = ?").run(id);
    db.query("DELETE FROM submissions WHERE id = ?").run(id);
    // The version that is newest now may have lost its search text when the deleted one was written.
    if (item) ensureKnowledgeChunks(db, { projectId: sub.project_id, scope: sub.repo, key: item.key });
    return !!current;
  })();

  if (sub.payload_path) rmSync(join(dataDir, sub.payload_path), { recursive: true, force: true });
  return { kind: sub.kind, project: sub.project, clearedRepoState };
}
