/**
 * `bun run admin log scrub`: rewrites old `tool_log` rows into the size-only shape `loggedArgs` (mcp.ts)
 * writes today. Rows from before that fix hold the raw text of notes, summaries and documents.
 * Run by the owner only; nothing calls it at server start.
 */
import type { Database } from "bun:sqlite";
import { loggedArgs, PAYLOAD_ARGS, PAYLOAD_OBJECT_ARGS } from "./mcp.ts";

const isSizeOnly = (v: unknown): boolean =>
  typeof v === "object" && v !== null && !Array.isArray(v) && Object.keys(v).length === 1 && typeof (v as { bytes?: unknown }).bytes === "number";

/** The size-only `args_json` for one stored value, or null when it already is in the current shape. */
export function scrubArgsJson(raw: string): string | null {
  const marker = () => JSON.stringify({ bytes: Buffer.byteLength(raw) });
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return marker();
  }
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) return marker();
  const args = parsed as Record<string, unknown>;
  const pending: Record<string, unknown> = {};
  for (const key of [...PAYLOAD_OBJECT_ARGS, ...PAYLOAD_ARGS]) {
    if (key in args && !isSizeOnly(args[key])) pending[key] = args[key];
  }
  const next = JSON.stringify({ ...args, ...loggedArgs(pending) });
  return next === JSON.stringify(args) ? null : next;
}

/** Rewrites every old row in one transaction; with `dryRun` only counts. Returns counts, never content. */
export function scrubToolLog(db: Database, opts: { dryRun?: boolean } = {}): { examined: number; rewritten: number } {
  return db.transaction(() => {
    const rows = db.query("SELECT id, args_json FROM tool_log").all() as { id: number; args_json: string | null }[];
    const update = db.query("UPDATE tool_log SET args_json = ? WHERE id = ?");
    let rewritten = 0;
    for (const row of rows) {
      if (row.args_json === null) continue;
      const next = scrubArgsJson(row.args_json);
      if (next === null) continue;
      rewritten++;
      if (!opts.dryRun) update.run(next, row.id);
    }
    return { examined: rows.length, rewritten };
  }).immediate();
}
