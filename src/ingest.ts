import type { Database } from "bun:sqlite";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { loadConfig } from "../engine/config.ts";
import { chunkMarkdown } from "../engine/docs.ts";
import { extractFeatureCodes } from "../engine/features.ts";
import type { IndexJson } from "../engine/types.ts";
import { HttpError, type AuthUser } from "./auth.ts";
import { extractText } from "./documents.ts";
import { rebuildFeatureSearch } from "./feature-search.ts";
import { clearFastSearchGraph, ingestDiscoveryGraph } from "./ingest-fast-search.ts";
import { clearGraph, ingestGraph, relinkContracts } from "./ingest-graph.ts";
import { clearIndexRows, insertPaths, isValidIndex, TABLES } from "./ingest-rows.ts";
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

  const touched = featureCodesOf(db, t);
  const previous = db.query("SELECT submission_id FROM repo_state WHERE project_id = ? AND repo = ? AND branch = ?")
    .get(t.projectId, t.repo, t.branch) as { submission_id: number } | null;
  replaceIndexRows(db, `${t.projectId}|${t.repo}|${t.branch}`, index);
  db.query(
    `INSERT INTO repo_state(project_id, repo, branch, submission_id, "commit", ancestors_json) VALUES (?, ?, ?, ?, ?, ?)
     ON CONFLICT(project_id, repo, branch) DO UPDATE SET submission_id = excluded.submission_id, "commit" = excluded."commit",
       ancestors_json = excluded.ancestors_json, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')`,
  ).run(t.projectId, t.repo, t.branch, id, index.commit, JSON.stringify(index.ancestors));
  // The graph of the replaced submission goes; the new one is stored and the repos are linked again.
  if (previous) {
    clearGraph(db, previous.submission_id);
    clearFastSearchGraph(db, previous.submission_id);
  }
  if (index.graph) ingestGraph(db, id, t.projectId, index.graph);
  if (index.discovery_graph) ingestDiscoveryGraph(db, id, t.projectId, index.discovery_graph);
  relinkContracts(db, t.projectId);
  replaceChunks(db, t, id, index, sub.summary);
  for (const f of index.features) touched.add(f.code);
  for (const d of index.docs) for (const code of d.features ?? []) touched.add(code);
  rebuildFeatureSearch(db, t.projectId, [...touched]);
  return { id, status };
}

/** Codes whose search text this repo-branch feeds before its data is replaced: its features and the codes in its repo docs. */
function featureCodesOf(db: Database, t: Target): Set<string> {
  const rows = db.query(
    `SELECT code FROM features WHERE repo_state_key = ?1
     UNION SELECT j.value FROM chunks c JOIN submissions s ON s.id = c.submission_id, json_each(c.features_json) j
       WHERE c.origin = 'repo-doc' AND s.kind = 'code-index' AND s.project_id = ?2 AND s.repo = ?3 AND s.branch = ?4`,
  ).all(`${t.projectId}|${t.repo}|${t.branch}`, t.projectId, t.repo, t.branch) as { code: string }[];
  return new Set(rows.map((r) => r.code));
}

function replaceIndexRows(db: Database, rsk: string, index: IndexJson): void {
  clearIndexRows(db, rsk);
  for (const spec of TABLES) {
    const marks = (n: number) => Array(n).fill("?").join(", ");
    const insert = db.prepare(`INSERT INTO ${spec.table}(repo_state_key, ${spec.cols.join(", ")}) VALUES (?, ${marks(spec.cols.length)})`);
    const fts = spec.fts && db.prepare(`INSERT INTO ${spec.fts.table}(rowid, ${spec.fts.cols.join(", ")}) VALUES (?, ${marks(spec.fts.cols.length)})`);
    for (const row of index[spec.key] as Record<string, any>[]) {
      const rowid = insert.run(rsk, ...spec.values(row)).lastInsertRowid;
      if (fts) fts.run(rowid, ...spec.fts!.values(row));
    }
  }
  insertPaths(db, rsk, index.files);
}

/** Drops earlier `repo-doc` chunks of this repo-branch; adds this submission's docs and summary. */
function replaceChunks(db: Database, t: Target, id: number, index: IndexJson, summary: string): void {
  const oldRepoDocs = `SELECT c.id FROM chunks c JOIN submissions s ON s.id = c.submission_id
    WHERE c.origin = 'repo-doc' AND s.kind = 'code-index' AND s.project_id = ? AND s.repo = ? AND s.branch = ?`;
  db.query(`DELETE FROM chunks_fts WHERE rowid IN (${oldRepoDocs})`).run(t.projectId, t.repo, t.branch);
  db.query(`DELETE FROM chunks WHERE id IN (${oldRepoDocs})`).run(t.projectId, t.repo, t.branch);

  const add = chunkInserter(db, t.projectId, id);
  for (const d of index.docs) add({ file: d.file, heading: d.heading ?? "", text: d.text, features: d.features ?? [], line: d.loc.line }, "repo-doc");
  add({ file: "summary.md", heading: "", text: summary, features: [], line: 1 }, "summary");
}

export type NewChunk = { file: string; heading: string; text: string; features: string[]; line: number };

