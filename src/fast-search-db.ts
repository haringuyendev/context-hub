import type { Database } from "bun:sqlite";

export const FAST_SEARCH_SCHEMA = `
CREATE TABLE IF NOT EXISTS fs_meta (
  submission_id INTEGER PRIMARY KEY,
  project_id INTEGER NOT NULL,
  producer TEXT NOT NULL,
  hub_threshold INTEGER NOT NULL,
  node_count INTEGER NOT NULL,
  edge_count INTEGER NOT NULL,
  community_count INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS fs_community (
  submission_id INTEGER NOT NULL,
  project_id INTEGER NOT NULL,
  community_id INTEGER NOT NULL,
  label TEXT NOT NULL,
  cohesion REAL NOT NULL,
  node_count INTEGER NOT NULL,
  top_nodes_json TEXT NOT NULL,
  PRIMARY KEY (submission_id, community_id)
);

CREATE TABLE IF NOT EXISTS fs_node (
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

CREATE INDEX IF NOT EXISTS idx_fs_node_sub_file ON fs_node(submission_id, file);
CREATE INDEX IF NOT EXISTS idx_fs_node_sub_comm ON fs_node(submission_id, community_id);

CREATE TABLE IF NOT EXISTS fs_edge (
  submission_id INTEGER NOT NULL,
  project_id INTEGER NOT NULL,
  src TEXT NOT NULL,
  dst TEXT NOT NULL,
  relation TEXT NOT NULL,
  confidence TEXT NOT NULL,
  weight REAL NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_fs_edge_src ON fs_edge(submission_id, src);
CREATE INDEX IF NOT EXISTS idx_fs_edge_dst ON fs_edge(submission_id, dst);

CREATE VIRTUAL TABLE IF NOT EXISTS fs_node_fts USING fts5(
  label,
  file,
  tokenize='unicode61 remove_diacritics 2 tokenchars ''_'''
);

CREATE VIRTUAL TABLE IF NOT EXISTS fs_node_trigram USING fts5(
  search_text,
  tokenize='trigram'
);
`;

export function ensureFastSearchSchema(db: Database): void {
  db.exec(FAST_SEARCH_SCHEMA);
}
