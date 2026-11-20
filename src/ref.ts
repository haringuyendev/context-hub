import { HttpError } from "./auth.ts";
import type { Source, SourceKind } from "./queries/common.ts";

/** One letter per source kind, the first field of a ref. */
const LETTER: Record<SourceKind, string> = { code: "c", doc: "d", note: "n", commit: "m", knowledge: "k" };
const KIND = new Map(Object.entries(LETTER).map(([kind, letter]) => [letter, kind as SourceKind]));
const invalid = () => new HttpError(422, "invalid_field:ref");

/**
 * A short string standing for a source: `<kind letter>.<submission_id>.<line or 0>.<file as base64url>`.
 * The file slot holds whatever `getSource` looks the item up by, so a knowledge source carries its key there
 * and a commit source its hash. Repo, branch, commit and end_line are not carried: `getSource` reads the
 * first three from the submission.
 */
export function encodeRef(s: Source): string {
  return [LETTER[s.kind], s.submission_id, s.line ?? 0, Buffer.from(s.file, "utf8").toString("base64url")].join(".");
}

/** Inverse of `encodeRef`; anything that is not a ref throws `invalid_field:ref`. */
export function decodeRef(ref: string): Source {
  const m = /^([cdnmk])\.(\d+)\.(\d+)\.([A-Za-z0-9_-]+)$/.exec(ref);
  if (!m) throw invalid();
  const submission_id = Number(m[2]);
  const line = Number(m[3]);
  const file = Buffer.from(m[4]!, "base64url").toString("utf8");
  if (!Number.isSafeInteger(submission_id) || !Number.isSafeInteger(line) || file === "") throw invalid();
  return { submission_id, file, ...(line > 0 ? { line } : {}), kind: KIND.get(m[1]!)! };
}

/** A human-readable place for a source, shown beside a hit. */
export function atOf(s: Source): string {
  switch (s.kind) {
    case "code": return `${s.repo ?? ""}@${(s.commit ?? "").slice(0, 7)}:${s.file}:${s.line ?? 0}`;
    case "doc": return s.line === undefined ? s.file : `${s.file}#${s.line}`;
    case "note": return `note:${s.repo ?? ""}`;
    case "commit": return `${s.repo ?? ""}@${s.file.slice(0, 7)}`;
    case "knowledge": return `knowledge:${s.file}`;
  }
}

/** An item with its `source` object swapped for the short `ref` (read with hub_get) and the citation `at`. */
export function withRef<T extends { source: Source }>({ source, ...rest }: T): Omit<T, "source"> & { ref: string; at: string } {
  return { ...rest, ref: encodeRef(source), at: atOf(source) };
}
