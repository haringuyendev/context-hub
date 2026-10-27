import type { Database } from "bun:sqlite";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { IndexJson } from "../engine/types.ts";
import { HttpError, type AuthUser } from "./auth.ts";
import { isValidIndex, TABLES } from "./ingest-rows.ts";
import { scanSecrets, SecretFoundError, throwIfSecrets } from "./secrets.ts";

/** `version` of this repo's package.json, located from this module so any cwd works. */
export const SERVER_VERSION: string = JSON.parse(
  readFileSync(join(import.meta.dir, "..", "package.json"), "utf8"),
).version;

/** Payload files are kept for this many newest code-index submissions per project + repo + branch. */
const KEEP_PAYLOADS = 20;

export type IngestStatus = "replaced" | "stale" | "divergent";
export type IngestResult = { id: number; status: IngestStatus; warnings: string[] };
export type CodeIndexSubmission = { user: AuthUser; project: string; indexGz: Uint8Array; summary: string };

type Target = { projectId: number; repo: string; branch: string };

/**
 * The server's single entry point for code submissions. Validates everything first (shape,
 * project, engine major, secrets), then in one transaction records the submission and, unless
 * it is stale, replaces the repo-branch data. Payload files are written inside that transaction,
 * so a failed write rolls back every row; if the transaction fails, the files are removed.
 */
export function ingestCodeIndex(db: Database, dataDir: string, sub: CodeIndexSubmission): IngestResult {
  const index = parseIndex(sub.indexGz);
  const project = db.query("SELECT id FROM projects WHERE slug = ?").get(sub.project) as { id: number } | null;
  if (!project) throw new HttpError(404, "project_not_found");
  if (major(index.engine_version) !== major(SERVER_VERSION)) throw new HttpError(422, "engine_version_mismatch");
  assertNoSecrets(index, sub.summary);

  const target: Target = { projectId: project.id, repo: index.repo, branch: index.branch };
  let payloadDir: string | undefined;
  const writePayload = (id: number): string => {
    const payloadPath = join("submissions", String(id));
    payloadDir = join(dataDir, payloadPath);
    mkdirSync(payloadDir, { recursive: true });
    writeFileSync(join(payloadDir, "index.json.gz"), sub.indexGz);
    writeFileSync(join(payloadDir, "summary.md"), sub.summary);
    return payloadPath;
  };
  let result: { id: number; status: IngestStatus };
  try {
    result = db.transaction(() => record(db, target, index, sub, writePayload))();
  } catch (e) {
    if (payloadDir) removeQuietly(payloadDir);
    throw e;
  }
  const { id, status } = result;
  prunePayloads(db, dataDir, target);
  return { id, status, warnings: index.warnings.map((w) => `${w.file}: ${w.reason}`) };
}

function parseIndex(gz: Uint8Array): IndexJson {
  let parsed: unknown;
  try {
    parsed = JSON.parse(new TextDecoder().decode(Bun.gunzipSync(new Uint8Array(gz))));
  } catch {
    throw new HttpError(422, "invalid_index");
  }
  if (!isValidIndex(parsed)) throw new HttpError(422, "invalid_index");
  return parsed;
}

const major = (version: string) => version.split(".")[0];

/** Every string leaf of the index (except `warnings`) and the summary. Never reports matched text. */
function assertNoSecrets(index: IndexJson, summary: string): void {
  if (scanSecrets(summary).length) throw new HttpError(422, "secret_found");
  try {
    throwIfSecrets(index, new Map());
  } catch (e) {
    if (e instanceof SecretFoundError) throw new HttpError(422, "secret_found");
    throw new HttpError(422, "invalid_index"); // a row shape the walker could not traverse
  }
}

type State = { commit: string; ancestors_json: string };

function ancestry(index: IndexJson, state: State | null): IngestStatus {
  if (!state || state.commit === index.commit || index.ancestors.includes(state.commit)) return "replaced";
  if ((JSON.parse(state.ancestors_json) as string[]).includes(index.commit)) return "stale";
  return "divergent";
}

/**
 * Runs inside the transaction: submission row, payload files, then (unless stale) data,
 * repo_state and chunks. `writePayload` returns the dataDir-relative path it wrote to.
 */
