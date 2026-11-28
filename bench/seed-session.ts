// Seeds the hub with a fake agent session so the "continue" question has something to continue from.
// The record shape of POST /api/session/records (hub/crates/plugin/src/session_log.rs).
export type SessionRecord = {
  kind: string; label: string; text?: string; file?: string; line?: number; end_line?: number; exit_code?: number; at: string;
};

export type SeedSpec = { project: string; repo: string; branch: string; head: string; records: SessionRecord[] };

/** Fixed identity: re-seeding the same spec stores nothing twice (the hub skips a known epoch+seq). */
export const SEED_AGENT = "bench";
export const SEED_SESSION = "bench-seed";
export const SEED_EPOCH = "bench-seed";

/**
 * Posts the records to `POST /api/session/records`; throws on a non-2xx reply or when the hub rejects any record.
 * With `run` (one tag per bench run) the seed goes to a fresh session and epoch, so the hub stores it anew and it is
 * the newest session of the repo, ahead of earlier runs and of the sessions the agent under test recorded itself.
 */
export async function seedSession(hubUrl: string, token: string, spec: SeedSpec, run?: string): Promise<void> {
  const suffix = run === undefined ? "" : `-${run}`;
  const body = {
    agent: SEED_AGENT, session: SEED_SESSION + suffix, project: spec.project, repo: spec.repo, branch: spec.branch, head: spec.head,
    records: spec.records.map((r, i) => ({ ...r, seq: i + 1, epoch: (SEED_EPOCH + suffix).slice(0, 64) })),
  };
  const res = await fetch(`${hubUrl.replace(/\/+$/, "")}/api/session/records`, {
    method: "POST",
    headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  const text = await res.text();
  if (!res.ok) throw new Error(`seed failed: hub replied ${res.status} ${text.slice(0, 200)}`);
  let reply: { rejected?: number };
  try { reply = JSON.parse(text); } catch { throw new Error(`seed failed: hub reply is not JSON: ${text.slice(0, 200)}`); }
  if (typeof reply.rejected !== "number") throw new Error(`seed failed: unexpected hub reply: ${text.slice(0, 200)}`);
  if (reply.rejected > 0) throw new Error(`seed failed: hub rejected ${reply.rejected} of ${body.records.length} records`);
}
