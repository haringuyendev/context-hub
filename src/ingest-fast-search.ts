import type { Database } from "bun:sqlite";
import { normalizeGraphifyJson } from "../engine/graph/discovery.ts";
import type { DiscoveryGraph } from "../engine/graph/discovery-types.ts";
import { scanSecrets } from "../engine/secrets.ts";
import { HttpError, requireRole, type AuthUser } from "./auth.ts";
import { foldText, splitIdentifier } from "./text.ts";

const VALID_PRODUCERS = new Set(["ctxhub-louvain", "graphify-v1"]);
const VALID_KINDS = new Set(["code", "document", "section", "endpoint", "entity", "external"]);
const VALID_CONFIDENCE = new Set(["EXTRACTED", "INFERRED", "AMBIGUOUS"]);

const hasSecret = (s: unknown) => typeof s === "string" && scanSecrets(s).length > 0;

/** Validates normalized DiscoveryGraph v1 payload before ingestion. */
export function isValidDiscoveryGraph(x: unknown): x is DiscoveryGraph {
  if (!x || typeof x !== "object" || Array.isArray(x)) return false;
  const dg = x as Record<string, unknown>;
  if (dg.version !== 1) return false;
  if (typeof dg.producer !== "string" || !VALID_PRODUCERS.has(dg.producer)) return false;
  if (typeof dg.hub_threshold !== "number" || !Number.isFinite(dg.hub_threshold) || dg.hub_threshold < 1) return false;
  if (!Array.isArray(dg.nodes) || !Array.isArray(dg.edges) || !Array.isArray(dg.communities)) return false;

  for (const item of dg.nodes) {
    if (!item || typeof item !== "object") return false;
    const n = item as Record<string, unknown>;
    if (typeof n.id !== "string" || !n.id || typeof n.label !== "string" || !n.label) return false;
    if (n.file !== undefined && typeof n.file !== "string") return false;
    if (n.line !== undefined && (typeof n.line !== "number" || !Number.isInteger(n.line) || n.line < 1)) return false;
    if (n.kind !== undefined && (typeof n.kind !== "string" || !VALID_KINDS.has(n.kind))) return false;
    if (typeof n.community !== "number" || !Number.isInteger(n.community) || n.community < 0) return false;
    if (n.degree !== undefined && (typeof n.degree !== "number" || !Number.isInteger(n.degree) || n.degree < 0)) return false;
  }

  for (const item of dg.edges) {
    if (!item || typeof item !== "object") return false;
    const e = item as Record<string, unknown>;
    if (typeof e.src !== "string" || !e.src || typeof e.dst !== "string" || !e.dst) return false;
    if (typeof e.relation !== "string" || !e.relation) return false;
    if (e.confidence !== undefined && (typeof e.confidence !== "string" || !VALID_CONFIDENCE.has(e.confidence))) return false;
    if (e.weight !== undefined && (typeof e.weight !== "number" || !Number.isFinite(e.weight) || e.weight <= 0)) return false;
  }

  for (const item of dg.communities) {
    if (!item || typeof item !== "object") return false;
    const c = item as Record<string, unknown>;
    if (typeof c.id !== "number" || !Number.isInteger(c.id) || c.id < 0) return false;
    if (typeof c.label !== "string") return false;
    if (typeof c.cohesion !== "number" || !Number.isFinite(c.cohesion) || c.cohesion < 0 || c.cohesion > 1) return false;
    if (typeof c.node_count !== "number" || !Number.isInteger(c.node_count) || c.node_count < 0) return false;
    if (!Array.isArray(c.top_nodes) || !c.top_nodes.every((t) => typeof t === "string")) return false;
  }

  return true;
}

/** Rejects any secret pattern anywhere inside the discovery graph before storage. */
export function assertDiscoveryNoSecrets(dg: DiscoveryGraph): void {
  for (const n of dg.nodes) {
    if (hasSecret(n.id) || hasSecret(n.label) || hasSecret(n.file)) throw new HttpError(422, "secret_found");
  }
  for (const e of dg.edges) {
    if (hasSecret(e.src) || hasSecret(e.dst) || hasSecret(e.relation)) throw new HttpError(422, "secret_found");
  }
  for (const c of dg.communities) {
    if (hasSecret(c.label) || c.top_nodes.some(hasSecret)) throw new HttpError(422, "secret_found");
  }
}

