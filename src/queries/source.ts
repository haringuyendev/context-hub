import type { Database } from "bun:sqlite";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import type { IndexJson } from "../../engine/types.ts";
import { readKnowledge, type KnowledgeStatus, type KnowledgeVersion } from "../knowledge.ts";
import { encodeCursor, MAX_REPLY_BYTES, shrink, cutText } from "../reply.ts";
import { empty, isEmpty, type Empty, type Row, type Source } from "./common.ts";

/** `meta.row` is set when the source is a report or test file: that index row. */
export type SourceText = {
  text: string; meta: Source & { current: boolean; row?: Record<string, unknown> };
  /** Knowledge item only: where it stands now and every version, oldest first. */
  status?: KnowledgeStatus; superseded_by?: string; versions?: KnowledgeVersion[]; versions_total?: number;
};
/** A knowledge item's reply lists at most this many versions (the newest); the rest are counted in `versions_total`. */
const VERSIONS_MAX = 10;
type Found = { text: string; row?: Record<string, unknown> } | undefined;

/**
 * Text behind a source. The current submission of a repo-branch is read from the tables; an
 * older one from its stored `index.json.gz` (`source_pruned` once that file is gone).
 * `dataDir` is where ingest wrote the payloads.
 */
export function getSource(db: Database, dataDir: string, src: Source): SourceText | Empty {
  const sub = db.query(
    `SELECT id, project_id, kind, repo, branch, "commit" AS "commit", payload_path, payload_pruned FROM submissions WHERE id = ?`,
  ).get(src.submission_id) as Row | null;
  if (!sub) return empty("no_match");
  const current = sub.kind !== "code-index"
    || !!db.query("SELECT 1 FROM repo_state WHERE submission_id = ?").get(sub.id);
  src = withOrigin(sub, src);
  const answer = (found: Found): SourceText | Empty =>
    found ? { text: found.text, meta: { ...src, current, ...(found.row ? { row: found.row } : {}) } } : empty("no_match");

  if (src.kind === "knowledge") return knowledgeText(db, sub, src);
  if (src.kind === "doc" || src.kind === "note") {
    const chunk = db.query(
      "SELECT text FROM chunks WHERE submission_id = ?1 AND file = ?2 AND (?3 IS NULL OR line = ?3) ORDER BY id LIMIT 1",
    ).get(sub.id, src.file, src.line ?? null) as Row | null;
    if (chunk) return answer({ text: chunk.text });
    if (sub.kind !== "code-index") return empty("no_match");
  }
  if (current) return answer(fromTables(db, `${sub.project_id}|${sub.repo}|${sub.branch}`, src));
  const index = readPayload(dataDir, sub);
  return index ? answer(fromPayload(index, src)) : empty("source_pruned");
}

/** A source from a ref carries no repo, branch or commit: they come from the submission row. */
function withOrigin(sub: Row, src: Source): Source {
  return {
    ...src,
    repo: src.repo ?? sub.repo ?? undefined, branch: src.branch ?? sub.branch ?? undefined, commit: src.commit ?? sub.commit ?? undefined,
  };
}

/**
 * An item is read by its key in the scope of the submission, so a source from an older version opens the newest one;
 * `current` says whether the source was the newest version.
 */
function knowledgeText(db: Database, sub: Row, src: Source): SourceText | Empty {
  const item = sub.kind === "knowledge" ? readKnowledge(db, sub.project_id, sub.repo, src.file) : null;
  if (!item) return empty("no_match");
  return {
    text: `# ${item.title}\n\n${item.body}`, meta: { ...src, current: item.source.submission_id === sub.id },
    status: item.status, ...(item.superseded_by ? { superseded_by: item.superseded_by } : {}), versions: item.versions.slice(-VERSIONS_MAX),
    ...(item.versions.length > VERSIONS_MAX ? { versions_total: item.versions.length } : {}),
  };
}

/** A report or test file row for `file`: its path is the text. */
const fileRow = (row: Record<string, unknown> | undefined): Found => (row ? { text: String(row.file), row } : undefined);

function fromTables(db: Database, rsk: string, src: Source): Found {
  if (src.kind === "commit") {
    const c = db.query("SELECT message, files_json FROM commits WHERE repo_state_key = ? AND hash = ?").get(rsk, src.file) as Row | null;
    return c ? { text: commitText(c.message, JSON.parse(c.files_json)) } : undefined;
  }
  const file = fileRow(
    (db.query("SELECT code, file FROM reports WHERE repo_state_key = ? AND file = ?").get(rsk, src.file)
      ?? db.query("SELECT file, module, feature FROM tests WHERE repo_state_key = ? AND file = ?").get(rsk, src.file)) as Row | undefined,
  );
  if (file && src.line === undefined) return file;
  const sym = db.query(
    `SELECT body, signature FROM symbols WHERE repo_state_key = ?1 AND loc_file = ?2 AND (?3 IS NULL OR loc_line = ?3)
     ORDER BY body IS NULL, loc_line, id LIMIT 1`,
  ).get(rsk, src.file, src.line ?? null) as Row | null;
  if (sym) return { text: sym.body ?? sym.signature };
  const mig = db.query("SELECT statements_json FROM migrations WHERE repo_state_key = ? AND loc_file = ?").get(rsk, src.file) as Row | null;
  return mig ? { text: (JSON.parse(mig.statements_json) as string[]).join("\n") } : file;
}

