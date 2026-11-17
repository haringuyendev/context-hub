/**
 * JSON shapes of the hub, declared again here because plugin/ imports nothing from outside plugin/.
 * tests/plugin-repo.test.ts fails when a field drifts from src/.
 */
export type RepoConfig = {
  project: string;
  repo: string;
  origin: string;
  local_path?: string;
  conventions: "his-server" | "generic" | "folder";
  default_branch: string;
  exclude: string[];
  feature_regex: string;
};

export type NoteRefs = { files: string[]; symbols: string[]; features: string[]; tickets: string[] };
export type NoteSections = { doing: string; done: string; decisions: string; abandoned: string; pointers: string; next: string };
export type WorkNoteInput = {
  project: string; repo: string; branch: string; commit: string; session_id: string;
  auto: boolean; dirty: boolean; refs: NoteRefs; sections?: NoteSections;
  /** Which agent wrote the note (`claude-code`, `codex`); informational only, never used to filter. */
  agent?: string;
};

export type SourceKind = "code" | "doc" | "note" | "commit" | "knowledge";
export type Source = {
  submission_id: number;
  repo?: string;
  branch?: string;
  file: string;
  line?: number;
  end_line?: number;
  commit?: string;
  kind: SourceKind;
};

export type SearchKind = "doc" | "feature" | "symbol" | "commit" | "note" | "file" | "knowledge";
export type KnowledgeKind = "decision" | "convention" | "fact" | "guide";
export type KnowledgeLine = { key: string; kind: KnowledgeKind; title: string; repo?: string; updated_at: string; source: Source };
export type KnowledgeFileLine = KnowledgeLine & { first_line: string; stale?: Stale };
export type Stale = { commits: number; index_commit: string } | { unknown: true };
export type NoteView = {
  id: number; session_id: string; created_at: string; branch: string; commit: string; auto: boolean; dirty: boolean;
  refs: NoteRefs; sections?: NoteSections; later_files: string[]; stale: Stale; source: Source; agent?: string;
};
export type RepoStateView = {
  project: string; repo: string; branch: string;
  index: { commit: string; submitted_at: string } | null;
  notes: NoteView[];
  knowledge?: KnowledgeLine[];
  unwritten: { session_id: string; created_at: string; files: string[]; source: Source }[];
};
export type FileView = {
  path: string; notes: NoteView[];
  knowledge?: KnowledgeFileLine[];
  commits: { hash: string; date: string; author: string; message: string; source: Source }[];
  features: string[]; symbols: { name: string; kind: string; line: number }[];
};
export type RecallItem = {
  key: string; kind: SearchKind; title: string; snippet: string; source: Source; note?: NoteView;
  body?: string; item_kind?: KnowledgeKind; stale?: Stale; refs?: { files: string[] }; updated_at?: string;
};
