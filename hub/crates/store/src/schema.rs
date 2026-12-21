//! Schema of the hub database. The user tables are the DDL of the Bun hub (src/db.ts, sessions.ts, candidates.ts)
//! unchanged, so a Bun file opens as it is; the code graph lives in the unified `node`/`edge` tables.
//! `rsk` = "<project_id>|<repo>|<branch>" (the old repo_state_key). FTS tables are standalone: whoever writes a base row
//! writes the FTS row with rowid = base id.

/// Written to `PRAGMA user_version`. 1 = Bun hub, 2 = unified graph.
pub const SCHEMA_VERSION: i64 = 2;

pub const SCHEMA: &str = r#"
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

CREATE TABLE IF NOT EXISTS tool_log (
  id INTEGER PRIMARY KEY,
  user_id INTEGER REFERENCES users(id),
  tool TEXT NOT NULL, args_json TEXT, result_count INTEGER,
  created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);

-- Usage measures: sizes only, never query or answer text (see usage.rs).
CREATE TABLE IF NOT EXISTS usage (
  id INTEGER PRIMARY KEY,
  at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  user_id INTEGER REFERENCES users(id),
  agent_session TEXT, tool TEXT NOT NULL, mode TEXT,
  served_bytes INTEGER NOT NULL, source_bytes INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_usage_at ON usage(at);

-- Enrolment: one row per repo, keyed by its normalised git origin (see repos.rs).
CREATE TABLE IF NOT EXISTS repos (
  id INTEGER PRIMARY KEY,
  project_id INTEGER NOT NULL REFERENCES projects(id),
  name TEXT NOT NULL,
  origin TEXT NOT NULL UNIQUE,
  conventions TEXT NOT NULL,
  default_branch TEXT NOT NULL,
  exclude_json TEXT NOT NULL DEFAULT '[]',
  feature_regex TEXT NOT NULL, -- unused: features come from the code graph; kept so an older database needs no migration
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

CREATE TABLE IF NOT EXISTS session (
  id INTEGER PRIMARY KEY, agent_session TEXT NOT NULL, agent TEXT NOT NULL, project_id INTEGER NOT NULL REFERENCES projects(id),
  repo TEXT NOT NULL, branch TEXT NOT NULL, head TEXT NOT NULL, started_at TEXT NOT NULL, last_at TEXT NOT NULL,
  UNIQUE (agent, agent_session, repo)
);
CREATE TABLE IF NOT EXISTS session_record (
  id INTEGER PRIMARY KEY, session_id INTEGER NOT NULL REFERENCES session(id), seq INTEGER NOT NULL, kind TEXT NOT NULL,
  label TEXT NOT NULL, text TEXT, file TEXT, line INTEGER, end_line INTEGER, exit_code INTEGER, at TEXT NOT NULL,
  epoch TEXT NOT NULL DEFAULT '', received_at TEXT NOT NULL,
  UNIQUE (session_id, epoch, seq)
);
CREATE INDEX IF NOT EXISTS idx_session_record_received ON session_record(received_at);
CREATE INDEX IF NOT EXISTS idx_session_last ON session(last_at);
CREATE VIRTUAL TABLE IF NOT EXISTS session_record_fts USING fts5(text, tokenize="unicode61 remove_diacritics 2");

-- No foreign keys: the session log expires on its own clock and a candidate keeps its own copy of the text.
CREATE TABLE IF NOT EXISTS candidate (
  id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, repo TEXT NOT NULL, session_id INTEGER NOT NULL, record_id INTEGER NOT NULL,
  text TEXT NOT NULL, evidence_json TEXT NOT NULL, state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','accepted','rejected')),
  created_at TEXT NOT NULL, UNIQUE (record_id)
);
CREATE INDEX IF NOT EXISTS idx_candidate_project ON candidate(project_id, state);

-- Unified code graph. node.kind: file, symbol, route, endpoint, handler, service, entity, migration, report, test,
-- flow, contract, feature, community, doc, commit.
CREATE TABLE IF NOT EXISTS node (
  id INTEGER PRIMARY KEY, rsk TEXT, kind TEXT, key TEXT, name TEXT, qualified TEXT, file TEXT, line INTEGER, end_line INTEGER,
  lang TEXT, feature TEXT, module TEXT, attrs TEXT, file_hash TEXT,
  UNIQUE (rsk, kind, key)
);
CREATE TABLE IF NOT EXISTS edge (
  src INTEGER, dst INTEGER, kind TEXT, confidence TEXT, reason TEXT, weight REAL,
  PRIMARY KEY (src, dst, kind)
);
CREATE INDEX IF NOT EXISTS idx_edge_dst ON edge(dst, kind);
-- a symbol is looked up by its name, its qualified name or its file inside one repo-branch: without these the lookup scans every node of the rsk (38 ms against 1 ms on a 327k-node hub)
CREATE INDEX IF NOT EXISTS idx_node_name ON node(rsk, kind, name);
CREATE INDEX IF NOT EXISTS idx_node_qualified ON node(rsk, kind, qualified);
CREATE INDEX IF NOT EXISTS idx_node_file ON node(rsk, file);
-- contracts of one project, read by every ingest to relink them (a full scan of node before: 50 s on a 1.9M-node hub)
CREATE INDEX IF NOT EXISTS idx_node_contract ON node(rsk) WHERE kind = 'contract';
CREATE TABLE IF NOT EXISTS community (id INTEGER PRIMARY KEY, rsk TEXT, level INTEGER, label TEXT, size INTEGER, attrs TEXT);
CREATE TABLE IF NOT EXISTS summary (
  rsk TEXT, scope_kind TEXT, scope_key TEXT, body TEXT,
  PRIMARY KEY (rsk, scope_kind, scope_key)
);
-- origin as Bun's chunks.origin: 'summary' | 'repo-doc' | 'document' | 'note'
CREATE TABLE IF NOT EXISTS chunk (
  id INTEGER PRIMARY KEY, rsk TEXT, file TEXT, heading TEXT, text TEXT, features TEXT, line INTEGER,
  origin TEXT NOT NULL DEFAULT 'document',
  submission_id INTEGER -- the submission that brought the chunk (the migration keeps it)
);
CREATE VIRTUAL TABLE IF NOT EXISTS node_fts USING fts5(name, qualified, text, tokenize="unicode61 remove_diacritics 2");
CREATE VIRTUAL TABLE IF NOT EXISTS node_trigram USING fts5(name, file, tokenize="trigram");
-- Kind-scoped search tables, as the Bun hub had one FTS table per category (bm25 is computed over the category, not over every
-- node): symbol_fts = symbols the index lists, feature_fts = features, path_trigram = file paths and symbol names (one text
-- column, the kind is in node). node_fts and node_trigram stay the all-kinds tables (flows, discovery).
CREATE VIRTUAL TABLE IF NOT EXISTS symbol_fts USING fts5(name, qualified, text, tokenize="unicode61 remove_diacritics 2");
CREATE VIRTUAL TABLE IF NOT EXISTS feature_fts USING fts5(name, qualified, text, tokenize="unicode61 remove_diacritics 2");
CREATE VIRTUAL TABLE IF NOT EXISTS path_trigram USING fts5(text, tokenize="trigram");
CREATE VIRTUAL TABLE IF NOT EXISTS chunk_fts USING fts5(text, heading, tokenize="unicode61 remove_diacritics 2");
CREATE VIRTUAL TABLE IF NOT EXISTS commit_fts USING fts5(message, tokenize="unicode61 remove_diacritics 2");
-- Search text of a feature code across the whole project (src/feature-search.ts): code, module, endpoint and handler words,
-- tables, document headings and the titles of active knowledge items that name the feature. rowid of feature_text_fts = feature_text.id.
CREATE TABLE IF NOT EXISTS feature_text (
  id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, code TEXT NOT NULL, text TEXT NOT NULL,
  UNIQUE (project_id, code)
);
CREATE VIRTUAL TABLE IF NOT EXISTS feature_text_fts USING fts5(text, tokenize="unicode61 remove_diacritics 2");
"#;
