/**
 * The `hub` mode `feature`: one feature in one answer, built from the queries behind hub_feature, hub_symbol and
 * the flow search. Tables are the by-name guess of getFeature (`resolution: "by-name"` = "maybe"), never graph edges.
 */
import type { Database } from "bun:sqlite";
import { empty, isEmpty, type Empty, type Source, type SymbolInfo } from "./common.ts";
import { getFeature, listFeatures } from "./code.ts";
import { findFlows, type FlowHit } from "./flows.ts";
import { calleesOf, getSymbol } from "./symbols.ts";
import { atOf, encodeRef } from "../ref.ts";

/** Every list is paged by the caller (`more`); only `files` is cut, to FILE_LIMIT. */
const FILE_LIMIT = 5;

export type Cited = { source: string; ref: string };
export type FeatureView = {
  feature: { code: string; name?: string };
  endpoints: ({ method: string; path: string; handler?: string } & Cited)[];
  callees: ({ name: string } & Cited)[];
  flows: FlowHit[];
  /** Handler or controller targets whose symbol could not be chosen among several; callees are then incomplete. */
  callees_skipped?: number;
  epistemic?: { bound: "lower"; reasons: string[] };
  graph?: "absent";
  tables: ({ name: string; resolution: "by-name" } & Cited)[];
  files: string[];
};
export type FeatureAmbiguous = { reason: "ambiguous"; candidates: { code: string; name?: string }[] };

const cite = (s: Source): Cited => ({ source: atOf(s), ref: encodeRef(s) });
const lastPart = (s: string) => s.slice(s.lastIndexOf(".") + 1);

export function featureView(db: Database, project: string, q: string, branch?: string, repo?: string): FeatureView | FeatureAmbiguous | Empty {
  const term = q.trim();
  let code = /^[A-Za-z0-9_]+$/.test(term) ? term.toUpperCase() : "";
  let found = code ? getFeature(db, project, code, branch) : empty("feature_not_found");
  if (isEmpty(found) && found.reason !== "feature_not_found") return found;
  if (isEmpty(found)) {
    const listed = listFeatures(db, project, { query: term, branch });
    if (isEmpty(listed)) return listed;
    if (listed.length > 1) return { reason: "ambiguous", candidates: listed.map(({ code, name }) => ({ code, ...(name ? { name } : {}) })) };
    code = listed[0]!.code;
    found = getFeature(db, project, code, branch);
    if (isEmpty(found)) return found;
  }
  const { feature, handlers } = found;
  const inRepo = <T extends { source: Source }>(xs: T[]): T[] => (repo === undefined ? xs : xs.filter((x) => x.source.repo === repo));
  const endpoints = inRepo(found.endpoints);
  const entities = inRepo(found.entities);

  const handlerOf = (request: string | undefined | null) => {
    if (!request) return undefined;
    return handlers.find((h) => h.request === request || lastPart(h.request) === lastPart(request))?.handler;
  };
  const eps = endpoints.map((e) => ({
    method: e.verb, path: e.route, handler: handlerOf(e.sends) ?? (e.controller && e.method ? `${e.controller}.${e.method}` : undefined), ...cite(e.source),
  }));

  // One level below the Handle method of each distinct handler (or the controller method when there is none), per repo of the endpoint.
  const targets: { name: string; repo: string; file: string }[] = [];
  for (const e of endpoints) {
    const h = handlerOf(e.sends);
    const name = h ? `${h}.Handle` : e.controller && e.method ? `${e.controller}.${e.method}` : undefined;
    if (name && !targets.some((t) => t.name === name && t.repo === e.source.repo)) targets.push({ name, repo: e.source.repo ?? "", file: e.source.file ?? "" });
  }
  const callees = new Map<string, FeatureView["callees"][number]>();
  let skipped = 0;
  const take = (list: SymbolInfo[]) => {
    for (const c of list) {
      if (repo !== undefined && c.repo !== repo) continue;
      const name = c.container ? `${c.container}.${c.name}` : c.name;
      if (!callees.has(name)) callees.set(name, { name, ...cite(c.source) });
    }
  };
  for (const t of targets) {
    const sym = getSymbol(db, project, t.name, branch);
    if (isEmpty(sym)) continue;
    if (!("reason" in sym)) {
      take(sym.callees);
      continue;
    }
    // Several symbols share the name: take the one in the endpoint repo (then the one in its file), else choose none.
    let pick = sym.candidates.filter((c) => c.repo === t.repo);
    if (pick.length > 1) pick = pick.filter((c) => c.source.file === t.file);
    if (pick.length === 1) take(calleesOf(db, project, pick[0]!));
    else skipped++;
  }

  const flowAnswer = findFlows(db, project, code, { branch, repo, maxBytes: Number.MAX_SAFE_INTEGER });
  const flows = isEmpty(flowAnswer) ? [] : flowAnswer.flows;
  const absent = !isEmpty(flowAnswer) && flowAnswer.graph === "absent";

  const tables = new Map<string, FeatureView["tables"][number]>();
  for (const e of entities) if (!tables.has(e.table)) tables.set(e.table, { name: e.table, resolution: "by-name", ...cite(e.source) });

  return {
    feature: { code, ...(feature.name ? { name: feature.name } : {}) },
    endpoints: eps, callees: [...callees.values()], flows, ...(skipped ? { callees_skipped: skipped, epistemic: { bound: "lower" as const, reasons: ["ambiguous"] } } : {}), ...(absent ? { graph: "absent" as const } : {}),
    tables: [...tables.values()], files: feature.files.slice(0, FILE_LIMIT),
  };
}
