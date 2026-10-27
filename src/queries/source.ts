import type { Database } from "bun:sqlite";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import type { IndexJson } from "../../engine/types.ts";
import { empty, type Empty, type Row, type Source } from "./common.ts";

export type SourceText = { text: string; meta: Source & { current: boolean } };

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
  const answer = (text: string | undefined): SourceText | Empty =>
    text === undefined ? empty("no_match") : { text, meta: { ...src, current } };

  if (src.kind === "doc" || src.kind === "note") {
    const chunk = db.query(
      "SELECT text FROM chunks WHERE submission_id = ?1 AND file = ?2 AND (?3 IS NULL OR line = ?3) ORDER BY id LIMIT 1",
    ).get(sub.id, src.file, src.line ?? null) as Row | null;
    if (chunk) return answer(chunk.text);
    if (sub.kind !== "code-index") return empty("no_match");
  }
  if (current) return answer(fromTables(db, `${sub.project_id}|${sub.repo}|${sub.branch}`, src));
  const index = readPayload(dataDir, sub);
  return index ? answer(fromPayload(index, src)) : empty("source_pruned");
}

function fromTables(db: Database, rsk: string, src: Source): string | undefined {
  if (src.kind === "commit") {
    const c = db.query("SELECT message, files_json FROM commits WHERE repo_state_key = ? AND hash = ?").get(rsk, src.file) as Row | null;
    return c ? commitText(c.message, JSON.parse(c.files_json)) : undefined;
  }
  const sym = db.query(
    `SELECT body, signature FROM symbols WHERE repo_state_key = ?1 AND loc_file = ?2 AND (?3 IS NULL OR loc_line = ?3)
     ORDER BY body IS NULL, loc_line, id LIMIT 1`,
  ).get(rsk, src.file, src.line ?? null) as Row | null;
  if (sym) return sym.body ?? sym.signature;
  const mig = db.query("SELECT statements_json FROM migrations WHERE repo_state_key = ? AND loc_file = ?").get(rsk, src.file) as Row | null;
  return mig ? (JSON.parse(mig.statements_json) as string[]).join("\n") : undefined;
}

function fromPayload(index: IndexJson, src: Source): string | undefined {
  const atLine = (loc: { file: string; line: number }) => loc.file === src.file && (src.line === undefined || loc.line === src.line);
  switch (src.kind) {
    case "commit": {
      const c = index.commits.find((x) => x.hash === src.file);
      return c && commitText(c.message, c.files);
    }
    case "doc":
    case "note":
      return index.docs.find((d) => atLine(d.loc))?.text;
    default: {
      const symbols = index.symbols.filter((s) => atLine(s.loc));
      const sym = symbols.find((s) => s.body !== undefined) ?? symbols[0];
      if (sym) return sym.body ?? sym.signature;
      return index.migrations.find((m) => m.loc.file === src.file)?.statements.join("\n");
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