function fromPayload(index: IndexJson, src: Source): Found {
  const atLine = (loc: { file: string; line: number }) => loc.file === src.file && (src.line === undefined || loc.line === src.line);
  switch (src.kind) {
    case "commit": {
      const c = index.commits.find((x) => x.hash === src.file);
      return c && { text: commitText(c.message, c.files) };
    }
    case "doc":
    case "note": {
      const d = index.docs.find((x) => atLine(x.loc));
      return d && { text: d.text };
    }
    default: {
      const file = fileRow(index.reports.find((r) => r.file === src.file) ?? index.tests.find((t) => t.file === src.file));
      if (file && src.line === undefined) return file;
      const symbols = index.symbols.filter((s) => atLine(s.loc));
      const sym = symbols.find((s) => s.body !== undefined) ?? symbols[0];
      if (sym) return { text: sym.body ?? sym.signature };
      const mig = index.migrations.find((m) => m.loc.file === src.file);
      return mig ? { text: mig.statements.join("\n") } : file;
    }
  }
}

const commitText = (message: string, files: string[]) => `${message}\n\n${files.join("\n")}`;

function readPayload(dataDir: string, sub: Row): IndexJson | null {
  if (sub.payload_pruned || !sub.payload_path) return null;
  const file = join(dataDir, sub.payload_path, "index.json.gz");
  if (!existsSync(file)) return null;
  return JSON.parse(new TextDecoder().decode(Bun.gunzipSync(new Uint8Array(readFileSync(file)))));
}

/** A source read from `from` (a line, counted from 1): whole lines that fit the reply cap, and `more` when lines are left. */
export type SourceLines = SourceText & {
  range: { from_line: number; to_line: number; total_lines: number };
  more?: { tool: string; args: Record<string, unknown> }; truncated?: true;
};

const bytes = (v: unknown): number => Buffer.byteLength(JSON.stringify(v));
/** What a string costs inside a JSON string: its escaped length without the quotes. */
const jsonBytes = (s: string): number => bytes(s) - 2;
/** The knowledge parts (status, versions) may take at most this share of the cap, so lines always get room. */
const KNOWLEDGE_SHARE = MAX_REPLY_BYTES / 2;

/**
 * `getSource` split by line. A source that fits is returned whole; otherwise the lines from `from` that fit, with
 * `more` (same call plus a cursor) at the next line. One line longer than the room is cut on a character boundary
 * and marked `truncated`. The knowledge parts (status, superseded_by, versions) come with line 1 only.
 */
export function getSourceLines(
  db: Database, dataDir: string, src: Source, from: number, call: { tool: string; args: Record<string, unknown> },
): SourceLines | Empty {
  const found = getSource(db, dataDir, src);
  if (isEmpty(found)) return found;
  const lines = found.text.split("\n");
  const total = lines.length;
  if (from > total) return empty("from_line_past_end");

  const { text: _whole, meta, ...parts } = found;
  const head: Pick<SourceLines, "status" | "superseded_by" | "versions" | "versions_total"> = from === 1 ? parts : {};
  const rangeTo = (to: number) => ({ from_line: from, to_line: to, total_lines: total });
  const whole: SourceLines = { text: from === 1 ? found.text : lines.slice(from - 1).join("\n"), meta, range: rangeTo(total), ...head };
  if (bytes(whole) <= MAX_REPLY_BYTES) return whole;

  const shrunk = shrink({ head }, KNOWLEDGE_SHARE);
  const next = (to: number) => ({ tool: call.tool, args: { ...call.args, cursor: encodeCursor(call.tool, to + 1) } });
  const shell = { text: "", meta, range: rangeTo(total), ...shrunk.item.head, more: next(total), truncated: true };
  // A head that alone passes the cap leaves no room (never less than 0, or the trim loop below could not end).
  const room = Math.max(0, MAX_REPLY_BYTES - bytes(shell));

  let used = 0;
  let count = 0;
  while (from - 1 + count < total) {
    const cost = jsonBytes(lines[from - 1 + count]) + (count ? 2 : 0);
    if (used + cost > room) break;
    used += cost;
    count++;
  }
  let text: string;
  let cut = shrunk.cut;
  if (count === 0) {
    count = 1;
    cut = true;
    text = cutText(lines[from - 1], room);
    while (jsonBytes(text) > room) text = cutText(text, Math.max(0, Buffer.byteLength(text) - (jsonBytes(text) - room)));
  } else text = lines.slice(from - 1, from - 1 + count).join("\n");
  const to = from - 1 + count;
  return {
    text, meta, range: rangeTo(to), ...shrunk.item.head,
    ...(to < total ? { more: next(to) } : {}), ...(cut ? { truncated: true as const } : {}),
  };
}
