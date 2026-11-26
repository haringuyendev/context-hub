import { Database } from "bun:sqlite";
import { mkdirSync } from "node:fs";
import { dirname } from "node:path";
import { ensureFeatureSearch } from "./feature-search.ts";
import { ensureFastSearchSchema } from "./fast-search-db.ts";
import { ensureGraphSchema } from "./graph-db.ts";
import { ensureKnowledgeChunks } from "./knowledge.ts";
import { ensureSessionSchema, purgeExpired, sessionDays } from "./sessions.ts";

// Index tables: one row per IndexJson item; nested/array fields are JSON text (*_json).
// repo_state_key = "<project_id>|<repo>|<branch>". FTS tables are standalone: Task 9 inserts
// and deletes FTS rows explicitly with rowid = base-table id.
const FTS_TOKENIZE = `tokenize="unicode61 remove_diacritics 2"`;

const SCHEMA = `
CREATE TABLE IF NOT EXISTS users (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE,
  role TEXT NOT NULL CHECK (role IN ('ba','dev','admin')),
  token_hash TEXT NOT NULL UNIQUE,
  created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  revoked_at TEXT
);
CREATE TABLE IF NOT EXISTS projects (
  id INTEGER PRIMARY KEY,
  slug TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL,
  default_branch TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS submissions (
  id INTEGER PRIMARY KEY,
  project_id INTEGER NOT NULL REFERENCES projects(id),
  kind TEXT NOT NULL,
  submitter_id INTEGER REFERENCES users(id),
  created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  repo TEXT NOT NULL,
  branch TEXT NOT NULL,
  "commit" TEXT NOT NULL,
  ancestors_json TEXT NOT NULL DEFAULT '[]',
  engine_version TEXT,
  summary TEXT,
  payload_path TEXT,
  payload_pruned INTEGER NOT NULL DEFAULT 0,
  divergent INTEGER NOT NULL DEFAULT 0,
  meta_json TEXT
);
CREATE INDEX IF NOT EXISTS idx_submissions_project ON submissions(project_id, repo, branch);
CREATE TABLE IF NOT EXISTS repo_state (
  project_id INTEGER NOT NULL REFERENCES projects(id),
  repo TEXT NOT NULL,
  branch TEXT NOT NULL,
  submission_id INTEGER NOT NULL REFERENCES submissions(id),
  "commit" TEXT NOT NULL,
  ancestors_json TEXT NOT NULL DEFAULT '[]',
  updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  PRIMARY KEY (project_id, repo, branch)
);

CREATE TABLE IF NOT EXISTS features (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  code TEXT NOT NULL, module TEXT, name TEXT, files_json TEXT NOT NULL DEFAULT '[]'
);
CREATE TABLE IF NOT EXISTS endpoints (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  verb TEXT, route TEXT, controller TEXT, method TEXT, sends TEXT, feature TEXT,
  loc_file TEXT, loc_line INTEGER, loc_end_line INTEGER
);
CREATE TABLE IF NOT EXISTS handlers (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  request TEXT, handler TEXT, kind TEXT, feature TEXT, body TEXT,
  loc_file TEXT, loc_line INTEGER, loc_end_line INTEGER
);
CREATE TABLE IF NOT EXISTS services (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  interface TEXT, class TEXT, deps_json TEXT NOT NULL DEFAULT '[]', methods_json TEXT NOT NULL DEFAULT '[]',
  module TEXT, feature TEXT,
  loc_file TEXT, loc_line INTEGER, loc_end_line INTEGER
);
CREATE TABLE IF NOT EXISTS entities (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  table_name TEXT, module TEXT, props_json TEXT NOT NULL DEFAULT '[]',
  loc_file TEXT, loc_line INTEGER, loc_end_line INTEGER
);
CREATE TABLE IF NOT EXISTS migrations (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  date TEXT, feature TEXT, module TEXT, name TEXT, statements_json TEXT NOT NULL DEFAULT '[]',
  loc_file TEXT, loc_line INTEGER, loc_end_line INTEGER
);
CREATE TABLE IF NOT EXISTS reports (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL, code TEXT, file TEXT
);
CREATE TABLE IF NOT EXISTS tests (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL, file TEXT, module TEXT, feature TEXT
);
CREATE TABLE IF NOT EXISTS symbols (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  sym_id TEXT NOT NULL, kind TEXT NOT NULL, name TEXT NOT NULL, container TEXT, signature TEXT, body TEXT,
  attributes_json TEXT NOT NULL DEFAULT '[]', attr_args_json TEXT,
  feature TEXT, module TEXT,
  loc_file TEXT, loc_line INTEGER, loc_end_line INTEGER
);
CREATE TABLE IF NOT EXISTS calls (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  from_sym TEXT NOT NULL, to_sym TEXT NOT NULL, resolution TEXT
);
CREATE TABLE IF NOT EXISTS commits (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  hash TEXT NOT NULL, date TEXT, author TEXT, message TEXT,
  features_json TEXT NOT NULL DEFAULT '[]', jira_json TEXT NOT NULL DEFAULT '[]', files_json TEXT NOT NULL DEFAULT '[]'
);
CREATE TABLE IF NOT EXISTS files (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL, path TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_files_rsk ON files(repo_state_key);
CREATE INDEX IF NOT EXISTS idx_features_rsk ON features(repo_state_key);
CREATE INDEX IF NOT EXISTS idx_endpoints_rsk ON endpoints(repo_state_key);
CREATE INDEX IF NOT EXISTS idx_handlers_rsk ON handlers(repo_state_key);
CREATE INDEX IF NOT EXISTS idx_services_rsk ON services(repo_state_key);
CREATE INDEX IF NOT EXISTS idx_entities_rsk ON entities(repo_state_key);
CREATE INDEX IF NOT EXISTS idx_migrations_rsk ON migrations(repo_state_key);
CREATE INDEX IF NOT EXISTS idx_reports_rsk ON reports(repo_state_key);
CREATE INDEX IF NOT EXISTS idx_tests_rsk ON tests(repo_state_key);
CREATE INDEX IF NOT EXISTS idx_symbols_rsk ON symbols(repo_state_key);
CREATE INDEX IF NOT EXISTS idx_calls_rsk ON calls(repo_state_key);
CREATE INDEX IF NOT EXISTS idx_commits_rsk ON commits(repo_state_key);

CREATE TABLE IF NOT EXISTS chunks (
  id INTEGER PRIMARY KEY,
  submission_id INTEGER REFERENCES submissions(id),
  project_id INTEGER NOT NULL REFERENCES projects(id),
  file TEXT, heading TEXT, text TEXT, features_json TEXT NOT NULL DEFAULT '[]', line INTEGER,
  origin TEXT NOT NULL DEFAULT 'document' -- 'summary' | 'repo-doc' | 'document' | 'note'
);
CREATE TABLE IF NOT EXISTS tool_log (
  id INTEGER PRIMARY KEY,
  user_id INTEGER REFERENCES users(id),
  tool TEXT NOT NULL, args_json TEXT, result_count INTEGER,
  created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);

-- Usage measures: sizes only, never query or answer text (see usage.ts).
CREATE TABLE IF NOT EXISTS usage (
  id INTEGER PRIMARY KEY,
  at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  user_id INTEGER REFERENCES users(id),
  agent_session TEXT, tool TEXT NOT NULL, mode TEXT,
  served_bytes INTEGER NOT NULL, source_bytes INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_usage_at ON usage(at);

-- Enrolment: one row per repo, keyed by its normalised git origin (see repos.ts).
CREATE TABLE IF NOT EXISTS repos (
  id INTEGER PRIMARY KEY,
  project_id INTEGER NOT NULL REFERENCES projects(id),
  name TEXT NOT NULL,
  origin TEXT NOT NULL UNIQUE,
  conventions TEXT NOT NULL,
  default_branch TEXT NOT NULL,
  exclude_json TEXT NOT NULL DEFAULT '[]',
  feature_regex TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  UNIQUE (project_id, name)
);

-- Work notes (kind 'work-note'): session metadata plus structured references to query by repo, file, symbol.
CREATE TABLE IF NOT EXISTS work_notes (
  submission_id INTEGER PRIMARY KEY REFERENCES submissions(id),
  session_id TEXT NOT NULL, auto INTEGER NOT NULL, dirty INTEGER NOT NULL,
  refs_json TEXT NOT NULL, sections_json TEXT,
  agent TEXT
);
CREATE TABLE IF NOT EXISTS note_refs (
  submission_id INTEGER NOT NULL REFERENCES submissions(id),
  repo TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('file','symbol','feature','ticket')),
  value TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_note_refs_lookup ON note_refs(repo, kind, value);
CREATE INDEX IF NOT EXISTS idx_note_refs_submission ON note_refs(submission_id);

-- Knowledge items (submission kind 'knowledge'): one row per version of an item, kept for good.
-- repo '' = the item belongs to the project; the current item is the highest version of its key.
-- status and superseded_by describe the item as of that version; only the newest row is read as current.
CREATE TABLE IF NOT EXISTS knowledge (
  submission_id INTEGER PRIMARY KEY REFERENCES submissions(id),
  project_id INTEGER NOT NULL REFERENCES projects(id),
  repo TEXT NOT NULL,
  key TEXT NOT NULL,
  version INTEGER NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('decision','convention','fact','guide')),
  title TEXT NOT NULL,
  body TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('active','superseded','retired','rejected')),
  superseded_by TEXT,
  agent TEXT,
  refs_json TEXT NOT NULL,
  source_session INTEGER,
  UNIQUE (project_id, repo, key, version)
);

CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts USING fts5(text, heading, ${FTS_TOKENIZE});
CREATE VIRTUAL TABLE IF NOT EXISTS features_fts USING fts5(code, name, ${FTS_TOKENIZE});
CREATE VIRTUAL TABLE IF NOT EXISTS symbols_fts USING fts5(name, signature, body, ${FTS_TOKENIZE});
-- File paths and symbol names for partial-name search: ref is files.id or symbols.id by kind.
CREATE VIRTUAL TABLE IF NOT EXISTS paths_fts USING fts5(text, kind UNINDEXED, ref UNINDEXED, repo_state_key UNINDEXED, tokenize="trigram");
CREATE VIRTUAL TABLE IF NOT EXISTS commits_fts USING fts5(message, ${FTS_TOKENIZE});
-- Folded words that name a feature (code, controller, route, handler, tables, document headings); feature_search_fts shares its rowid.
CREATE TABLE IF NOT EXISTS feature_search (
  id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL REFERENCES projects(id), code TEXT NOT NULL, text TEXT NOT NULL,
  UNIQUE (project_id, code)
);
CREATE VIRTUAL TABLE IF NOT EXISTS feature_search_fts USING fts5(text, ${FTS_TOKENIZE});
`;

