import { resolveCalls } from "./calls.ts";
import type { CtxhubConfig } from "./config.ts";
import type { RawCall } from "./csharp.ts";
import { featureOfPath, moduleOf } from "./features.ts";
import { scanSecrets, SecretFoundError, type SecretLocation } from "./secrets.ts";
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

type GitPart = Pick<IndexJson, "engine_version" | "repo" | "branch" | "commit" | "ancestors" | "commits">;

/** Source text (`body`) is kept only for these layers. */
const KEEP_BODY = /(^|\/)(Controllers|Features\/Command|Features\/Query|Service)\//;

const cmp = (a: string | number, b: string | number) => (a < b ? -1 : a > b ? 1 : 0);
const byLoc = (a: { loc: { file: string; line: number } }, b: { loc: { file: string; line: number } }) =>
  cmp(a.loc.file, b.loc.file) || cmp(a.loc.line, b.loc.line);

/** Cross-file steps: calls, features, source retention, stable ordering, secret scan. */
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
    warnings: c.warnings.sort((a, b) => cmp(a.file, b.file) || cmp(a.reason, b.reason)),
  };

  const hits = secretsIn(index, c.sqlSources);
  if (hits.length) throw new SecretFoundError(hits);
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

/** Hits in every emitted body, migration statement and doc chunk, as file lines. */
function secretsIn(index: IndexJson, sqlSources: Map<string, string>): SecretLocation[] {
  const found = new Map<string, SecretLocation>();
  const scan = (file: string, text: string, firstLine: number) => {
    for (const h of scanSecrets(text)) {
      const line = firstLine + h.line - 1;
      found.set(`${file}\0${line}\0${h.rule}`, { file, line, rule: h.rule });
    }
  };
  // a block body ends on the declaration's last line
  const bodyStart = (s: Symbol, body: string) => (s.loc.end_line ?? s.loc.line) - body.split(/\r?\n/).length + 1;

  const bodies = new Map<string, Symbol>();
  for (const s of index.symbols) {
    if (s.body === undefined) continue;
    scan(s.loc.file, s.body, bodyStart(s, s.body));
    bodies.set(`${s.loc.file}\0${s.body}`, s);
  }
  for (const h of index.handlers) {
    if (h.body === undefined) continue;
    const owner = bodies.get(`${h.loc.file}\0${h.body}`);
    scan(h.loc.file, h.body, owner ? bodyStart(owner, h.body) : h.loc.line);
  }
  for (const m of index.migrations) {
    const lines = (sqlSources.get(m.loc.file) ?? "").split(/\r?\n/);
    let at = 0;
    for (const stmt of m.statements) {
      while (at < lines.length && lines[at]!.trim().slice(0, 200) !== stmt) at++;
      scan(m.loc.file, stmt, at < lines.length ? at + 1 : m.loc.line);
      at++;
    }
  }
  for (const d of index.docs) scan(d.file, d.text, d.loc.line);

  return [...found.values()].sort((a, b) => cmp(a.file, b.file) || cmp(a.line, b.line) || cmp(a.rule, b.rule));
}
