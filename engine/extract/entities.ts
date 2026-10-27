import type { CtxhubConfig } from "../config.ts";
import type { Entity, Symbol } from "../types.ts";
import { isPublic } from "./util.ts";

const ENTITY_DIR = /(^|\/)EntityFramework\/Entity\/([^/]+)\//;
const MODIFIERS = /^(public|static|virtual|override|new|required|readonly|sealed|abstract)\s+/;

/** `public virtual string? Name { get; set; }` -> `string?`. */
function propType(sig: string, name: string): string {
  let s = sig.replace(/\{.*$/s, "").trim();
  while (MODIFIERS.test(s)) s = s.replace(MODIFIERS, "");
  return s.replace(new RegExp(`\\s+${name}\\s*$`), "").trim();
}

export function extractEntities(file: string, symbols: Symbol[], _cfg: CtxhubConfig): Entity[] {
  const dir = ENTITY_DIR.exec(file);
  if (!dir) return [];
  return symbols
    .filter((s) => s.kind === "class" && !s.container)
    .map((cls) => ({
      table: cls.name,
      module: dir[2]!,
      props: symbols
        .filter((s) => s.kind === "property" && s.container === cls.name && isPublic(s))
        .map((s) => ({ name: s.name, type: propType(s.signature, s.name) })),
      loc: cls.loc,
    }));
}