/**
 * DBs created before the 'rejected' status and knowledge.source_session existed: a CHECK cannot be altered, so the table is
 * rebuilt once (copying every row as it is); the column is added the same way as the others above.
 */
function migrateKnowledge(db: Database): void {
  // Everything is read after the write lock is taken, so two processes opening the same old file cannot both rebuild.
  db.transaction(() => {
    const sql = (db.query("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'knowledge'").get() as { sql: string } | null)?.sql ?? "";
    if (sql !== "" && !sql.includes("'rejected'")) {
      const names = (db.query("PRAGMA table_info(knowledge)").all() as { name: string }[]).map((c) => c.name).join(", ");
      const next = sql.replace(/'superseded'\s*,\s*'retired'/, "'superseded','retired','rejected'").replace(/CREATE TABLE\s+(IF NOT EXISTS\s+)?"?knowledge"?/, "CREATE TABLE knowledge_new");
      if (!next.includes("'rejected'")) throw new Error("knowledge table: cannot add the 'rejected' status, its CHECK does not look as expected; migrate by hand");
      db.run("DROP TABLE IF EXISTS knowledge_new");
      db.run(next);
      db.run(`INSERT INTO knowledge_new(${names}) SELECT ${names} FROM knowledge`);
      db.run("DROP TABLE knowledge");
      db.run("ALTER TABLE knowledge_new RENAME TO knowledge");
    }
    const cols = db.query("PRAGMA table_info(knowledge)").all() as { name: string }[];
    if (!cols.some((c) => c.name === "source_session")) db.run("ALTER TABLE knowledge ADD COLUMN source_session INTEGER");
  }).immediate();
}

