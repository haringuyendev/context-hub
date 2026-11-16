import type { CtxhubConfig } from "../config.ts";
import { featureOfPath } from "../features.ts";
import type { Service, Symbol } from "../types.ts";
import { baseList, isPublic, paramTypes } from "./util.ts";

const SERVICE_DIR = /(^|\/)Service\/([^/]+)\//;

export function extractServices(file: string, symbols: Symbol[], cfg: CtxhubConfig): Service[] {
  const dir = SERVICE_DIR.exec(file);
  if (!dir) return [];
  const { feature, module } = featureOfPath(file, cfg);

  return symbols
    .filter((s) => s.kind === "class" && !s.container)
    .map((cls) => {
      const ctor = symbols.find((s) => s.kind === "ctor" && s.container === cls.name);
      const iface = baseList(cls.signature).find((b) => /^I[A-Z]/.test(b));
      return {
        ...(iface ? { interface: iface } : {}),
        class: cls.name,
        deps: ctor ? paramTypes(ctor.signature) : [],
        methods: symbols.filter((s) => s.kind === "method" && s.container === cls.name && isPublic(s)).map((s) => s.name),
        module: module ?? dir[2]!,
        ...(feature ? { feature } : {}),
        loc: cls.loc,
      };
    });
}
