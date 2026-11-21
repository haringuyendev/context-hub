import { Database } from "bun:sqlite";
import { randomUUID } from "node:crypto";
import { chmodSync, existsSync, mkdirSync, realpathSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { configDir, engineModule } from "./config.ts";
import { clipAround } from "./clip-window.ts";

/** A stored label: `hub_exec <language> [<fingerprint>] ` plus a first line of up to 120 chars. */
export const LABEL_MAX_CHARS = 150;
export const STORE_CHUNK_BYTES = 4096;
export const STORE_MAX_BYTES = 500 * 1024 * 1024;
export const STORE_KEEP_DAYS = 7;
/** Named results (hub.save): a value's JSON may be at most 1 MB; names are 1-80 chars of [A-Za-z0-9_.-]. */
export const NAMED_MAX_BYTES = 1_048_576;
export const NAMED_NAME_RE = /^[A-Za-z0-9_.-]{1,80}$/;

const DAY_MS = 86_400_000;
const RETENTION_BATCH = 20;
const PAGE_ROWS = 100;
const USAGE_KEEP_DAYS = 30;
const REPLACING_KINDS: OutputKind[] = ["file", "url", "text"];

type Masker = { redactLines(text: string, marker: (rule: string) => string): { text: string } };

export type StoreHit = { id: string; label: string; seq: number; text: string };
export type FindResult = { hits: StoreHit[]; next?: string };
export type OutputKind = "exec" | "batch" | "file" | "url" | "text" | "mcp";
export type UsageRow = { tool: string; calls: number; served: number; source: number };
export type NamedRow = { name: string; bytes: number; updated_at: number };
export type OutputStore = {
  /** Saves `value` (as JSON, each decoded string leaf masked) under `name` for `project`; null when the secret masker cannot load. Throws on a bad name or a value over 1 MB. */
  saveNamed(project: string, name: string, value: unknown): Promise<{ bytes: number } | null>;
  /** The saved value (parsed JSON); undefined when absent. Throws if the stored text is not JSON (corrupt). */
  loadNamed(project: string, name: string): unknown | undefined;
  listNamed(project: string): NamedRow[];
  put(o: { session: string; label: string; text: string; kind?: OutputKind }): Promise<{ id: string; bytes: number; chunks: number } | null>;
  find(q: string, opts?: { id?: string; ids?: string[]; cursor?: string; maxBytes?: number; limit?: number }): FindResult;
  recordUsage(u: { session: string; tool: string; served: number; source: number }): void;
  usageSince(sinceMs: number, session?: string): UsageRow[];
  setCurrentSession(repoRoot: string, session: string): void;
  currentSession(repoRoot: string): string | null;
  purge(scope: { session: string } | { label: string } | { all: true }): { removed: number };
  stats(): { outputs: number; bytes: number; byKind: Record<string, number> };
  chunk(id: string, seq: number): string | null;
  /** Drops outputs and named rows past 7 days, then enforces the size cap, in transactions of at most 20 rows; `maxBatches` stops early (a test hook for an interrupted run). */
  cleanup(now?: number, opts?: { maxBatches?: number }): { removed: number };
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

const markerFor = (rule: string) => `[REDACTED:${rule}]`;
const ruleOf = (masked: string): string => /\[REDACTED:([^\]]*)\]/.exec(masked)?.[1] ?? "secret";

/** One line of a string leaf: the line alone first (keeps surrounding text), then with its key as context (`password: x`); a key-context hit blanks the whole line. */
function maskLine(line: string, keys: string[], m: Masker): string {
  const alone = m.redactLines(line, markerFor).text;
  if (alone !== line) return alone;
  for (const key of keys) {
    const ctx = m.redactLines(`${key}: ${line}`, markerFor).text;
    if (ctx !== `${key}: ${line}`) return markerFor(ruleOf(ctx));
  }
  return line;
}

/** Walks the decoded value (so JSON escaping cannot hide a secret); a secret leaf becomes [REDACTED:rule], a multi-line string keeps its other lines, a secret key is renamed to a marker. */
function maskValue(v: unknown, keys: string[], m: Masker): unknown {
  if (typeof v === "string") return v.split("\n").map((l) => maskLine(l, keys, m)).join("\n");
  if (typeof v === "number" || typeof v === "boolean") {
    for (const key of keys) {
      const ctx = m.redactLines(`${key}: ${String(v)}`, markerFor).text;
      if (ctx !== `${key}: ${String(v)}`) return markerFor(ruleOf(ctx));
    }
    return v;
  }
  if (Array.isArray(v)) return v.map((x) => maskValue(x, keys, m));
  if (v && typeof v === "object") {
    const out: Record<string, unknown> = {};
    for (const [k, x] of Object.entries(v as Record<string, unknown>)) {
      const kk = m.redactLines(k, markerFor).text;
      let outKey = kk !== k ? markerFor(ruleOf(kk)) : k;
      if (outKey in out) { let i = 2; while (`${outKey}#${i}` in out) i++; outKey = `${outKey}#${i}`; }
      out[outKey] = maskValue(x, kk !== k ? keys : [k, ...keys], m);
    }
    return out;
  }
  return v;
}

const openedFiles = new Set<string>();

/** `retention: true` runs the 7-day sweep once per process for this file; hooks never pass it (they are short-lived and must not hold the write lock). */
export function openStore(dir: string = join(configDir(), "sandbox"), opts: { retention?: boolean } = {}): OutputStore {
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
  db.run("CREATE TABLE IF NOT EXISTS named(project TEXT NOT NULL, name TEXT NOT NULL, value TEXT NOT NULL, bytes INTEGER NOT NULL, updated_at INTEGER NOT NULL, PRIMARY KEY(project, name))");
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

  function cleanup(now: number = Date.now(), o: { maxBatches?: number } = {}): { removed: number } {
    let removed = 0, batches = 0;
    const more = () => o.maxBatches === undefined || batches < o.maxBatches;
    // each batch is its own short transaction: a killed process keeps every finished batch and never holds the write lock for long
    while (more()) {
      const n = db.transaction(() => {
        const old = db.query("SELECT id FROM outputs WHERE created_at < ? LIMIT ?").all(now - STORE_KEEP_DAYS * DAY_MS, RETENTION_BATCH) as { id: string }[];
        for (const x of old) dropOutput(x.id);
        return old.length;
      }).immediate();
      if (n === 0) break;
      removed += n; batches++;
    }
    while (more() && totalBytes() > STORE_MAX_BYTES) {
      const n = db.transaction(() => {
        const oldest = db.query("SELECT id FROM outputs ORDER BY created_at ASC, rowid ASC LIMIT ?").all(RETENTION_BATCH) as { id: string }[];
        for (const x of oldest) dropOutput(x.id);
        return oldest.length;
      }).immediate();
      if (n === 0) break;
      removed += n; batches++;
    }
    for (const [table, col] of [["usage_local", "created_at"], ["named", "updated_at"]] as const) {
      const cutoff = now - (table === "named" ? STORE_KEEP_DAYS : USAGE_KEEP_DAYS) * DAY_MS;
      while (more()) {
        const r = db.run(`DELETE FROM ${table} WHERE rowid IN (SELECT rowid FROM ${table} WHERE ${col} < ? LIMIT ?)`, [cutoff, RETENTION_BATCH * 25]);
        if (r.changes === 0) break;
        batches++;
      }
    }
    return { removed };
  }

  /** The project key is its real path, so a symlinked and a plain spelling of one directory share their saved results. */
  const projectKey = (p: string): string => { try { return realpathSync(p); } catch { return p; } };

  async function saveNamed(project: string, name: string, value: unknown): Promise<{ bytes: number } | null> {
    if (typeof name !== "string" || !NAMED_NAME_RE.test(name)) throw new Error("tên phải dài 1-80 ký tự, chỉ gồm chữ, số, _ . -");
    let json: string | undefined;
    try { json = JSON.stringify(value); } catch { throw new Error("giá trị không chuyển được sang JSON"); }
    if (json === undefined) throw new Error("giá trị không chuyển được sang JSON");
    if (byteLen(json) > NAMED_MAX_BYTES) throw new Error("giá trị quá lớn: tối đa 1 MB JSON");
    const masker = await engineModule<Masker>("secrets");
    if (!masker) return null;
    const masked = JSON.stringify(maskValue(JSON.parse(json), [], masker));
    const bytes = byteLen(masked);
    db.run("INSERT INTO named(project, name, value, bytes, updated_at) VALUES (?,?,?,?,?) ON CONFLICT(project, name) DO UPDATE SET value=excluded.value, bytes=excluded.bytes, updated_at=excluded.updated_at", [projectKey(project), name, masked, bytes, Date.now()]);
    return { bytes };
  }

  /** Named rows older than STORE_KEEP_DAYS are dropped when touched, so a long-running process never serves a stale one. */
  const dropStaleNamed = () => { db.run("DELETE FROM named WHERE updated_at < ?", [Date.now() - STORE_KEEP_DAYS * DAY_MS]); };

  function loadNamed(project: string, name: string): unknown | undefined {
    dropStaleNamed();
    const r = db.query("SELECT value FROM named WHERE project=? AND name=?").get(projectKey(project), name) as { value: string } | null;
    if (!r) return undefined;
    try { return JSON.parse(r.value); } catch { throw new Error(`kết quả đã lưu "${name}" bị hỏng, hãy lưu lại`); }
  }

  function listNamed(project: string): NamedRow[] {
    dropStaleNamed();
    return db.query("SELECT name, bytes, updated_at FROM named WHERE project=? ORDER BY updated_at DESC, name ASC").all(projectKey(project)) as NamedRow[];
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
      // only a full purge clears named results; by session or label they stay (they belong to a project, not a session)
      if ("all" in scope) db.run("DELETE FROM named");
    }).immediate();
    return { removed };
  }

  function stats() {
    const byKind: Record<string, number> = {};
    for (const r of db.query("SELECT COALESCE(kind,'exec') AS kind, COUNT(*) AS n FROM outputs GROUP BY 1").all() as { kind: string; n: number }[]) byKind[r.kind] = r.n;
    const o = db.query("SELECT COUNT(*) AS n, COALESCE(SUM(bytes),0) AS b FROM outputs").get() as { n: number; b: number };
    return { outputs: o.n, bytes: o.b, byKind };
  }

  // retention without waiting for the 500 MB trigger: only when the opener asks (the bridge), once per process per store file
  if (opts.retention && !openedFiles.has(file)) {
    openedFiles.add(file);
    try { cleanup(); } catch { /* busy or read-only: retention is best effort */ }
  }

  return { saveNamed, loadNamed, listNamed, put, find, chunk, cleanup, recordUsage, usageSince, setCurrentSession, currentSession, purge, stats, close: () => db.close() };
}
