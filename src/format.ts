/**
 * The data format of the hub, independent of any agent: the version, and the top-level fields of
 * each kind of data the hub accepts. docs/data-format.md describes the same fields in prose and
 * tests/data-format.test.ts checks the document and the validators against this list.
 * `required` means the validator refuses the payload without the field; a field it fills in or
 * defaults is listed as not required.
 */
export const FORMAT_VERSION = "1";

type Field = { name: string; required: boolean };
const required = (...names: string[]): Field[] => names.map((name) => ({ name, required: true }));
const optional = (...names: string[]): Field[] => names.map((name) => ({ name, required: false }));

export const FIELDS: Record<string, Field[]> = {
  /** `IndexJson` (engine/types.ts), as checked by `isValidIndex`: a missing list reads as empty. */
  index: [
    ...required("engine_version", "repo", "branch", "commit", "ancestors"),
    ...optional(
      "indexed_at", "conventions", "files", "features", "endpoints", "handlers", "services", "entities",
      "migrations", "reports", "tests", "symbols", "calls", "commits", "docs", "warnings",
    ),
  ],
  /** `WorkNoteInput` (src/notes.ts); `sections` is required when `auto` is false. */
  "work-note": [
    ...required("project", "repo", "branch", "commit", "session_id", "auto", "dirty"),
    ...optional("refs", "sections", "agent"),
  ],
  /** The plain-text note of `hub_submit` with `kind: "session-note"`; text with a secret is refused, not redacted. */
  "session-note": required("project", "repo", "branch", "commit", "text"),
  /** `KnowledgeInput` (src/knowledge.ts). */
  knowledge: [
    ...required("project", "kind", "title", "body"),
    ...optional("repo", "key", "refs", "supersedes", "status", "agent"),
  ],
  /** `RepoConfig` (src/repos.ts) plus the `move` option; exactly one of `origin` and `local_path` identifies the repo. */
  repo: [
    ...required("project", "repo", "conventions", "default_branch", "exclude"),
    ...optional("origin", "local_path", "feature_regex", "move"),
  ],
  /** Arguments of the MCP tool `hub_submit_document`. */
  document: [
    ...required("project", "filename", "content"),
    ...optional("encoding", "note"),
  ],
};
