-- Bun hub schema at commit efc215b: what openDb() in src/db.ts leaves in a fresh hub.sqlite (user_version stays 0).
CREATE TABLE users (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE,
  role TEXT NOT NULL CHECK (role IN ('ba','dev','admin')),
  token_hash TEXT NOT NULL UNIQUE,
  created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  revoked_at TEXT
);
CREATE TABLE projects (
  id INTEGER PRIMARY KEY,
  slug TEXT NOT NULL UNIQUE,
  name TEXT NOT NULL,
  default_branch TEXT NOT NULL
);
CREATE TABLE submissions (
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
CREATE INDEX idx_submissions_project ON submissions(project_id, repo, branch);
CREATE TABLE repo_state (
  project_id INTEGER NOT NULL REFERENCES projects(id),
  repo TEXT NOT NULL,
  branch TEXT NOT NULL,
  submission_id INTEGER NOT NULL REFERENCES submissions(id),
  "commit" TEXT NOT NULL,
  ancestors_json TEXT NOT NULL DEFAULT '[]',
  updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  PRIMARY KEY (project_id, repo, branch)
);
CREATE TABLE features (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  code TEXT NOT NULL, module TEXT, name TEXT, files_json TEXT NOT NULL DEFAULT '[]'
);
CREATE TABLE endpoints (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  verb TEXT, route TEXT, controller TEXT, method TEXT, sends TEXT, feature TEXT,
  loc_file TEXT, loc_line INTEGER, loc_end_line INTEGER
);
CREATE TABLE handlers (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  request TEXT, handler TEXT, kind TEXT, feature TEXT, body TEXT,
  loc_file TEXT, loc_line INTEGER, loc_end_line INTEGER
);
CREATE TABLE services (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  interface TEXT, class TEXT, deps_json TEXT NOT NULL DEFAULT '[]', methods_json TEXT NOT NULL DEFAULT '[]',
  module TEXT, feature TEXT,
  loc_file TEXT, loc_line INTEGER, loc_end_line INTEGER
);
CREATE TABLE entities (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  table_name TEXT, module TEXT, props_json TEXT NOT NULL DEFAULT '[]',
  loc_file TEXT, loc_line INTEGER, loc_end_line INTEGER
);
CREATE TABLE migrations (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  date TEXT, feature TEXT, module TEXT, name TEXT, statements_json TEXT NOT NULL DEFAULT '[]',
  loc_file TEXT, loc_line INTEGER, loc_end_line INTEGER
);
CREATE TABLE reports (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL, code TEXT, file TEXT
);
CREATE TABLE tests (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL, file TEXT, module TEXT, feature TEXT
);
CREATE TABLE symbols (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  sym_id TEXT NOT NULL, kind TEXT NOT NULL, name TEXT NOT NULL, container TEXT, signature TEXT, body TEXT,
  attributes_json TEXT NOT NULL DEFAULT '[]', attr_args_json TEXT,
  feature TEXT, module TEXT,
  loc_file TEXT, loc_line INTEGER, loc_end_line INTEGER
);
CREATE TABLE calls (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  from_sym TEXT NOT NULL, to_sym TEXT NOT NULL, resolution TEXT
);
CREATE TABLE commits (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL,
  hash TEXT NOT NULL, date TEXT, author TEXT, message TEXT,
  features_json TEXT NOT NULL DEFAULT '[]', jira_json TEXT NOT NULL DEFAULT '[]', files_json TEXT NOT NULL DEFAULT '[]'
);
CREATE TABLE files (
  id INTEGER PRIMARY KEY, repo_state_key TEXT NOT NULL, path TEXT NOT NULL
);
CREATE INDEX idx_files_rsk ON files(repo_state_key);
CREATE INDEX idx_features_rsk ON features(repo_state_key);
CREATE INDEX idx_endpoints_rsk ON endpoints(repo_state_key);
CREATE INDEX idx_handlers_rsk ON handlers(repo_state_key);
CREATE INDEX idx_services_rsk ON services(repo_state_key);
CREATE INDEX idx_entities_rsk ON entities(repo_state_key);
CREATE INDEX idx_migrations_rsk ON migrations(repo_state_key);
CREATE INDEX idx_reports_rsk ON reports(repo_state_key);
CREATE INDEX idx_tests_rsk ON tests(repo_state_key);
CREATE INDEX idx_symbols_rsk ON symbols(repo_state_key);
CREATE INDEX idx_calls_rsk ON calls(repo_state_key);
CREATE INDEX idx_commits_rsk ON commits(repo_state_key);
CREATE TABLE chunks (
  id INTEGER PRIMARY KEY,
  submission_id INTEGER REFERENCES submissions(id),
  project_id INTEGER NOT NULL REFERENCES projects(id),
  file TEXT, heading TEXT, text TEXT, features_json TEXT NOT NULL DEFAULT '[]', line INTEGER,
  origin TEXT NOT NULL DEFAULT 'document' -- 'summary' | 'repo-doc' | 'document' | 'note'
);
CREATE TABLE tool_log (
  id INTEGER PRIMARY KEY,
  user_id INTEGER REFERENCES users(id),
  tool TEXT NOT NULL, args_json TEXT, result_count INTEGER,
  created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);
CREATE TABLE usage (
  id INTEGER PRIMARY KEY,
  at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
  user_id INTEGER REFERENCES users(id),
  agent_session TEXT, tool TEXT NOT NULL, mode TEXT,
  served_bytes INTEGER NOT NULL, source_bytes INTEGER NOT NULL
);
CREATE INDEX idx_usage_at ON usage(at);
CREATE TABLE repos (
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
CREATE TABLE work_notes (
  submission_id INTEGER PRIMARY KEY REFERENCES submissions(id),
  session_id TEXT NOT NULL, auto INTEGER NOT NULL, dirty INTEGER NOT NULL,
  refs_json TEXT NOT NULL, sections_json TEXT,
  agent TEXT
);
CREATE TABLE note_refs (
  submission_id INTEGER NOT NULL REFERENCES submissions(id),
  repo TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('file','symbol','feature','ticket')),
  value TEXT NOT NULL
);
CREATE INDEX idx_note_refs_lookup ON note_refs(repo, kind, value);
CREATE INDEX idx_note_refs_submission ON note_refs(submission_id);
CREATE TABLE knowledge (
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
CREATE VIRTUAL TABLE chunks_fts USING fts5(text, heading, tokenize="unicode61 remove_diacritics 2");
CREATE VIRTUAL TABLE features_fts USING fts5(code, name, tokenize="unicode61 remove_diacritics 2");
CREATE VIRTUAL TABLE symbols_fts USING fts5(name, signature, body, tokenize="unicode61 remove_diacritics 2");
CREATE VIRTUAL TABLE paths_fts USING fts5(text, kind UNINDEXED, ref UNINDEXED, repo_state_key UNINDEXED, tokenize="trigram");
CREATE VIRTUAL TABLE commits_fts USING fts5(message, tokenize="unicode61 remove_diacritics 2");
CREATE TABLE feature_search (
  id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL REFERENCES projects(id), code TEXT NOT NULL, text TEXT NOT NULL,
  UNIQUE (project_id, code)
);
CREATE VIRTUAL TABLE feature_search_fts USING fts5(text, tokenize="unicode61 remove_diacritics 2");
CREATE TABLE g_file (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, path TEXT NOT NULL, language TEXT NOT NULL, hash TEXT NOT NULL
);
CREATE INDEX idx_g_file_sub ON g_file(submission_id, path);
CREATE TABLE g_symbol (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, sym_id TEXT NOT NULL, kind TEXT NOT NULL, name TEXT NOT NULL,
  qualified TEXT NOT NULL, file TEXT NOT NULL, line INTEGER NOT NULL, end_line INTEGER NOT NULL, summary TEXT, module TEXT NOT NULL
);
CREATE INDEX idx_g_symbol_sub ON g_symbol(submission_id, sym_id);
CREATE TABLE g_edge (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, src TEXT NOT NULL, dst TEXT NOT NULL, kind TEXT NOT NULL,
  confidence TEXT NOT NULL, reason TEXT NOT NULL
);
CREATE INDEX idx_g_edge_dst ON g_edge(submission_id, dst, kind);
CREATE INDEX idx_g_edge_src ON g_edge(submission_id, src, kind);
CREATE TABLE g_route (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, verb TEXT NOT NULL, path TEXT NOT NULL, handler TEXT NOT NULL, framework TEXT NOT NULL
);
CREATE INDEX idx_g_route_sub ON g_route(submission_id, handler);
CREATE TABLE g_entity (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, entity_id TEXT NOT NULL, name TEXT NOT NULL, table_name TEXT,
  file TEXT NOT NULL, line INTEGER NOT NULL
);
CREATE INDEX idx_g_entity_sub ON g_entity(submission_id, entity_id);
CREATE TABLE g_flow (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, flow_id TEXT NOT NULL, label TEXT NOT NULL, entry TEXT NOT NULL,
  terminal TEXT NOT NULL, kind TEXT NOT NULL
);
CREATE INDEX idx_g_flow_sub ON g_flow(submission_id, flow_id);
CREATE TABLE g_flow_step (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, flow_id TEXT NOT NULL, idx INTEGER NOT NULL, symbol TEXT NOT NULL
);
CREATE INDEX idx_g_flow_step_sub ON g_flow_step(submission_id, flow_id, idx);
CREATE TABLE g_unresolved (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, symbol TEXT NOT NULL, cause TEXT NOT NULL, count INTEGER NOT NULL
);
CREATE INDEX idx_g_unresolved_sub ON g_unresolved(submission_id, symbol);
CREATE TABLE g_contract (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, role TEXT NOT NULL, verb TEXT NOT NULL, path TEXT NOT NULL, symbol TEXT NOT NULL
);
CREATE INDEX idx_g_contract_sub ON g_contract(submission_id, role);
CREATE TABLE g_link (
  provider_contract_id INTEGER NOT NULL, consumer_contract_id INTEGER NOT NULL, match TEXT NOT NULL, confidence TEXT NOT NULL,
  PRIMARY KEY (provider_contract_id, consumer_contract_id)
);
CREATE INDEX idx_g_link_consumer ON g_link(consumer_contract_id);
CREATE VIRTUAL TABLE g_symbol_fts USING fts5(name, qualified, summary, route, tokenize='unicode61 remove_diacritics 2');
CREATE TABLE fs_meta (
  submission_id INTEGER PRIMARY KEY,
  project_id INTEGER NOT NULL,
  producer TEXT NOT NULL,
  hub_threshold INTEGER NOT NULL,
  node_count INTEGER NOT NULL,
  edge_count INTEGER NOT NULL,
  community_count INTEGER NOT NULL
);
CREATE TABLE fs_community (
  submission_id INTEGER NOT NULL,
  project_id INTEGER NOT NULL,
  community_id INTEGER NOT NULL,
  label TEXT NOT NULL,
  cohesion REAL NOT NULL,
  node_count INTEGER NOT NULL,
  top_nodes_json TEXT NOT NULL,
  PRIMARY KEY (submission_id, community_id)
);
CREATE TABLE fs_node (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  submission_id INTEGER NOT NULL,
  project_id INTEGER NOT NULL,
  node_id TEXT NOT NULL,
  label TEXT NOT NULL,
  file TEXT NOT NULL,
  line INTEGER NOT NULL,
  kind TEXT NOT NULL,
  community_id INTEGER NOT NULL,
  degree INTEGER NOT NULL,
  search_text TEXT NOT NULL,
  UNIQUE (submission_id, node_id)
);
CREATE INDEX idx_fs_node_sub_file ON fs_node(submission_id, file);
CREATE INDEX idx_fs_node_sub_comm ON fs_node(submission_id, community_id);
CREATE TABLE fs_edge (
  submission_id INTEGER NOT NULL,
  project_id INTEGER NOT NULL,
  src TEXT NOT NULL,
  dst TEXT NOT NULL,
  relation TEXT NOT NULL,
  confidence TEXT NOT NULL,
  weight REAL NOT NULL
);
CREATE INDEX idx_fs_edge_src ON fs_edge(submission_id, src);
CREATE INDEX idx_fs_edge_dst ON fs_edge(submission_id, dst);
CREATE VIRTUAL TABLE fs_node_fts USING fts5(
  label,
  file,
  tokenize='unicode61 remove_diacritics 2 tokenchars ''_'''
);
CREATE VIRTUAL TABLE fs_node_trigram USING fts5(
  search_text,
  tokenize='trigram'
);
CREATE INDEX idx_chunks_knowledge ON chunks(submission_id) WHERE origin = 'knowledge';
CREATE TABLE session (
  id INTEGER PRIMARY KEY, agent_session TEXT NOT NULL, agent TEXT NOT NULL, project_id INTEGER NOT NULL REFERENCES projects(id),
  repo TEXT NOT NULL, branch TEXT NOT NULL, head TEXT NOT NULL, started_at TEXT NOT NULL, last_at TEXT NOT NULL,
  UNIQUE (agent, agent_session, repo)
);
CREATE TABLE session_record (
  id INTEGER PRIMARY KEY, session_id INTEGER NOT NULL REFERENCES session(id), seq INTEGER NOT NULL, kind TEXT NOT NULL,
  label TEXT NOT NULL, text TEXT, file TEXT, line INTEGER, end_line INTEGER, exit_code INTEGER, at TEXT NOT NULL,
  epoch TEXT NOT NULL DEFAULT '', received_at TEXT NOT NULL,
  UNIQUE (session_id, epoch, seq)
);
CREATE INDEX idx_session_record_received ON session_record(received_at);
CREATE INDEX idx_session_last ON session(last_at);
CREATE VIRTUAL TABLE session_record_fts USING fts5(text, tokenize="unicode61 remove_diacritics 2");
CREATE TABLE candidate (
  id INTEGER PRIMARY KEY, project_id INTEGER NOT NULL, repo TEXT NOT NULL, session_id INTEGER NOT NULL, record_id INTEGER NOT NULL,
  text TEXT NOT NULL, evidence_json TEXT NOT NULL, state TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending','accepted','rejected')),
  created_at TEXT NOT NULL, UNIQUE (record_id)
);
CREATE INDEX idx_candidate_project ON candidate(project_id, state);
