/**
 * Core store: the hub is a directory of markdown files with YAML frontmatter.
 * Everything else (CLI, MCP, REST) is a thin wrapper over these functions.
 *
 * Layout:
 *   hub/
 *     org/                     cross-project knowledge (people, systems, policies)
 *     projects/<slug>/
 *       index.md               1-page overview (what, why, status, links)
 *       state.md               current state: open work, blockers, who does what
 *       conventions.md         how we build here
 *       glossary.md            domain terms
 *       decisions/NNNN-*.md    ADR-style decisions
 *       log/YYYY-MM-DD.md      journal entries appended by agents/people
 */
import { promises as fs } from "node:fs";
import path from "node:path";
import YAML from "yaml";

export const HUB_ROOT = path.resolve(process.env.CTXHUB_ROOT ?? path.join(import.meta.dir, "..", "hub"));

export interface Doc {
  /** path relative to hub root, posix style */
  path: string;
  project: string | null; // null for org/ docs
  kind: string; // index | state | conventions | glossary | decision | log | org | note
  meta: Record<string, unknown>;
  body: string;
  updatedAt: string; // ISO
}

// ---------- frontmatter ----------
const FM_RE = /^---\r?\n([\s\S]*?)\r?\n---\r?\n?/;

export function parseFrontmatter(raw: string): { meta: Record<string, unknown>; body: string } {
  const m = raw.match(FM_RE);
  if (!m) return { meta: {}, body: raw };
  let meta: Record<string, unknown> = {};
  try {
    meta = (YAML.parse(m[1]) as Record<string, unknown>) ?? {};
  } catch {
    meta = {};
  }
  return { meta, body: raw.slice(m[0].length) };
}

export function serialize(meta: Record<string, unknown>, body: string): string {
  const fm = Object.keys(meta).length ? `---\n${YAML.stringify(meta).trimEnd()}\n---\n` : "";
  return fm + body.replace(/^\n+/, "");
}

// ---------- path helpers ----------
function safeRel(rel: string): string {
  const norm = path.posix.normalize(rel.replace(/\\/g, "/")).replace(/^\/+/, "");
  if (norm.startsWith("..") || norm.includes("/../")) throw new Error(`Unsafe path: ${rel}`);
  return norm;
}

function classify(rel: string): { project: string | null; kind: string } {
  const parts = rel.split("/");
  if (parts[0] === "projects" && parts.length >= 3) {
    const project = parts[1];
    const file = parts.slice(2).join("/");
    if (file === "index.md") return { project, kind: "index" };
    if (file === "state.md") return { project, kind: "state" };
    if (file === "conventions.md") return { project, kind: "conventions" };
    if (file === "glossary.md") return { project, kind: "glossary" };
    if (file.startsWith("decisions/")) return { project, kind: "decision" };
    if (file.startsWith("log/")) return { project, kind: "log" };
    return { project, kind: "note" };
  }
  if (parts[0] === "org") return { project: null, kind: "org" };
  return { project: null, kind: "note" };
}

async function walk(dir: string, out: string[] = []): Promise<string[]> {
  let entries: import("node:fs").Dirent[] = [];
  try {
    entries = await fs.readdir(dir, { withFileTypes: true });
  } catch {
    return out;
  }
  for (const e of entries) {
    if (e.name.startsWith(".") || e.name.startsWith("_")) continue;
    const full = path.join(dir, e.name);
    if (e.isDirectory()) await walk(full, out);
    else if (e.name.endsWith(".md")) out.push(full);
  }
  return out;
}

// ---------- read ----------
export async function readDoc(rel: string): Promise<Doc | null> {
  const r = safeRel(rel);
  const full = path.join(HUB_ROOT, r);
  let raw: string;
  let stat: import("node:fs").Stats;
  try {
    [raw, stat] = await Promise.all([fs.readFile(full, "utf8"), fs.stat(full)]);
  } catch {
    return null;
  }
  const { meta, body } = parseFrontmatter(raw);
  return { path: r, ...classify(r), meta, body, updatedAt: stat.mtime.toISOString() };
}

export async function listDocs(filter: { project?: string; kind?: string } = {}): Promise<Doc[]> {
  const files = await walk(HUB_ROOT);
  const docs: Doc[] = [];
  for (const f of files) {
    const rel = path.relative(HUB_ROOT, f).split(path.sep).join("/");
    const d = await readDoc(rel);
    if (!d) continue;
    if (filter.project && d.project !== filter.project) continue;
    if (filter.kind && d.kind !== filter.kind) continue;
    docs.push(d);
  }
  return docs.sort((a, b) => a.path.localeCompare(b.path));
}

export async function listProjects(): Promise<{ slug: string; title: string; status: string; summary: string }[]> {
  const idx = await listDocs({ kind: "index" });
  return idx.map((d) => ({
    slug: d.project!,
    title: String(d.meta.title ?? d.project),
    status: String(d.meta.status ?? "unknown"),
    summary: String(d.meta.summary ?? firstParagraph(d.body)),
  }));
}

