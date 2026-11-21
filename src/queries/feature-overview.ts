/**
 * The `hub` mode `feature`: one feature in one answer, built from the queries behind hub_feature, hub_symbol and
 * the flow search. Tables are the by-name guess of getFeature (`resolution: "by-name"` = "maybe"), never graph edges.
 */
import type { Database } from "bun:sqlite";
import { empty, type Empty, type Source } from "./common.ts";
import { getFeature, listFeatures } from "./code.ts";
import { findFlows } from "./flows.ts";
import { getSymbol } from "./symbols.ts";
import { atOf, encodeRef } from "../ref.ts";
import { isEmpty } from "./common.ts";

/** Items kept per part (callees, flows, tables); endpoints are paged by the caller, files are cut to FILE_LIMIT. */
export const PART_LIMIT = 10;
const FILE_LIMIT = 5;

export type Cited = { source: string; ref: string };
export type FeatureView = {
  feature: { code: string; name?: string };
  endpoints: ({ method: string; path: string; handler?: string } & Cited)[];
  callees: ({ name: string } & Cited)[];
  flows: unknown[];
  graph?: "absent";
  tables: ({ name: string; resolution: "by-name" } & Cited)[];
  files: string[];
};
export type FeatureAmbiguous = { reason: "ambiguous"; candidates: { code: string; name?: string }[] };

const cite = (s: Source): Cited => ({ source: atOf(s), ref: encodeRef(s) });
const lastPart = (s: string) => s.slice(s.lastIndexOf(".") + 1);

export function featureView(db: Database, project: string, q: string, branch?: string): FeatureView | FeatureAmbiguous | Empty {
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
  const { feature, endpoints, handlers, entities } = found;

  const handlerOf = (request: string | undefined | null) => {
    if (!request) return undefined;
    return handlers.find((h) => h.request === request || lastPart(h.request) === lastPart(request))?.handler;
  };
  const eps = endpoints.map((e) => ({
    method: e.verb, path: e.route, handler: handlerOf(e.sends) ?? (e.controller && e.method ? `${e.controller}.${e.method}` : undefined), ...cite(e.source),
  }));

  // One level below the Handle method of each distinct handler (or the controller method when there is none).
  const targets: string[] = [];
  for (const e of endpoints) {
    const h = handlerOf(e.sends);
    const target = h ? `${h}.Handle` : e.controller && e.method ? `${e.controller}.${e.method}` : undefined;
    if (target && !targets.includes(target)) targets.push(target);
    if (targets.length >= PART_LIMIT) break;
  }
  const callees = new Map<string, FeatureView["callees"][number]>();
  for (const t of targets) {
    const sym = getSymbol(db, project, t, branch);
    if (isEmpty(sym) || "reason" in sym) continue;
    for (const c of sym.callees) {
      const name = c.container ? `${c.container}.${c.name}` : c.name;
      if (!callees.has(name)) callees.set(name, { name, ...cite(c.source) });
    }
  }

  const flowAnswer = findFlows(db, project, feature.name ?? code, { branch, maxBytes: Number.MAX_SAFE_INTEGER });
  const flows = isEmpty(flowAnswer) ? [] : flowAnswer.flows.slice(0, PART_LIMIT);
  const absent = !isEmpty(flowAnswer) && flowAnswer.graph === "absent";

  const tables = new Map<string, FeatureView["tables"][number]>();
  for (const e of entities) if (!tables.has(e.table)) tables.set(e.table, { name: e.table, resolution: "by-name", ...cite(e.source) });

  return {
    feature: { code, ...(feature.name ? { name: feature.name } : {}) },
    endpoints: eps, callees: [...callees.values()].slice(0, PART_LIMIT), flows, ...(absent ? { graph: "absent" as const } : {}),
    tables: [...tables.values()].slice(0, PART_LIMIT), files: feature.files.slice(0, FILE_LIMIT),
  };
}
