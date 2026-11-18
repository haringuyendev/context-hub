import { DEFAULT_FEATURE_REGEX, type CtxhubConfig } from "../config.ts";
import { extractEndpoints } from "../extract/endpoints.ts";
import { normalizeRoute, type EntryCtx, type EntryExtractor } from "./route-path.ts";
import type { GRoute } from "./types.ts";

const CONTROLLER_FILE = /(^|\/)Controllers\/.*\.cs$/;

export const DEFAULT_CONFIG: CtxhubConfig = {
  project: "",
  repo: "",
  conventions: "his-server",
  default_branch: "main",
  feature_regex: DEFAULT_FEATURE_REGEX,
  exclude: [],
};

/** The routes of the his-server convention: exactly the endpoint table `engine/extract/endpoints.ts` builds. */
export function hisServerRoutes(ctx: EntryCtx): GRoute[] {
  const cfg = ctx.cfg ?? DEFAULT_CONFIG;
  const known = new Set(ctx.symbols.map((s) => s.id));
  const routes: GRoute[] = [];
  for (const [file, parsed] of ctx.parsed) {
    if (!CONTROLLER_FILE.test(file)) continue;
    for (const e of extractEndpoints(file, parsed.symbols, parsed.rawCalls, cfg)) {
      const handler = `${file}#${e.controller}.${e.method}`;
      if (known.has(handler)) routes.push({ verb: e.verb, path: normalizeRoute(e.route), handler, framework: "his-server" });
    }
  }
  return routes;
}

export const hisServer: EntryExtractor = {
  name: "hisserver",
  detect: (files) => files.some((f) => CONTROLLER_FILE.test(f)),
  routes: hisServerRoutes,
};