function record(
  db: Database, t: Target, index: IndexJson, sub: CodeIndexSubmission, writePayload: (id: number) => string,
): { id: number; status: IngestStatus } {
  const state = db
    .query(`SELECT "commit" AS "commit", ancestors_json FROM repo_state WHERE project_id = ? AND repo = ? AND branch = ?`)
    .get(t.projectId, t.repo, t.branch) as State | null;
  const status = ancestry(index, state);
  const meta = { warnings: index.warnings.length, conventions: index.conventions ?? null, indexed_at: index.indexed_at ?? null };
  const id = Number(
    db.query(
      `INSERT INTO submissions(project_id, kind, submitter_id, repo, branch, "commit", ancestors_json, engine_version,
         summary, divergent, meta_json) VALUES (?, 'code-index', ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
    ).run(t.projectId, sub.user.id, t.repo, t.branch, index.commit, JSON.stringify(index.ancestors), index.engine_version,
      sub.summary, status === "divergent" ? 1 : 0, JSON.stringify(meta)).lastInsertRowid,
  );
  db.query("UPDATE submissions SET payload_path = ? WHERE id = ?").run(writePayload(id), id);
  if (status === "stale") return { id, status };

  replaceIndexRows(db, `${t.projectId}|${t.repo}|${t.branch}`, index);
  db.query(
    `INSERT INTO repo_state(project_id, repo, branch, submission_id, "commit", ancestors_json) VALUES (?, ?, ?, ?, ?, ?)
     ON CONFLICT(project_id, repo, branch) DO UPDATE SET submission_id = excluded.submission_id, "commit" = excluded."commit",
       ancestors_json = excluded.ancestors_json, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')`,
  ).run(t.projectId, t.repo, t.branch, id, index.commit, JSON.stringify(index.ancestors));
  replaceChunks(db, t, id, index, sub.summary);
  return { id, status };
}

function replaceIndexRows(db: Database, rsk: string, index: IndexJson): void {
  for (const spec of TABLES) {
    if (spec.fts) db.query(`DELETE FROM ${spec.fts.table} WHERE rowid IN (SELECT id FROM ${spec.table} WHERE repo_state_key = ?)`).run(rsk);
    db.query(`DELETE FROM ${spec.table} WHERE repo_state_key = ?`).run(rsk);

    const marks = (n: number) => Array(n).fill("?").join(", ");
    const insert = db.prepare(`INSERT INTO ${spec.table}(repo_state_key, ${spec.cols.join(", ")}) VALUES (?, ${marks(spec.cols.length)})`);
    const fts = spec.fts && db.prepare(`INSERT INTO ${spec.fts.table}(rowid, ${spec.fts.cols.join(", ")}) VALUES (?, ${marks(spec.fts.cols.length)})`);
    for (const row of index[spec.key] as Record<string, any>[]) {
      const rowid = insert.run(rsk, ...spec.values(row)).lastInsertRowid;
      if (fts) fts.run(rowid, ...spec.fts!.values(row));
    }
  }
}

/** Drops earlier `repo-doc` chunks of this repo-branch; adds this submission's docs and summary. */
function replaceChunks(db: Database, t: Target, id: number, index: IndexJson, summary: string): void {
  const oldRepoDocs = `SELECT c.id FROM chunks c JOIN submissions s ON s.id = c.submission_id
    WHERE c.origin = 'repo-doc' AND s.kind = 'code-index' AND s.project_id = ? AND s.repo = ? AND s.branch = ?`;
  db.query(`DELETE FROM chunks_fts WHERE rowid IN (${oldRepoDocs})`).run(t.projectId, t.repo, t.branch);
  db.query(`DELETE FROM chunks WHERE id IN (${oldRepoDocs})`).run(t.projectId, t.repo, t.branch);

  const insert = db.prepare(
    `INSERT INTO chunks(submission_id, project_id, file, heading, text, features_json, line, origin) VALUES (?, ?, ?, ?, ?, ?, ?, ?)`,
  );
  const fts = db.prepare("INSERT INTO chunks_fts(rowid, text, heading) VALUES (?, ?, ?)");
  const add = (file: string, heading: string, text: string, features: string[], line: number, origin: string) => {
    const rowid = insert.run(id, t.projectId, file, heading, text, JSON.stringify(features), line, origin).lastInsertRowid;
    fts.run(rowid, text, heading);
  };
  for (const d of index.docs) add(d.file, d.heading ?? "", d.text, d.features ?? [], d.loc.line, "repo-doc");
  add("summary.md", "", summary, [], 1, "summary");
}

/** Cleanup on a failure path: must not hide the error being rethrown. */
function removeQuietly(dir: string): void {
  try {
    rmSync(dir, { recursive: true, force: true });
  } catch {
    // e.g. dataDir is not a directory; nothing was written there
  }
}

/** Older payloads beyond the newest KEEP_PAYLOADS lose their files; their rows stay. */
function prunePayloads(db: Database, dataDir: string, t: Target): void {
  const old = db.query(
    `SELECT id, payload_path FROM (
       SELECT id, payload_path FROM submissions WHERE kind = 'code-index' AND project_id = ? AND repo = ? AND branch = ?
       ORDER BY id DESC LIMIT -1 OFFSET ?
     ) WHERE payload_path IS NOT NULL`,
  ).all(t.projectId, t.repo, t.branch, KEEP_PAYLOADS) as { id: number; payload_path: string }[];
  const mark = db.prepare("UPDATE submissions SET payload_path = NULL, payload_pruned = 1 WHERE id = ?");
  for (const s of old) {
    rmSync(join(dataDir, s.payload_path), { recursive: true, force: true });
    mark.run(s.id);
  }
}
