import { resolveCalls } from "./calls.ts";
import type { CtxhubConfig } from "./config.ts";
import type { RawCall } from "./csharp.ts";
import { featureOfPath, moduleOf } from "./features.ts";
import { redactLines, scanSecrets, SecretFoundError, type SecretLocation } from "./secrets.ts";
import type {
  DocChunk, Endpoint, Entity, Feature, Handler, IndexJson, Migration, Report, Service, Symbol, TestFile, Warning,
} from "./types.ts";

/** Everything gathered file by file, before cross-file post-processing. */
export type Collected = {
  files: string[];
  symbols: Symbol[];
  rawCalls: RawCall[];
  endpoints: Endpoint[];
  handlers: Handler[];
  services: Service[];
  entities: Entity[];
  migrations: Migration[];
  sqlSources: Map<string, string>;
  reports: Report[];
  tests: TestFile[];
  docs: DocChunk[];
  warnings: Warning[];
  catalogNames: Record<string, string>;
  summaryNames: Record<string, string>;
};

type GitPart = Pick<IndexJson, "engine_version" | "repo" | "branch" | "commit" | "ancestors" | "commits" | "files"> &
  Pick<IndexJson, "graph" | "discovery_graph">;

/** Source text (`body`) is kept only for these layers. */
const KEEP_BODY = /(^|\/)(Controllers|Features\/Command|Features\/Query|Service)\//;

const cmp = (a: string | number, b: string | number) => (a < b ? -1 : a > b ? 1 : 0);
const byLoc = (a: { loc: { file: string; line: number } }, b: { loc: { file: string; line: number } }) =>
  cmp(a.loc.file, b.loc.file) || cmp(a.loc.line, b.loc.line);

/** Cross-file steps: calls, features, source retention, stable ordering, secret redaction. */
export function assemble(c: Collected, cfg: CtxhubConfig, meta: GitPart): IndexJson {
  const calls = resolveCalls(c.symbols, c.rawCalls).sort((a, b) => cmp(a.from, b.from) || cmp(a.to, b.to));
  for (const s of c.symbols) if (!KEEP_BODY.test(s.loc.file)) delete s.body;
  for (const h of c.handlers) if (!KEEP_BODY.test(h.loc.file)) delete h.body;

  const index: IndexJson = {
    engine_version: meta.engine_version,
    repo: meta.repo,
    branch: meta.branch,
    commit: meta.commit,
    ancestors: meta.ancestors,
    indexed_at: new Date().toISOString(),
    conventions: cfg.conventions,
    files: meta.files,
    features: features(c, meta.commits, cfg),
    endpoints: c.endpoints.sort(byLoc),
    handlers: c.handlers.sort(byLoc),
    services: c.services.sort(byLoc),
    entities: c.entities.sort(byLoc),
    migrations: c.migrations.sort(byLoc),
    reports: c.reports.sort((a, b) => cmp(a.file, b.file)),
    tests: c.tests.sort((a, b) => cmp(a.file, b.file)),
    symbols: c.symbols.sort((a, b) => byLoc(a, b) || cmp(a.id, b.id)),
    calls,
    commits: meta.commits,
    docs: c.docs.sort(byLoc),
    warnings: c.warnings,
    // part of the index before redaction, so graph strings (route and contract paths, names) are scanned like the rest
    ...(meta.graph ? { graph: meta.graph } : {}),
    ...(meta.discovery_graph ? { discovery_graph: meta.discovery_graph } : {}),
  };

  index.warnings.push(...redactSecrets(index, c.sqlSources));
  index.warnings.sort((a, b) => cmp(a.file, b.file) || cmp(a.reason, b.reason));
  throwIfSecrets(index, c.sqlSources);
  return index;
}

function features(c: Collected, commits: IndexJson["commits"], cfg: CtxhubConfig): Feature[] {
  const files = new Map<string, Set<string>>();
  const add = (code: string | undefined, file?: string) => {
    if (!code) return;
    const set = files.get(code) ?? new Set<string>();
    files.set(code, set);
    if (file) set.add(file);
  };
  for (const f of c.files) add(featureOfPath(f, cfg).feature, f);
  for (const r of [...c.endpoints, ...c.handlers, ...c.services, ...c.migrations]) add(r.feature, r.loc.file);
  for (const t of c.tests) add(t.feature, t.file);
  for (const d of c.docs) for (const code of d.features) add(code, d.file);
  for (const cm of commits) for (const code of cm.features) add(code);

  return [...files.keys()].sort(cmp).map((code) => {
    const name = c.catalogNames[code] ?? c.summaryNames[code];
    return { code, module: moduleOf(code), ...(name ? { name } : {}), files: [...files.get(code)!].sort(cmp) };
  });
}

/** Receives one emitted text with the file line it starts on; returns the text to keep. */
type TextVisitor = (file: string, firstLine: number, text: string, lang: "cs" | "text") => string;

/** Multi-line fields whose file lines are known; `eachString` visits them first and skips them later. */
const LINE_MAPPED: Record<string, string> = { symbols: "body", handlers: "body", migrations: "statements", docs: "text" };

