import type { Database } from "bun:sqlite";

/** Per-submission tables of the code graph. `src/` keeps these beside the old index tables, which they never touch. */
const GRAPH_SCHEMA = `
CREATE TABLE IF NOT EXISTS g_file (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, path TEXT NOT NULL, language TEXT NOT NULL, hash TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_g_file_sub ON g_file(submission_id, path);
CREATE TABLE IF NOT EXISTS g_symbol (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, sym_id TEXT NOT NULL, kind TEXT NOT NULL, name TEXT NOT NULL,
  qualified TEXT NOT NULL, file TEXT NOT NULL, line INTEGER NOT NULL, end_line INTEGER NOT NULL, summary TEXT, module TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_g_symbol_sub ON g_symbol(submission_id, sym_id);
CREATE TABLE IF NOT EXISTS g_edge (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, src TEXT NOT NULL, dst TEXT NOT NULL, kind TEXT NOT NULL,
  confidence TEXT NOT NULL, reason TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_g_edge_dst ON g_edge(submission_id, dst, kind);
CREATE INDEX IF NOT EXISTS idx_g_edge_src ON g_edge(submission_id, src, kind);
CREATE TABLE IF NOT EXISTS g_route (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, verb TEXT NOT NULL, path TEXT NOT NULL, handler TEXT NOT NULL, framework TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_g_route_sub ON g_route(submission_id, handler);
CREATE TABLE IF NOT EXISTS g_entity (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, entity_id TEXT NOT NULL, name TEXT NOT NULL, table_name TEXT,
  file TEXT NOT NULL, line INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_g_entity_sub ON g_entity(submission_id, entity_id);
CREATE TABLE IF NOT EXISTS g_flow (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, flow_id TEXT NOT NULL, label TEXT NOT NULL, entry TEXT NOT NULL,
  terminal TEXT NOT NULL, kind TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_g_flow_sub ON g_flow(submission_id, flow_id);
CREATE TABLE IF NOT EXISTS g_flow_step (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, flow_id TEXT NOT NULL, idx INTEGER NOT NULL, symbol TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_g_flow_step_sub ON g_flow_step(submission_id, flow_id, idx);
CREATE TABLE IF NOT EXISTS g_unresolved (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, symbol TEXT NOT NULL, cause TEXT NOT NULL, count INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_g_unresolved_sub ON g_unresolved(submission_id, symbol);
CREATE TABLE IF NOT EXISTS g_contract (
  id INTEGER PRIMARY KEY, submission_id INTEGER NOT NULL, role TEXT NOT NULL, verb TEXT NOT NULL, path TEXT NOT NULL, symbol TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_g_contract_sub ON g_contract(submission_id, role);
CREATE TABLE IF NOT EXISTS g_link (
  provider_contract_id INTEGER NOT NULL, consumer_contract_id INTEGER NOT NULL, match TEXT NOT NULL, confidence TEXT NOT NULL,
  PRIMARY KEY (provider_contract_id, consumer_contract_id)
);
CREATE INDEX IF NOT EXISTS idx_g_link_consumer ON g_link(consumer_contract_id);
CREATE VIRTUAL TABLE IF NOT EXISTS g_symbol_fts USING fts5(name, qualified, summary, route, tokenize='unicode61 remove_diacritics 2');
`;

/** Creates the `g_*` tables when missing. Safe to call on every open. */
export function ensureGraphSchema(db: Database): void {
  db.exec(GRAPH_SCHEMA);
}