/** Returns a function that inserts one chunk and its FTS row (rowid = chunk id). */
export function chunkInserter(db: Database, projectId: number, submissionId: number) {
  const insert = db.prepare(
    `INSERT INTO chunks(submission_id, project_id, file, heading, text, features_json, line, origin) VALUES (?, ?, ?, ?, ?, ?, ?, ?)`,
  );
  const fts = db.prepare("INSERT INTO chunks_fts(rowid, text, heading) VALUES (?, ?, ?)");
  return (c: NewChunk, origin: string): void => {
    const rowid = insert.run(submissionId, projectId, c.file, c.heading, c.text, JSON.stringify(c.features), c.line, origin).lastInsertRowid;
    fts.run(rowid, c.text, c.heading);
  };
}

/** Cleanup on a failure path: must not hide the error being rethrown. */
export function removeQuietly(dir: string): void {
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

export type DocumentSubmission = { user: AuthUser; project: string; filename: string; bytes: Uint8Array; note?: string };
export type SessionNoteSubmission = { user: AuthUser; project: string; repo: string; branch: string; commit: string; text: string };

/** Chunking needs only the feature regex, so the defaults (no ctxhub.json) are enough. */
const DOC_CONFIG = loadConfig("/nonexistent");

/**
 * Stores a spec file dropped into chat. Text is extracted and checked for secrets before
 * anything is written; a file with no text layer is stored with 0 chunks and `reason: "no_text"`.
 */
export async function ingestDocument(
  db: Database, dataDir: string, sub: DocumentSubmission,
): Promise<{ id: number; chunks: number; reason?: "no_text" }> {
  const projectId = projectIdOf(db, sub.project);
  const filename = sub.filename.split(/[\\/]/).pop() || "document";
  const { text, reason } = await extractText(filename, sub.bytes);
  if (reason === "unsupported") throw new HttpError(422, "unsupported");
  if (scanSecrets(text).length || (sub.note && scanSecrets(sub.note).length)) throw new HttpError(422, "secret_found");

  const chunks = reason ? [] : chunkMarkdown(filename, text, DOC_CONFIG);
  const meta = { filename, bytes: sub.bytes.length, ...(sub.note ? { note: sub.note } : {}) };
  const id = storeSubmission(db, dataDir, {
    projectId, kind: "document", userId: sub.user.id, repo: "", branch: "", commit: "", meta,
    files: { [filename]: sub.bytes },
    chunks: chunks.map((c) => ({ file: filename, heading: c.heading, text: c.text, features: c.features, line: c.loc.line })),
    origin: "document",
  });
  return reason ? { id, chunks: 0, reason } : { id, chunks: chunks.length };
}

/** Stores a dev's end-of-session note as a single searchable chunk. */
export function ingestSessionNote(db: Database, dataDir: string, sub: SessionNoteSubmission): { id: number } {
  const projectId = projectIdOf(db, sub.project);
  if (scanSecrets(sub.text).length) throw new HttpError(422, "secret_found");
  const id = storeSubmission(db, dataDir, {
    projectId, kind: "session-note", userId: sub.user.id, repo: sub.repo, branch: sub.branch, commit: sub.commit, meta: null,
    files: { "note.md": sub.text },
    chunks: [{ file: "note.md", heading: "", text: sub.text, features: extractFeatureCodes(sub.text, DOC_CONFIG), line: 1 }],
    origin: "note",
  });
  return { id };
}

function projectIdOf(db: Database, slug: string): number {
  const project = db.query("SELECT id FROM projects WHERE slug = ?").get(slug) as { id: number } | null;
  if (!project) throw new HttpError(404, "project_not_found");
  return project.id;
}

type NewSubmission = {
  projectId: number; kind: string; userId: number; repo: string; branch: string; commit: string;
  meta: object | null; files: Record<string, Uint8Array | string>; chunks: NewChunk[]; origin: string;
  /** Extra rows tied to the submission, written inside the same transaction. */
  extra?: (id: number) => void;
};

/** Submission row, payload files and chunks in one transaction; files are removed if it fails. */
export function storeSubmission(db: Database, dataDir: string, n: NewSubmission): number {
  let payloadDir: string | undefined;
  try {
    return db.transaction(() => {
      const id = Number(
        db.query(
          `INSERT INTO submissions(project_id, kind, submitter_id, repo, branch, "commit", meta_json) VALUES (?, ?, ?, ?, ?, ?, ?)`,
        ).run(n.projectId, n.kind, n.userId, n.repo, n.branch, n.commit, n.meta && JSON.stringify(n.meta)).lastInsertRowid,
      );
      const payloadPath = join("submissions", String(id));
      payloadDir = join(dataDir, payloadPath);
      mkdirSync(payloadDir, { recursive: true });
      for (const [name, data] of Object.entries(n.files)) writeFileSync(join(payloadDir, name), data);
      db.query("UPDATE submissions SET payload_path = ? WHERE id = ?").run(payloadPath, id);
      const add = chunkInserter(db, n.projectId, id);
      for (const c of n.chunks) add(c, n.origin);
      n.extra?.(id);
      if (n.origin === "document") {
        const codes = [...new Set(n.chunks.flatMap((c) => c.features))];
        if (codes.length) rebuildFeatureSearch(db, n.projectId, codes);
      }
      return id;
    })();
  } catch (e) {
    if (payloadDir) removeQuietly(payloadDir);
    throw e;
  }
}
