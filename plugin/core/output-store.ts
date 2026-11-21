import { Database } from "bun:sqlite";
import { randomUUID } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { configDir, engineModule } from "./config.ts";
import { clipAround } from "./clip-window.ts";

/** A stored label: `hub_exec <language> [<fingerprint>] ` plus a first line of up to 120 chars. */
export const LABEL_MAX_CHARS = 150;
export const STORE_CHUNK_BYTES = 4096;
export const STORE_MAX_BYTES = 500 * 1024 * 1024;
export const STORE_KEEP_DAYS = 7;

const DAY_MS = 86_400_000;
const PAGE_ROWS = 100;
const USAGE_KEEP_DAYS = 30;
const REPLACING_KINDS: OutputKind[] = ["file", "url", "text"];

type Masker = { redactLines(text: string, marker: (rule: string) => string): { text: string } };

export type StoreHit = { id: string; label: string; seq: number; text: string };
export type FindResult = { hits: StoreHit[]; next?: string };
export type OutputKind = "exec" | "batch" | "file" | "url" | "text" | "mcp";
export type UsageRow = { tool: string; calls: number; served: number; source: number };
export type OutputStore = {
  put(o: { session: string; label: string; text: string; kind?: OutputKind }): Promise<{ id: string; bytes: number; chunks: number } | null>;
  find(q: string, opts?: { id?: string; ids?: string[]; cursor?: string; maxBytes?: number; limit?: number }): FindResult;
  recordUsage(u: { session: string; tool: string; served: number; source: number }): void;
  usageSince(sinceMs: number, session?: string): UsageRow[];
  setCurrentSession(repoRoot: string, session: string): void;
  currentSession(repoRoot: string): string | null;
  purge(scope: { session: string } | { label: string } | { all: true }): { removed: number };
  stats(): { outputs: number; bytes: number; byKind: Record<string, number> };
  chunk(id: string, seq: number): string | null;
  cleanup(now?: number): { removed: number };
  close(): void;
};

const byteLen = (s: string) => Buffer.byteLength(s);

/** Cuts on line boundaries into pieces of at most STORE_CHUNK_BYTES; a longer line is cut hard. */
export function chunkText(text: string): string[] {
  const out: string[] = [];
  const buf = Buffer.from(text, "utf8");
  let start = 0; // start of the pending chunk
  let lineStart = 0;
  while (lineStart < buf.length) {
    let lineEnd = buf.indexOf(10, lineStart);
    lineEnd = lineEnd === -1 ? buf.length : lineEnd + 1;
    if (lineEnd - start > STORE_CHUNK_BYTES) {
      if (lineStart > start) { out.push(buf.toString("utf8", start, lineStart)); start = lineStart; }
      // hard cut: walk byte offsets, backing off to a UTF-8 character boundary
      while (lineEnd - start > STORE_CHUNK_BYTES) {
        let cut = start + STORE_CHUNK_BYTES;
        while (cut > start && (buf[cut]! & 0xc0) === 0x80) cut--;
        out.push(buf.toString("utf8", start, cut));
        start = cut;
      }
    }
    lineStart = lineEnd;
  }
  if (start < buf.length) out.push(buf.toString("utf8", start));
  return out;
}

const quote = (s: string) => `"${s.replace(/"/g, '""')}"`;

