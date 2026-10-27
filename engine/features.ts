import type { CtxhubConfig } from "./config.ts";

const MODULE_DIR = /^[A-Z][A-Z0-9]{1,2}$/;

/** Unique feature codes in order of first appearance. Case-sensitive by design. */
export function extractFeatureCodes(text: string, cfg: CtxhubConfig): string[] {
  const seen = new Set<string>();
  for (const m of text.matchAll(new RegExp(cfg.feature_regex, "g"))) seen.add(m[0].toUpperCase());
  return [...seen];
}

/** `M02F00720` -> `M02` (everything before the `F` + 5 digits). */
export function moduleOf(code: string): string {
  return code.replace(/F[0-9]{5}$/, "");
}

/** Feature from the file name first, then module from a module-named directory. */
export function featureOfPath(path: string, cfg: CtxhubConfig): { feature?: string; module?: string } {
  const parts = path.split("/");
  const fileName = parts[parts.length - 1];
  const [code] = extractFeatureCodes(fileName, cfg);
  if (code) return { feature: code, module: moduleOf(code) };
  const dir = parts.slice(0, -1).find((p) => MODULE_DIR.test(p));
  return dir ? { module: dir } : {};
}