/** Where a row lives: its file, `git:<hash>` for a commit, `feature:<code>` for a feature, else the table. */
function rowPlace(table: string, row: unknown): { file: string; line: number } {
  const r = (row ?? {}) as { loc?: { file: string; line: number }; file?: unknown; hash?: unknown; code?: unknown };
  if (r.loc) return { file: r.loc.file, line: r.loc.line };
  if (typeof r.file === "string") return { file: r.file, line: 1 };
  if (table === "commits" && typeof r.hash === "string") return { file: `git:${r.hash}`, line: 1 };
  if (table === "features" && typeof r.code === "string") return { file: `feature:${r.code}`, line: 1 };
  return { file: table, line: 1 };
}

/** Rebuilds `value` with every nested string passed through `f`. */
function mapStrings(value: unknown, f: (s: string) => string): unknown {
  if (typeof value === "string") return f(value);
  if (Array.isArray(value)) return value.map((v) => mapStrings(v, f));
  if (value && typeof value === "object") {
    const obj = value as Record<string, unknown>;
    for (const k of Object.keys(obj)) obj[k] = mapStrings(obj[k], f);
  }
  return value;
}

/**
 * Visits every string leaf of the index except `warnings`, storing what `visit` returns.
 * Bodies, statements and doc texts get their real file line; any other string starts at its row's line.
 */
function eachString(index: IndexJson, sqlSources: Map<string, string>, visit: TextVisitor): void {
  eachLineMapped(index, sqlSources, visit);
  const out = index as unknown as Record<string, unknown>;
  for (const [table, value] of Object.entries(out)) {
    if (table === "warnings") continue;
    if (!Array.isArray(value)) {
      out[table] = mapStrings(value, (s) => visit("index", 1, s, "text"));
      continue;
    }
    out[table] = value.map((row) => {
      const { file, line } = rowPlace(table, row);
      const skip = LINE_MAPPED[table];
      if (!skip || !row || typeof row !== "object") return mapStrings(row, (s) => visit(file, line, s, "text"));
      const r = row as Record<string, unknown>;
      for (const k of Object.keys(r)) if (k !== skip) r[k] = mapStrings(r[k], (s) => visit(file, line, s, "text"));
      return r;
    });
  }
}

/** Bodies, migration statements and doc chunk texts, each with the file line it starts on. */
function eachLineMapped(index: IndexJson, sqlSources: Map<string, string>, visit: TextVisitor): void {
  // a block body ends on the declaration's last line
  const bodyStart = (s: Symbol, body: string) => (s.loc.end_line ?? s.loc.line) - body.split("\n").length + 1;

  const owners = new Map<string, Symbol>();
  for (const s of index.symbols) if (s.body !== undefined) owners.set(`${s.loc.file}\0${s.body}`, s);
  for (const h of index.handlers) {
    if (h.body === undefined) continue;
    const owner = owners.get(`${h.loc.file}\0${h.body}`);
    h.body = visit(h.loc.file, owner ? bodyStart(owner, h.body) : h.loc.line, h.body, "cs");
  }
  for (const s of index.symbols) {
    if (s.body !== undefined) s.body = visit(s.loc.file, bodyStart(s, s.body), s.body, "cs");
  }
  for (const m of index.migrations) {
    const lines = (sqlSources.get(m.loc.file) ?? "").split(/\r?\n/);
    let at = 0;
    m.statements = m.statements.map((stmt) => {
      while (at < lines.length && lines[at]!.trim().slice(0, 200) !== stmt) at++;
      return visit(m.loc.file, at < lines.length ? ++at : m.loc.line, stmt, "text");
    });
  }
  for (const d of index.docs) d.text = visit(d.file, d.loc.line, d.text, "text");
}

/** Replaces each secret line of every string in place; one `redacted:<rule>:<line>` warning per file line. */
function redactSecrets(index: IndexJson, sqlSources: Map<string, string>): Warning[] {
  const warnings = new Map<string, Warning>();
  eachString(index, sqlSources, (file, firstLine, text, lang) => {
    const marker = (rule: string) => (lang === "cs" ? `/* [ctxhub: redacted ${rule}] */` : `[ctxhub: redacted ${rule}]`);
    const out = redactLines(text, marker);
    for (const h of out.hits) {
      const reason = `redacted:${h.rule}:${firstLine + h.line - 1}`;
      warnings.set(`${file}\0${reason}`, { file, reason });
    }
    return out.text;
  });
  return [...warnings.values()];
}

/** Defensive check after redaction: throws `SecretFoundError` listing every hit still present. */
export function throwIfSecrets(index: IndexJson, sqlSources: Map<string, string>): void {
  const found = new Map<string, SecretLocation>();
  eachString(index, sqlSources, (file, firstLine, text) => {
    for (const h of scanSecrets(text)) {
      const line = firstLine + h.line - 1;
      found.set(`${file}\0${line}\0${h.rule}`, { file, line, rule: h.rule });
    }
    return text;
  });
  const hits = [...found.values()].sort((a, b) => cmp(a.file, b.file) || cmp(a.line, b.line) || cmp(a.rule, b.rule));
  if (hits.length) throw new SecretFoundError(hits);
}