export function openStore(dir: string = join(configDir(), "sandbox")): OutputStore {
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const file = join(dir, "outputs.db");
  if (!existsSync(file)) writeFileSync(file, "", { mode: 0o600 });
  try { chmodSync(file, 0o600); } catch { /* best effort */ }
  const db = new Database(file);
  db.run("PRAGMA busy_timeout=2000");
  db.run("PRAGMA journal_mode=WAL");
  db.run("CREATE TABLE IF NOT EXISTS outputs(id TEXT PRIMARY KEY, session TEXT NOT NULL, label TEXT NOT NULL, bytes INTEGER NOT NULL, created_at INTEGER NOT NULL)");
  db.run("CREATE TABLE IF NOT EXISTS chunks(output_id TEXT NOT NULL, seq INTEGER NOT NULL, text TEXT NOT NULL, PRIMARY KEY(output_id, seq))");
  // 0.3.0 stores have no kind column
  const cols = db.query("PRAGMA table_info(outputs)").all() as { name: string }[];
  if (!cols.some((c) => c.name === "kind")) db.run("ALTER TABLE outputs ADD COLUMN kind TEXT DEFAULT 'exec'");
  db.run("CREATE INDEX IF NOT EXISTS outputs_created ON outputs(created_at)");
  db.run("CREATE TABLE IF NOT EXISTS usage_local(session TEXT NOT NULL, tool TEXT NOT NULL, served INTEGER NOT NULL, source INTEGER NOT NULL, created_at INTEGER NOT NULL)");
  db.run("CREATE INDEX IF NOT EXISTS usage_local_created ON usage_local(created_at)");
  db.run("CREATE TABLE IF NOT EXISTS current_session(repo TEXT PRIMARY KEY, session TEXT NOT NULL, updated_at INTEGER NOT NULL)");
  // FTS rows share the rowid of the chunk they index
  db.run("CREATE VIRTUAL TABLE IF NOT EXISTS chunks_words USING fts5(text, tokenize='porter unicode61')");
  db.run("CREATE VIRTUAL TABLE IF NOT EXISTS chunks_frag USING fts5(text, tokenize='trigram')");

  const totalBytes = () => (db.query("SELECT COALESCE(SUM(bytes),0) AS n FROM outputs").get() as { n: number }).n;

  const dropOutput = (id: string) => {
    db.run("DELETE FROM chunks_words WHERE rowid IN (SELECT rowid FROM chunks WHERE output_id=?)", [id]);
    db.run("DELETE FROM chunks_frag WHERE rowid IN (SELECT rowid FROM chunks WHERE output_id=?)", [id]);
    db.run("DELETE FROM chunks WHERE output_id=?", [id]);
    db.run("DELETE FROM outputs WHERE id=?", [id]);
  };

  function cleanup(now: number = Date.now()): { removed: number } {
    let removed = 0;
    const run = db.transaction(() => {
      const old = db.query("SELECT id FROM outputs WHERE created_at < ?").all(now - STORE_KEEP_DAYS * DAY_MS) as { id: string }[];
      for (const o of old) { dropOutput(o.id); removed++; }
      while (totalBytes() > STORE_MAX_BYTES) {
        const oldest = db.query("SELECT id FROM outputs ORDER BY created_at ASC, rowid ASC LIMIT 1").get() as { id: string } | null;
        if (!oldest) break;
        dropOutput(oldest.id);
        removed++;
      }
    });
    run.immediate();
    db.run("DELETE FROM usage_local WHERE created_at < ?", [now - USAGE_KEEP_DAYS * DAY_MS]);
    return { removed };
  }

  async function put(o: { session: string; label: string; text: string; kind?: OutputKind }) {
    const kind: OutputKind = o.kind ?? "exec";
    const masker = await engineModule<Masker>("secrets");
    if (!masker) return null;
    const mark = (rule: string) => `[REDACTED:${rule}]`;
    const masked = masker.redactLines(o.text, mark).text;
    // mask first, then cut: a cut inside a token would leave a fragment the masking rule no longer recognises
    const label = masker.redactLines(o.label, mark).text.slice(0, LABEL_MAX_CHARS);
    const pieces = chunkText(masked);
    const id = randomUUID().replace(/-/g, "").slice(0, 12);
    const bytes = byteLen(masked);
    const write = db.transaction(() => {
      if (REPLACING_KINDS.includes(kind)) {
        const old = db.query("SELECT id FROM outputs WHERE label=? AND kind=?").all(label, kind) as { id: string }[];
        for (const x of old) dropOutput(x.id);
      }
      db.run("INSERT INTO outputs(id, session, label, bytes, created_at, kind) VALUES (?,?,?,?,?,?)", [id, o.session, label, bytes, Date.now(), kind]);
      pieces.forEach((text, seq) => {
        const r = db.run("INSERT INTO chunks(output_id, seq, text) VALUES (?,?,?)", [id, seq, text]);
        db.run("INSERT INTO chunks_words(rowid, text) VALUES (?,?)", [r.lastInsertRowid, text]);
        db.run("INSERT INTO chunks_frag(rowid, text) VALUES (?,?)", [r.lastInsertRowid, text]);
      });
    });
    write.immediate();
    if (totalBytes() > STORE_MAX_BYTES) cleanup();
    return { id, bytes, chunks: pieces.length };
  }

  function find(q: string, opts: { id?: string; ids?: string[]; cursor?: string; maxBytes?: number; limit?: number } = {}): FindResult {
    const pageRows = Math.max(1, Math.min(opts.limit ?? PAGE_ROWS, 100));
    const maxBytes = opts.maxBytes ?? STORE_CHUNK_BYTES;
    const terms = q.match(/[\p{L}\p{N}_]+/gu) ?? [];
    const match: string[] = [];
    const params: (string | number)[] = [];
    if (terms.length) {
      match.push("c.rowid IN (SELECT rowid FROM chunks_words WHERE chunks_words MATCH ?)");
      params.push(terms.map(quote).join(" "));
    }
    const raw = q.trim();
    if ([...raw].length >= 3) {
      match.push("c.rowid IN (SELECT rowid FROM chunks_frag WHERE chunks_frag MATCH ?)");
      params.push(quote(raw));
    }
    if (!match.length) return { hits: [] };
    let sql = `SELECT c.rowid AS rid, c.output_id AS id, o.label AS label, c.seq AS seq, c.text AS text
      FROM chunks c JOIN outputs o ON o.id = c.output_id WHERE (${match.join(" OR ")})`;
    if (opts.id) { sql += " AND c.output_id = ?"; params.push(opts.id); }
    if (opts.ids) {
      if (!opts.ids.length) return { hits: [] };
      sql += ` AND c.output_id IN (${opts.ids.map(() => "?").join(",")})`;
      params.push(...opts.ids);
    }
    const cursor = opts.cursor !== undefined ? Number(opts.cursor) : NaN;
    if (Number.isFinite(cursor)) { sql += " AND c.rowid < ?"; params.push(cursor); }
    sql += ` ORDER BY c.rowid DESC LIMIT ${pageRows + 1}`;
    let rows: { rid: number; id: string; label: string; seq: number; text: string }[];
    try {
      rows = db.query(sql).all(...params) as typeof rows;
    } catch (e) {
      // only a malformed FTS query counts as "no match"; busy, corrupt or closed databases must surface
      if (e instanceof Error && /fts5: syntax error|malformed MATCH|unterminated string|no such column|unknown special query/i.test(e.message)) return { hits: [] };
      throw e;
    }
    const hits: StoreHit[] = [];
    let last = 0, more = false;
    const size = (h: StoreHit[], next?: string) => byteLen(JSON.stringify(next === undefined ? { hits: h } : { hits: h, next }));
    for (let i = 0; i < rows.length; i++) {
      const r = rows[i]!;
      if (i === pageRows) { more = true; break; }
      const hit: StoreHit = { id: r.id, label: r.label, seq: r.seq, text: r.text };
      // leave room for a cursor in case more rows follow
      const probe = String(r.rid);
      if (size([...hits, hit], probe) > maxBytes) {
        const room = maxBytes - size([...hits, { ...hit, text: "" }], probe);
        if (hits.length > 0 && room < 64) { more = true; break; }
        hit.text = clipAround(r.text, q, room, (t) => size([...hits, { ...hit, text: t }], probe) <= maxBytes);
        hits.push(hit);
        last = r.rid;
        more = i < rows.length - 1;
        break;
      }
      hits.push(hit);
      last = r.rid;
    }
    return more && hits.length ? { hits, next: String(last) } : { hits };
  }

  function chunk(id: string, seq: number): string | null {
    const r = db.query("SELECT text FROM chunks WHERE output_id=? AND seq=?").get(id, seq) as { text: string } | null;
    return r ? r.text : null;
  }

  function recordUsage(u: { session: string; tool: string; served: number; source: number }) {
    db.run("INSERT INTO usage_local(session, tool, served, source, created_at) VALUES (?,?,?,?,?)", [u.session, u.tool, u.served, u.source, Date.now()]);
  }

  function usageSince(sinceMs: number, session?: string): UsageRow[] {
    const sql = `SELECT tool, COUNT(*) AS calls, SUM(served) AS served, SUM(source) AS source FROM usage_local WHERE created_at >= ?${session !== undefined ? " AND session = ?" : ""} GROUP BY tool ORDER BY tool`;
    return db.query(sql).all(...(session !== undefined ? [sinceMs, session] : [sinceMs])) as UsageRow[];
  }

  function setCurrentSession(repoRoot: string, session: string) {
    db.run("INSERT INTO current_session(repo, session, updated_at) VALUES (?,?,?) ON CONFLICT(repo) DO UPDATE SET session=excluded.session, updated_at=excluded.updated_at", [repoRoot, session, Date.now()]);
  }

  function currentSession(repoRoot: string): string | null {
    const r = db.query("SELECT session FROM current_session WHERE repo=?").get(repoRoot) as { session: string } | null;
    return r ? r.session : null;
  }

  function purge(scope: { session: string } | { label: string } | { all: true }): { removed: number } {
    let removed = 0;
    db.transaction(() => {
      const rows = (
        "all" in scope ? db.query("SELECT id FROM outputs").all()
        : "session" in scope ? db.query("SELECT id FROM outputs WHERE session=?").all(scope.session)
        : db.query("SELECT id FROM outputs WHERE label=?").all(scope.label)
      ) as { id: string }[];
      for (const r of rows) { dropOutput(r.id); removed++; }
    }).immediate();
    return { removed };
  }

  function stats() {
    const byKind: Record<string, number> = {};
    for (const r of db.query("SELECT COALESCE(kind,'exec') AS kind, COUNT(*) AS n FROM outputs GROUP BY 1").all() as { kind: string; n: number }[]) byKind[r.kind] = r.n;
    const o = db.query("SELECT COUNT(*) AS n, COALESCE(SUM(bytes),0) AS b FROM outputs").get() as { n: number; b: number };
    return { outputs: o.n, bytes: o.b, byKind };
  }

  return { put, find, chunk, cleanup, recordUsage, usageSince, setCurrentSession, currentSession, purge, stats, close: () => db.close() };
}
