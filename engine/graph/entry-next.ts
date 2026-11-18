import { normalizeRoute, type EntryExtractor } from "./route-path.ts";
import type { GRoute } from "./types.ts";

const ROUTE_FILE = /(?:^|\/)app\/(?:(.*)\/)?route\.[jt]sx?$/;
const VERBS = new Set(["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"]);

/** App Router: `app/api/patients/route.ts` serves `/api/patients`, one route per exported verb function. */
export const next: EntryExtractor = {
  name: "next",
  detect: (files) => files.some((f) => ROUTE_FILE.test(f)),
  routes(ctx) {
    const routes: GRoute[] = [];
    for (const [file, parsed] of ctx.parsed) {
      const hit = ROUTE_FILE.exec(file);
      if (!hit) continue;
      const dir = hit[1] ?? "";
      const path = normalizeRoute(dir.split("/").filter((seg) => !/^\(.*\)$/.test(seg)).join("/")); // `(group)` folders add no segment
      for (const s of parsed.symbols) {
        if (!s.container && s.kind === "function" && VERBS.has(s.name)) routes.push({ verb: s.name, path, handler: s.id, framework: "next" });
      }
    }
    return routes;
  },
};
