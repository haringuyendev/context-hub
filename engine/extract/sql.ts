import type { CtxhubConfig } from "../config.ts";
import { extractFeatureCodes, moduleOf } from "../features.ts";
import type { Migration } from "../types.ts";

const STATEMENT = /^(CREATE|ALTER|DROP|INSERT|UPDATE)\b/i;
const MODULE_TOKEN = /^[A-Z][A-Z0-9]{1,2}$/;

/** `20260617_M02_AddFrequency.sql` -> date `20260617`, name `M02_AddFrequency`. */
export function extractMigration(file: string, sql: string, cfg: CtxhubConfig): Migration {
  const base = file.split("/").pop()!.replace(/\.sql$/i, "");
  const m = /^(\d{8})_?(.*)$/.exec(base);
  const date = m?.[1] ?? "";
  const name = m?.[2] ?? base;

  const feature = extractFeatureCodes(name, cfg)[0];
  const token = name.split("_")[0]!;
  const module = feature ? moduleOf(feature) : MODULE_TOKEN.test(token) ? token : undefined;

  const statements = sql
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter((l) => STATEMENT.test(l))
    .map((l) => l.slice(0, 200));

  return {
    date,
    ...(feature ? { feature } : {}),
    ...(module ? { module } : {}),
    name,
    statements,
    loc: { file, line: 1 },
  };
}
