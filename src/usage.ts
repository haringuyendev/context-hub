/**
 * Usage measures: one row per read-tool reply, sizes only. Never a query, an argument or any answer text, so the
 * table can be read by an admin without exposing what anybody asked.
 */
import type { Database } from "bun:sqlite";

const fullSizes = new WeakMap<object, number>();

/** Remembers the size of `reply` before paging cut it (the reply helpers know it already); returns `reply`. */
export function noteSource<T extends object>(reply: T, fullBytes: number): T {
  fullSizes.set(reply, fullBytes);
  return reply;
}

/** The size a reply had before paging; undefined when the helpers did not page it. */
export function sourceBytesOf(reply: unknown): number | undefined {
  return reply !== null && typeof reply === "object" ? fullSizes.get(reply) : undefined;
}

export type UsageRecord = { user: number; session?: string; tool: string; mode?: string; served: number; source: number };

/** Records one call. Never throws and never waits: a failed write must not fail the tool call. */
export function recordUsage(db: Database, u: UsageRecord): void {
  try {
    db.query("INSERT INTO usage(user_id, agent_session, tool, mode, served_bytes, source_bytes) VALUES (?, ?, ?, ?, ?, ?)")
      .run(u.user, u.session ?? null, u.tool, u.mode ?? null, u.served, u.source);
  } catch {
    // measuring is best effort
  }
}

export type UsageStats = { calls: number; served: number; source: number; saved_ratio: number; by_tool: Record<string, number>; reuse: number };

/**
 * Calls over the last `sinceDays`; `saved_ratio` is 1 - served/source; `reuse` counts the calls a session made after its
 * first one (calls without a session are grouped by user).
 */
export function usageStats(db: Database, sinceDays = 30): UsageStats {
  const since = new Date(Date.now() - sinceDays * 86_400_000).toISOString();
  const total = db.query("SELECT count(*) AS calls, coalesce(sum(served_bytes), 0) AS served, coalesce(sum(source_bytes), 0) AS source FROM usage WHERE at >= ?")
    .get(since) as { calls: number; served: number; source: number };
  const by_tool: Record<string, number> = {};
  for (const r of db.query("SELECT tool, count(*) AS n FROM usage WHERE at >= ? GROUP BY tool ORDER BY n DESC, tool").all(since) as { tool: string; n: number }[]) by_tool[r.tool] = r.n;
  const reuse = (db.query("SELECT coalesce(sum(n - 1), 0) AS reuse FROM (SELECT count(*) AS n FROM usage WHERE at >= ? GROUP BY user_id, coalesce(agent_session, '')) ")
    .get(since) as { reuse: number }).reuse;
  return { ...total, saved_ratio: total.source > 0 ? 1 - total.served / total.source : 0, by_tool, reuse };
}
