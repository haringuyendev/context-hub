import type { Symbol } from "../types.ts";

/** `Microsoft.AspNetCore.Mvc.HttpGetAttribute` -> `HttpGet`. */
export function normalizeAttr(name: string): string {
  const last = name.split(".").pop()!;
  return last.endsWith("Attribute") && last !== "Attribute" ? last.slice(0, -"Attribute".length) : last;
}

/** Find an attribute by normalised name; `arg` is its first string argument. */
export function findAttr(sym: Symbol, match: RegExp): { name: string; arg?: string } | undefined {
  for (const raw of sym.attributes) {
    const name = normalizeAttr(raw);
    if (match.test(name)) return { name, arg: sym.attr_args?.[raw] };
  }
  return undefined;
}

/** Split on commas that are not inside `<>`, `()` or `[]`. */
export function splitTopLevel(text: string): string[] {
  const parts: string[] = [];
  let depth = 0;
  let cur = "";
  for (const ch of text) {
    if ("<([".includes(ch)) depth++;
    else if (">)]".includes(ch)) depth--;
    if (ch === "," && depth === 0) {
      parts.push(cur.trim());
      cur = "";
    } else cur += ch;
  }
  if (cur.trim()) parts.push(cur.trim());
  return parts;
}

/** Parameter type texts of a method/ctor signature, as written. */
export function paramTypes(signature: string): string[] {
  const open = signature.indexOf("(");
  const close = signature.lastIndexOf(")");
  if (open < 0 || close < open) return [];
  return splitTopLevel(signature.slice(open + 1, close)).map((p) => {
    const noDefault = p.replace(/^\s*\[[^\]]*\]\s*/, "").replace(/\s*=[^=].*$/s, "").trim();
    return noDefault.replace(/\s+[A-Za-z_@][A-Za-z0-9_]*$/, "");
  });
}

/** Entries of the base list in a class signature (`class A : B, IC` -> `["B", "IC"]`). */
export function baseList(signature: string): string[] {
  const idx = signature.search(/\s:\s/);
  return idx < 0 ? [] : splitTopLevel(signature.slice(idx + 3));
}

export const isPublic = (s: Symbol): boolean => /^public\b/.test(s.signature);
