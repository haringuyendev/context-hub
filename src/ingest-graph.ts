import type { Database } from "bun:sqlite";
import { splitIdentifier } from "./text.ts";
import type { Graph } from "../engine/graph/types.ts";

const GRAPH_TABLES = ["g_file", "g_symbol", "g_edge", "g_route", "g_entity", "g_flow", "g_flow_step", "g_unresolved", "g_contract"];

/** Removes every graph row of one submission, with the links that touch its contracts. */
export function clearGraph(db: Database, submissionId: number): void {
  db.query(
    `DELETE FROM g_link WHERE provider_contract_id IN (SELECT id FROM g_contract WHERE submission_id = ?1)
       OR consumer_contract_id IN (SELECT id FROM g_contract WHERE submission_id = ?1)`,
  ).run(submissionId);
  db.query("DELETE FROM g_symbol_fts WHERE rowid IN (SELECT id FROM g_symbol WHERE submission_id = ?)").run(submissionId);
  for (const t of GRAPH_TABLES) db.query(`DELETE FROM ${t} WHERE submission_id = ?`).run(submissionId);
}

/** True when the submission carries graph rows (an index from an older engine has none). */
export function hasGraph(db: Database, submissionId: number): boolean {
  return ["g_file", "g_symbol", "g_route", "g_contract"].some(
    (t) => db.query(`SELECT 1 FROM ${t} WHERE submission_id = ? LIMIT 1`).get(submissionId) !== null,
  );
}

/**
 * Stores a graph under `submissionId` (which must belong to `projectId`). Does not link repos: call
 * `relinkContracts` once the submission is the latest of its repo-branch. Pointers and names only.
 */
export function ingestGraph(db: Database, submissionId: number, projectId: number, g: Graph): void {
  const owner = db.query("SELECT project_id FROM submissions WHERE id = ?").get(submissionId) as { project_id: number } | null;
  if (!owner || owner.project_id !== projectId) throw new Error("graph submission is not in this project");
  clearGraph(db, submissionId);

  const file = db.prepare("INSERT INTO g_file(submission_id, path, language, hash) VALUES (?, ?, ?, ?)");
  for (const f of g.files) file.run(submissionId, f.path, f.language, f.hash);

  const routesOf = new Map<string, string[]>();
  for (const r of g.routes) {
    const list = routesOf.get(r.handler) ?? [];
    list.push(`${r.verb} ${r.path}`);
    routesOf.set(r.handler, list);
  }
  const sym = db.prepare(
    `INSERT INTO g_symbol(submission_id, sym_id, kind, name, qualified, file, line, end_line, summary, module)
     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
  );
  const fts = db.prepare("INSERT INTO g_symbol_fts(rowid, name, qualified, summary, route) VALUES (?, ?, ?, ?, ?)");
  for (const s of g.symbols) {
    const rowid = sym.run(submissionId, s.id, s.kind, s.name, s.qualified, s.file, s.line, s.end_line, s.summary ?? null, s.module).lastInsertRowid;
    // The words inside identifiers are indexed beside the whole names, so "prescription" finds CUPrescription.
    const words = (x: string) => splitIdentifier(x).join(" ");
    fts.run(rowid, `${s.name} ${words(s.name)}`, `${s.qualified} ${words(s.qualified)}`, s.summary ?? "", (routesOf.get(s.id) ?? []).join(" "));
  }

  const edge = db.prepare("INSERT INTO g_edge(submission_id, src, dst, kind, confidence, reason) VALUES (?, ?, ?, ?, ?, ?)");
  for (const e of g.edges) edge.run(submissionId, e.src, e.dst, e.kind, e.confidence, e.reason);
  const route = db.prepare("INSERT INTO g_route(submission_id, verb, path, handler, framework) VALUES (?, ?, ?, ?, ?)");
  for (const r of g.routes) route.run(submissionId, r.verb, r.path, r.handler, r.framework);
  const entity = db.prepare("INSERT INTO g_entity(submission_id, entity_id, name, table_name, file, line) VALUES (?, ?, ?, ?, ?, ?)");
  for (const e of g.entities) entity.run(submissionId, e.id, e.name, e.table ?? null, e.file, e.line);
  const flow = db.prepare("INSERT INTO g_flow(submission_id, flow_id, label, entry, terminal, kind) VALUES (?, ?, ?, ?, ?, ?)");
  const step = db.prepare("INSERT INTO g_flow_step(submission_id, flow_id, idx, symbol) VALUES (?, ?, ?, ?)");
  for (const f of g.flows) {
    flow.run(submissionId, f.id, f.label, f.entry, f.terminal, f.kind);
    f.steps.forEach((s, i) => step.run(submissionId, f.id, i, s));
  }
  const unresolved = db.prepare("INSERT INTO g_unresolved(submission_id, symbol, cause, count) VALUES (?, ?, ?, ?)");
  for (const u of g.unresolved) unresolved.run(submissionId, u.symbol, u.cause, u.count);
  const contract = db.prepare("INSERT INTO g_contract(submission_id, role, verb, path, symbol) VALUES (?, ?, ?, ?, ?)");
  for (const c of g.contracts) contract.run(submissionId, c.role, c.verb, c.path, c.symbol);
}

type ContractRow = { id: number; role: string; verb: string; path: string; repo: string };

const segments = (path: string) => path.split("/");
/** Same verb and equal paths where a `{}` segment on either side stands in for any segment. */
function paramMatch(a: string, b: string): boolean {
  const x = segments(a);
  const y = segments(b);
  return x.length === y.length && x.every((s, i) => s === y[i] || s === "{}" || y[i] === "{}");
}

/**
 * Rebuilds the links of one project from the contracts of the newest submission of each repo-branch
 * (`repo_state`). A consumer links to the providers with the same verb and path (match "exact", confidence
 * "high"); only when none match exactly does it link by `{}` segments (match "param", confidence "low").
 * A repo never links to itself, and nothing links across projects.
 */
export function relinkContracts(db: Database, projectId: number): void {
  db.query(
    `DELETE FROM g_link WHERE provider_contract_id IN (SELECT c.id FROM g_contract c JOIN submissions s ON s.id = c.submission_id WHERE s.project_id = ?1)
       OR consumer_contract_id IN (SELECT c.id FROM g_contract c JOIN submissions s ON s.id = c.submission_id WHERE s.project_id = ?1)`,
  ).run(projectId);
  const rows = db.query(
    `SELECT c.id, c.role, c.verb, c.path, rs.repo FROM g_contract c JOIN repo_state rs ON rs.submission_id = c.submission_id
     WHERE rs.project_id = ?`,
  ).all(projectId) as ContractRow[];
  const providers = rows.filter((r) => r.role === "provider");
  const insert = db.prepare("INSERT OR IGNORE INTO g_link(provider_contract_id, consumer_contract_id, match, confidence) VALUES (?, ?, ?, ?)");
  for (const consumer of rows.filter((r) => r.role === "consumer")) {
    const other = providers.filter((p) => p.repo !== consumer.repo && p.verb === consumer.verb);
    const exact = other.filter((p) => p.path === consumer.path);
    if (exact.length) {
      for (const p of exact) insert.run(p.id, consumer.id, "exact", "high");
    } else {
      for (const p of other) if (paramMatch(p.path, consumer.path)) insert.run(p.id, consumer.id, "param", "low");
    }
  }
}
