import type { CtxhubConfig } from "../config.ts";
import { extractFeatureCodes, featureOfPath } from "../features.ts";
import type { Handler, Symbol } from "../types.ts";
import { paramTypes } from "./util.ts";

const KINDS: [RegExp, "command" | "query", string][] = [
  [/(^|\/)Features\/Command\//, "command", "Commands"],
  [/(^|\/)Features\/Query\//, "query", "Queries"],
];

/** One Handler per request class nested in `<Code>Commands` / `<Code>Queries`. */
export function extractHandlers(file: string, symbols: Symbol[], cfg: CtxhubConfig): Handler[] {
  const kind = KINDS.find(([re]) => re.test(file));
  if (!kind) return [];
  const { feature } = featureOfPath(file, cfg);
  if (!feature) return [];

  const holders = new Set(
    symbols
      .filter((s) => s.kind === "class" && !s.container && s.name.endsWith(kind[2]) && extractFeatureCodes(s.name, cfg).length > 0)
      .map((s) => s.name),
  );
  const nested = symbols.filter((s) => s.kind === "class" && s.container && holders.has(s.container));
  const handleOf = (cls: Symbol) =>
    symbols.find((s) => s.kind === "method" && s.name === "Handle" && s.container === `${cls.container}.${cls.name}`);

  const handlerClasses = nested.filter((c) => handleOf(c));
  const out: Handler[] = [];
  for (const req of nested.filter((c) => !handleOf(c))) {
    const handler =
      handlerClasses.find((h) => paramTypes(handleOf(h)!.signature)[0] === req.name) ??
      handlerClasses.find((h) => h.name === `${req.name}Handler`);
    out.push({
      request: req.name,
      handler: handler?.name ?? "",
      kind: kind[1],
      feature,
      loc: req.loc,
      ...(handler && handleOf(handler)?.body ? { body: handleOf(handler)!.body } : {}),
    });
  }
  return out;
}
