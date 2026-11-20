import { Database } from "bun:sqlite";
import { randomUUID } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { configDir, engineModule } from "./config.ts";

export const STORE_CHUNK_BYTES = 4096;
export const STORE_MAX_BYTES = 500 * 1024 * 1024;
export const STORE_KEEP_DAYS = 7;

const DAY_MS = 86_400_000;
const PAGE_ROWS = 100;

type Masker = { redactLines(text: string, marker: (rule: string) => string): { text: string } };

export type StoreHit = { id: string; label: string; seq: number; text: string };
export type FindResult = { hits: StoreHit[]; next?: string };
export type OutputStore = {
  put(o: { session: string; label: string; text: string }): Promise<{ id: string; bytes: number; chunks: number } | null>;
  find(q: string, opts?: { id?: string; cursor?: string; maxBytes?: number }): FindResult;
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
  db.run("CREATE INDEX IF NOT EXISTS outputs_created ON outputs(created_at)");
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
    return { removed };
  }

  async function put(o: { session: string; label: string; text: string }) {
    const masker = await engineModule<Masker>("secrets");
    if (!masker) return null;
    const mark = (rule: string) => `[REDACTED:${rule}]`;
    const masked = masker.redactLines(o.text, mark).text;
    const label = masker.redactLines(o.label, mark).text;
    const pieces = chunkText(masked);
    const id = randomUUID().replace(/-/g, "").slice(0, 12);
    const bytes = byteLen(masked);
    const write = db.transaction(() => {
      db.run("INSERT INTO outputs(id, session, label, bytes, created_at) VALUES (?,?,?,?,?)", [id, o.session, label, bytes, Date.now()]);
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

  function find(q: string, opts: { id?: string; cursor?: string; maxBytes?: number } = {}): FindResult {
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
    const cursor = opts.cursor !== undefined ? Number(opts.cursor) : NaN;
    if (Number.isFinite(cursor)) { sql += " AND c.rowid < ?"; params.push(cursor); }
    sql += ` ORDER BY c.rowid DESC LIMIT ${PAGE_ROWS + 1}`;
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
      if (i === PAGE_ROWS) { more = true; break; }
      const hit: StoreHit = { id: r.id, label: r.label, seq: r.seq, text: r.text };
      // leave room for a cursor in case more rows follow
      const probe = String(r.rid);
      if (size([...hits, hit], probe) > maxBytes) {
        const room = maxBytes - size([...hits, { ...hit, text: "" }], probe);
        if (hits.length > 0 && room < 64) { more = true; break; }
        let text = r.text.slice(0, Math.max(0, room));
        while (text && size([...hits, { ...hit, text }], probe) > maxBytes) text = text.slice(0, Math.floor(text.length * 0.9));
        hit.text = text;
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

  return { put, find, chunk, cleanup, close: () => db.close() };
}