export function clearFastSearchGraph(db: Database, submissionId: number): void {
  db.query("DELETE FROM fs_node_fts WHERE rowid IN (SELECT id FROM fs_node WHERE submission_id = ?)").run(submissionId);
  db.query("DELETE FROM fs_node_trigram WHERE rowid IN (SELECT id FROM fs_node WHERE submission_id = ?)").run(submissionId);
  db.query("DELETE FROM fs_edge WHERE submission_id = ?").run(submissionId);
  db.query("DELETE FROM fs_node WHERE submission_id = ?").run(submissionId);
  db.query("DELETE FROM fs_community WHERE submission_id = ?").run(submissionId);
  db.query("DELETE FROM fs_meta WHERE submission_id = ?").run(submissionId);
}

export function hasFastSearchGraph(db: Database, submissionId: number): boolean {
  return !!db.query("SELECT 1 FROM fs_meta WHERE submission_id = ? LIMIT 1").get(submissionId);
}

export function ingestDiscoveryGraph(db: Database, submissionId: number, projectId: number, dg: DiscoveryGraph): void {
  assertDiscoveryNoSecrets(dg);

  db.query(
    `INSERT OR REPLACE INTO fs_meta
      (submission_id, project_id, producer, hub_threshold, node_count, edge_count, community_count)
     VALUES (?, ?, ?, ?, ?, ?, ?)`,
  ).run(submissionId, projectId, dg.producer, dg.hub_threshold, dg.nodes.length, dg.edges.length, dg.communities.length);

  const insertComm = db.query(
    `INSERT OR REPLACE INTO fs_community
      (submission_id, project_id, community_id, label, cohesion, node_count, top_nodes_json)
     VALUES (?, ?, ?, ?, ?, ?, ?)`,
  );
  for (const c of dg.communities) {
    insertComm.run(submissionId, projectId, c.id, c.label, c.cohesion, c.node_count, JSON.stringify(c.top_nodes));
  }

  const insertNode = db.query(
    `INSERT INTO fs_node
      (submission_id, project_id, node_id, label, file, line, kind, community_id, degree, search_text)
     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
  );
  const insertFts = db.query("INSERT INTO fs_node_fts(rowid, label, file) VALUES (?, ?, ?)");
  const insertTrigram = db.query("INSERT INTO fs_node_trigram(rowid, search_text) VALUES (?, ?)");

  for (const n of dg.nodes) {
    const kind = n.kind ?? "code";
    const file = n.file ?? "";
    const line = n.line ?? 1;
    const degree = n.degree ?? 0;
    const split = splitIdentifier(n.label).join(" ");
    const labelText = split && split.toLowerCase() !== n.label.toLowerCase() ? `${n.label} ${split}` : n.label;
    const searchText = foldText([labelText, file].filter(Boolean).join(" "));
    const res = insertNode.run(submissionId, projectId, n.id, n.label, file, line, kind, n.community, degree, searchText);
    if (kind !== "external") {
      const rowid = Number(res.lastInsertRowid);
      insertFts.run(rowid, foldText(labelText), foldText(file));
      insertTrigram.run(rowid, searchText);
    }
  }

  const insertEdge = db.query(
    `INSERT INTO fs_edge
      (submission_id, project_id, src, dst, relation, confidence, weight)
     VALUES (?, ?, ?, ?, ?, ?, ?)`,
  );
  for (const e of dg.edges) {
    insertEdge.run(submissionId, projectId, e.src, e.dst, e.relation, e.confidence ?? "EXTRACTED", e.weight ?? 1);
  }
}

export type StandaloneDiscoveryInput = {
  project: string;
  repo: string;
  branch?: string;
  commit?: string;
  ancestors?: string[];
  graph: unknown;
};

export type StandaloneDiscoveryResult = {
  id: number;
  status: "created" | "replaced" | "stale";
  producer: DiscoveryGraph["producer"];
  nodes: number;
  edges: number;
  communities: number;
};

/**
 * Ingests a standalone normalized DiscoveryGraph or raw Graphify `graph.json` v1.
 * Attaches to the active `repo_state.submission_id` if present, or creates a new submission + `repo_state`.
 */
export function ingestStandaloneDiscovery(
  db: Database,
  user: AuthUser,
  input: StandaloneDiscoveryInput,
): StandaloneDiscoveryResult {
  requireRole(user, "dev", "admin");
  if (typeof input.project !== "string" || !input.project) throw new HttpError(422, "missing_field:project");
  if (typeof input.repo !== "string" || !input.repo) throw new HttpError(422, "missing_field:repo");
  const ancestors = Array.isArray(input.ancestors) && input.ancestors.every((a) => typeof a === "string") ? input.ancestors : [];
  if (input.ancestors !== undefined && (!Array.isArray(input.ancestors) || !input.ancestors.every((a) => typeof a === "string"))) {
    throw new HttpError(422, "invalid_field:ancestors");
  }

  const projectRow = db
    .query("SELECT id, default_branch FROM projects WHERE slug = ?")
    .get(input.project) as { id: number; default_branch: string } | null;
  if (!projectRow) throw new HttpError(404, "project_not_found");

  let dg: DiscoveryGraph;
  try {
    dg = normalizeGraphifyJson(input.graph);
  } catch {
    throw new HttpError(422, "invalid_discovery_graph");
  }
  assertDiscoveryNoSecrets(dg);

  const branch = typeof input.branch === "string" && input.branch ? input.branch : projectRow.default_branch;
  const commit = typeof input.commit === "string" ? input.commit : "";

  return db.transaction((): StandaloneDiscoveryResult => {
    const state = db
      .query(
        `SELECT r.submission_id, r."commit" AS "commit", r.ancestors_json, s.kind AS sub_kind
         FROM repo_state r JOIN submissions s ON s.id = r.submission_id
         WHERE r.project_id = ? AND r.repo = ? AND r.branch = ?`,
      )
      .get(projectRow.id, input.repo, branch) as {
        submission_id: number; commit: string; ancestors_json: string; sub_kind: string;
      } | null;

    if (state) {
      if (commit && commit !== state.commit && !ancestors.includes(state.commit)) {
        const currentAncestors = JSON.parse(state.ancestors_json) as string[];
        if (currentAncestors.includes(commit)) {
          return {
            id: state.submission_id,
            status: "stale",
            producer: dg.producer,
            nodes: dg.nodes.length,
            edges: dg.edges.length,
            communities: dg.communities.length,
          };
        }
      }
      clearFastSearchGraph(db, state.submission_id);
      ingestDiscoveryGraph(db, state.submission_id, projectRow.id, dg);
      if (state.sub_kind === "discovery-graph" && commit) {
        db.query(
          `UPDATE repo_state SET "commit" = ?, ancestors_json = ?, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
           WHERE project_id = ? AND repo = ? AND branch = ?`,
        ).run(commit, JSON.stringify(ancestors), projectRow.id, input.repo, branch);
      }
      return {
        id: state.submission_id,
        status: "replaced",
        producer: dg.producer,
        nodes: dg.nodes.length,
        edges: dg.edges.length,
        communities: dg.communities.length,
      };
    }

    const subId = Number(
      db.query(
        `INSERT INTO submissions(project_id, kind, submitter_id, repo, branch, "commit", ancestors_json, summary)
         VALUES (?, 'discovery-graph', ?, ?, ?, ?, ?, 'discovery-graph')`,
      ).run(projectRow.id, user.id, input.repo, branch, commit, JSON.stringify(ancestors)).lastInsertRowid,
    );
    db.query(
      `INSERT INTO repo_state(project_id, repo, branch, submission_id, "commit", ancestors_json)
       VALUES (?, ?, ?, ?, ?, ?)`,
    ).run(projectRow.id, input.repo, branch, subId, commit, JSON.stringify(ancestors));
    ingestDiscoveryGraph(db, subId, projectRow.id, dg);
    return {
      id: subId,
      status: "created",
      producer: dg.producer,
      nodes: dg.nodes.length,
      edges: dg.edges.length,
      communities: dg.communities.length,
    };
  })();
}