function firstParagraph(body: string): string {
  const p = body
    .split(/\n\s*\n/)
    .map((s) => s.trim())
    .find((s) => s && !s.startsWith("#"));
  return p ?? "";
}

// ---------- write ----------
export async function writeDoc(rel: string, body: string, meta: Record<string, unknown> = {}): Promise<Doc> {
  const r = safeRel(rel);
  if (!r.endsWith(".md")) throw new Error("Only .md files are allowed");
  const full = path.join(HUB_ROOT, r);
  await fs.mkdir(path.dirname(full), { recursive: true });
  const existing = await readDoc(r);
  const merged = { ...(existing?.meta ?? {}), ...meta, updated: new Date().toISOString().slice(0, 10) };
  await fs.writeFile(full, serialize(merged, body), "utf8");
  return (await readDoc(r))!;
}

export async function appendDoc(rel: string, text: string): Promise<Doc> {
  const r = safeRel(rel);
  const existing = await readDoc(r);
  const body = existing ? existing.body.trimEnd() + "\n\n" + text.trim() + "\n" : text.trim() + "\n";
  return writeDoc(r, body, existing?.meta ?? {});
}

/** Append a journal entry to projects/<slug>/log/YYYY-MM-DD.md */
export async function logEntry(project: string, text: string, author: string): Promise<Doc> {
  const day = new Date().toISOString().slice(0, 10);
  const time = new Date().toISOString().slice(11, 16);
  const rel = `projects/${project}/log/${day}.md`;
  const existing = await readDoc(rel);
  const header = existing ? "" : `# Log ${day}\n\n`;
  const entry = `${header}## ${time} — ${author}\n\n${text.trim()}`;
  if (!existing) return writeDoc(rel, entry, { project, date: day });
  return appendDoc(rel, entry);
}

/** Create projects/<slug>/decisions/NNNN-<slug>.md in ADR format. */
export async function addDecision(
  project: string,
  title: string,
  fields: { context: string; decision: string; consequences?: string; alternatives?: string; author?: string },
): Promise<Doc> {
  const existing = await listDocs({ project, kind: "decision" });
  const n = String(existing.length + 1).padStart(4, "0");
  const slug = title
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "")
    .slice(0, 60);
  const rel = `projects/${project}/decisions/${n}-${slug}.md`;
  const body = [
    `# ${n}. ${title}`,
    "",
    "## Context",
    "",
    fields.context.trim(),
    "",
    "## Decision",
    "",
    fields.decision.trim(),
    "",
    "## Alternatives considered",
    "",
    (fields.alternatives ?? "—").trim(),
    "",
    "## Consequences",
    "",
    (fields.consequences ?? "—").trim(),
    "",
  ].join("\n");
  return writeDoc(rel, body, {
    title,
    status: "accepted",
    date: new Date().toISOString().slice(0, 10),
    author: fields.author ?? "unknown",
  });
}

// ---------- search ----------
export interface Hit {
  path: string;
  project: string | null;
  kind: string;
  title: string;
  score: number;
  snippet: string;
}

const KIND_WEIGHT: Record<string, number> = {
  index: 2.0,
  state: 1.8,
  decision: 1.6,
  conventions: 1.4,
  glossary: 1.3,
  org: 1.2,
  note: 1.0,
  log: 0.7,
};

export async function search(query: string, opts: { project?: string; limit?: number } = {}): Promise<Hit[]> {
  const terms = query
    .toLowerCase()
    .split(/\s+/)
    .map((t) => t.trim())
    .filter((t) => t.length > 1);
  if (!terms.length) return [];
  const docs = await listDocs({ project: opts.project });
  const hits: Hit[] = [];
  for (const d of docs) {
    const title = String(d.meta.title ?? d.path);
    const tags = Array.isArray(d.meta.tags) ? (d.meta.tags as unknown[]).join(" ") : "";
    const hayTitle = (title + " " + tags).toLowerCase();
    const hayBody = d.body.toLowerCase();
    let score = 0;
    let matched = 0;
    for (const t of terms) {
      const inTitle = hayTitle.includes(t);
      const bodyCount = countOcc(hayBody, t);
      if (inTitle || bodyCount) matched++;
      score += (inTitle ? 5 : 0) + Math.min(bodyCount, 10);
    }
    if (!matched) continue;
    // all terms matching is strongly preferred
    score *= matched === terms.length ? 2 : 1;
    score *= KIND_WEIGHT[d.kind] ?? 1;
    hits.push({ path: d.path, project: d.project, kind: d.kind, title, score, snippet: snippetFor(d.body, terms) });
  }
  return hits.sort((a, b) => b.score - a.score).slice(0, opts.limit ?? 10);
}

