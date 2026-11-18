import { aspnet } from "./entry-aspnet.ts";
import { express } from "./entry-express.ts";
import { hisServer } from "./entry-hisserver.ts";
import { nest } from "./entry-nest.ts";
import { next } from "./entry-next.ts";
import { routeKey, type EntryExtractor } from "./route-path.ts";
import type { GEdge, GRoute } from "./types.ts";

export type { EntryCtx, EntryExtractor } from "./route-path.ts";

export const ENTRY_EXTRACTORS: EntryExtractor[] = [hisServer, aspnet, nest, express, next];

/** One `handles_route` edge per route, from its handler symbol to the route key `"<VERB> <path>"`. */
export function routeEdges(routes: GRoute[]): GEdge[] {
  const seen = new Set<string>();
  const edges: GEdge[] = [];
  for (const r of routes) {
    const key = `${r.handler}\0${routeKey(r)}`;
    if (seen.has(key)) continue;
    seen.add(key);
    edges.push({ src: r.handler, dst: routeKey(r), kind: "handles_route", confidence: "high", reason: "convention" });
  }
  return edges;
}
