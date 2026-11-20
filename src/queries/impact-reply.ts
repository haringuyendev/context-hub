/**
 * The paged reply of an impact question, shared by `hub_impact` and `hub` mode `impact`: the graph answer
 * when the target resolves in a graphed submission, else the by-name fallback. Both carry `staleness`.
 */
import type { Database } from "bun:sqlite";
import { MAX_REPLY_BYTES, pageObject } from "../reply.ts";
import { withRef } from "../ref.ts";
import { isEmpty } from "./common.ts";
import { graphImpact, noGraphMarks } from "./graph-impact.ts";
import { impact } from "./symbols.ts";

type Call = { tool: string; args: Record<string, unknown>; key?: string };

export function impactReply(
  db: Database, project: string, target: string, opts: { branch?: string; depth?: number; head?: string },
  call: Call, start: number, cap = MAX_REPLY_BYTES,
): unknown {
  const { branch: b, depth, head } = opts;
  const g = graphImpact(db, project, target, { branch: b, depth, head });
  if (g !== null) {
    if (isEmpty(g)) return g;
    if ("reason" in g) return pageObject({ reason: g.reason }, { candidates: g.candidates }, call, start, cap);
    // The sent shape is measured: level skeletons sit in the base and only the flat symbol keys are moved into them afterwards.
    const lists: Record<string, unknown[]> = {};
    for (const l of g.levels) lists[`${l.depth}.symbols`] = l.symbols;
    Object.assign(lists, { routes: g.routes, cross_repo: g.cross_repo, flows: g.flows, modules: g.modules });
    const base = {
      target: g.target, resolution: "by-name" as const, counts: g.counts, risk: g.risk, epistemic: g.epistemic, staleness: g.staleness,
      levels: g.levels.map((l) => ({ depth: l.depth, symbols: [] as unknown[], truncated: l.truncated })),
    };
    const page = pageObject(base, lists, call, start, cap) as Record<string, any>;
    const { levels, ...rest } = page;
    for (const l of g.levels) delete rest[`${l.depth}.symbols`];
    return { ...rest, levels: levels.map((l: { depth: number }) => ({ ...l, symbols: page[`${l.depth}.symbols`] })) };
  }
  const result = impact(db, project, target, b, depth);
  if (isEmpty(result)) return result;
  // Every level's lists join one run, so a page may end inside a level. They are paged under
  // flat keys and put back into `levels` afterwards, which can only shorten the page.
  const lists: Record<string, unknown[]> = {};
  for (const { depth: d, symbols, endpoints, features } of result.levels) {
    lists[`${d}.symbols`] = symbols.map(withRef);
    lists[`${d}.endpoints`] = endpoints.map(withRef);
    lists[`${d}.features`] = features;
  }
  const marks = noGraphMarks(db, project, b, head);
  const { levels: _skeleton, more, truncated, ...page } = pageObject(
    { target: result.target, resolution: result.resolution, ...marks, levels: result.levels.map(({ depth: d }) => ({ depth: d })) },
    lists, call, start, cap,
  ) as Record<string, any>;
  const levels = result.levels.map(({ depth: d }) => ({
    depth: d, symbols: page[`${d}.symbols`], endpoints: page[`${d}.endpoints`], features: page[`${d}.features`],
  }));
  return { target: result.target, resolution: result.resolution, ...marks, levels, ...(more ? { more } : {}), ...(truncated ? { truncated } : {}) };
}