function countOcc(hay: string, needle: string): number {
  let n = 0,
    i = 0;
  while ((i = hay.indexOf(needle, i)) !== -1) {
    n++;
    i += needle.length;
  }
  return n;
}

function snippetFor(body: string, terms: string[], width = 220): string {
  const lower = body.toLowerCase();
  let pos = -1;
  for (const t of terms) {
    const i = lower.indexOf(t);
    if (i !== -1 && (pos === -1 || i < pos)) pos = i;
  }
  if (pos === -1) return body.slice(0, width).replace(/\s+/g, " ").trim();
  const start = Math.max(0, pos - width / 3);
  return (
    (start > 0 ? "…" : "") +
    body
      .slice(start, start + width)
      .replace(/\s+/g, " ")
      .trim() +
    "…"
  );
}

// ---------- brief: the one-call "get me up to speed" pack ----------
export interface BriefOptions {
  /** approx max characters (≈ tokens * 4). default 24000 ≈ 6k tokens */
  maxChars?: number;
  /** include N most recent log days. default 3 */
  logDays?: number;
}

export async function brief(project: string, opts: BriefOptions = {}): Promise<string> {
  const maxChars = opts.maxChars ?? 24000;
  const logDays = opts.logDays ?? 3;
  const docs = await listDocs({ project });
  if (!docs.length) throw new Error(`Unknown project: ${project}`);

  const pick = (kind: string) => docs.find((d) => d.kind === kind);
  const sections: { title: string; text: string; priority: number }[] = [];

  const index = pick("index");
  if (index) sections.push({ title: `PROJECT: ${index.meta.title ?? project}`, text: metaLine(index) + index.body, priority: 0 });
  const state = pick("state");
  if (state) sections.push({ title: "CURRENT STATE", text: state.body, priority: 1 });

  const decisions = docs.filter((d) => d.kind === "decision").sort((a, b) => b.path.localeCompare(a.path));
  if (decisions.length) {
    const lines = decisions.map((d) => {
      const dec = extractSection(d.body, "Decision");
      return `- [${String(d.meta.date ?? "")}] ${d.meta.title ?? d.path}: ${dec.split("\n")[0]}`;
    });
    sections.push({ title: `DECISIONS (${decisions.length}, newest first)`, text: lines.join("\n"), priority: 2 });
  }

  const conv = pick("conventions");
  if (conv) sections.push({ title: "CONVENTIONS", text: conv.body, priority: 3 });
  const gloss = pick("glossary");
  if (gloss) sections.push({ title: "GLOSSARY", text: gloss.body, priority: 5 });

  const logs = docs
    .filter((d) => d.kind === "log")
    .sort((a, b) => b.path.localeCompare(a.path))
    .slice(0, logDays);
  if (logs.length) sections.push({ title: `RECENT LOG (last ${logs.length} day(s))`, text: logs.map((l) => l.body).join("\n\n"), priority: 4 });

  const notes = docs.filter((d) => d.kind === "note");
  if (notes.length)
    sections.push({
      title: "OTHER DOCS (fetch with hub_get)",
      text: notes.map((n) => `- ${n.path}${n.meta.title ? ` — ${n.meta.title}` : ""}`).join("\n"),
      priority: 6,
    });

  // budget: fill by priority, truncate the lowest-priority sections first
  sections.sort((a, b) => a.priority - b.priority);
  let budget = maxChars;
  const out: string[] = [`<context-hub project="${project}" generated="${new Date().toISOString()}">`];
  for (const s of sections) {
    const head = `\n## ${s.title}\n\n`;
    let text = s.text.trim();
    if (head.length + text.length > budget) {
      const room = budget - head.length - 40;
      if (room < 200) break;
      text = text.slice(0, room) + "\n…[truncated — fetch full doc with hub_get]";
    }
    out.push(head + text);
    budget -= head.length + text.length;
  }
  out.push("\n</context-hub>\n");
  return out.join("");
}

function metaLine(d: Doc): string {
  const keep = ["status", "owner", "repo", "stack", "links", "tags"];
  const parts = keep.filter((k) => d.meta[k] !== undefined).map((k) => `${k}: ${fmt(d.meta[k])}`);
  return parts.length ? parts.join(" | ") + "\n\n" : "";
}
function fmt(v: unknown): string {
  if (Array.isArray(v)) return v.map(String).join(", ");
  if (v && typeof v === "object") return JSON.stringify(v);
  return String(v);
}

export function extractSection(body: string, heading: string): string {
  const re = new RegExp(`^##\\s+${heading}\\s*$`, "im");
  const m = body.match(re);
  if (!m || m.index === undefined) return "";
  const rest = body.slice(m.index + m[0].length);
  const next = rest.search(/^##\s+/m);
  return (next === -1 ? rest : rest.slice(0, next)).trim();
}