export function openDb(path: string): Database {
  if (path !== ":memory:") mkdirSync(dirname(path), { recursive: true });
  const db = new Database(path, { create: true });
  db.run("PRAGMA journal_mode=WAL");
  db.run("PRAGMA foreign_keys=ON");
  db.run("PRAGMA busy_timeout=5000"); // another process opening or migrating the same file is waited for, not refused
  db.exec(SCHEMA);
  ensureGraphSchema(db);
  ensureFastSearchSchema(db);
  // DBs created before chunks.origin existed: CREATE TABLE IF NOT EXISTS left the old shape.
  const chunkCols = db.query("PRAGMA table_info(chunks)").all() as { name: string }[];
  if (!chunkCols.some((c) => c.name === "origin")) {
    db.run("ALTER TABLE chunks ADD COLUMN origin TEXT NOT NULL DEFAULT 'document'");
  }
  // DBs created before work_notes.agent existed.
  const noteCols = db.query("PRAGMA table_info(work_notes)").all() as { name: string }[];
  if (!noteCols.some((c) => c.name === "agent")) db.run("ALTER TABLE work_notes ADD COLUMN agent TEXT");
  migrateKnowledge(db);
  // Only knowledge chunks are indexed, so the index stays small and is built over `chunks` once; after the origin column exists.
  db.run("CREATE INDEX IF NOT EXISTS idx_chunks_knowledge ON chunks(submission_id) WHERE origin = 'knowledge'");
  // Items stored before their search text was written become searchable; nothing to do on a hub that is up to date.
  ensureKnowledgeChunks(db);
  // Features indexed before their search text existed become findable by keyword without re-indexing.
  ensureFeatureSearch(db);
  // Session log: created beside the rest, and records past the retention window go when the hub opens.
  ensureSessionSchema(db);
  purgeExpired(db, new Date(), sessionDays());
  return db;
}
