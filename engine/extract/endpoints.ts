import type { CtxhubConfig } from "../config.ts";
import { extractFeatureCodes, featureOfPath } from "../features.ts";
import type { Endpoint, Symbol } from "../types.ts";
import { findAttr } from "./util.ts";

const IN_CONTROLLERS = /(^|\/)Controllers\//;
const HTTP = /^Http(Get|Post|Put|Delete|Patch)$/;
const FEATURE_CALL = /^([^.]+)(Commands|Queries)\./;

function join(classRoute: string, methodRoute: string | undefined): string {
  let route: string;
  if (methodRoute === undefined || methodRoute === "") route = classRoute;
  else if (methodRoute.startsWith("~/") || methodRoute.startsWith("/")) route = methodRoute.replace(/^~?\//, "");
  else route = classRoute ? `${classRoute}/${methodRoute}` : methodRoute;
  return route.replace(/^\/+/, "");
}

export function extractEndpoints(
  file: string,
  symbols: Symbol[],
  rawCalls: { from: string; callee: string }[],
  cfg: CtxhubConfig,
): Endpoint[] {
  if (!IN_CONTROLLERS.test(file)) return [];
  const { feature } = featureOfPath(file, cfg);
  if (!feature) return [];

  const out: Endpoint[] = [];
  for (const cls of symbols.filter((s) => s.kind === "class" && !s.container)) {
    const short = cls.name.replace(/Controller$/, "");
    const classRoute = (findAttr(cls, /^Route$/)?.arg ?? "").replaceAll("[controller]", short);
    for (const m of symbols.filter((s) => s.kind === "method" && s.container === cls.name)) {
      const http = findAttr(m, HTTP);
      if (!http) continue;
      const sends = rawCalls.find((c) => {
        if (c.from !== m.id) return false;
        const hit = FEATURE_CALL.exec(c.callee);
        return !!hit && extractFeatureCodes(hit[1]!, cfg).length > 0;
      })?.callee;
      out.push({
        verb: HTTP.exec(http.name)![1]!.toUpperCase(),
        route: join(classRoute, http.arg),
        controller: cls.name,
        method: m.name,
        ...(sends ? { sends } : {}),
        feature,
        loc: m.loc,
      });
    }
  }
  return out;
}
