import type { Database } from "bun:sqlite";
import { extractFeatureCodes } from "../../engine/features.ts";
import {
  knowledgeBySubmission, knowledgeForFile, knowledgeLines, knowledgeRejectedForFile,
  type KnowledgeFileLine, type KnowledgeKind, type KnowledgeLine, type RecalledKnowledge,
} from "../knowledge.ts";
import type { NoteRefs, NoteSections } from "../notes.ts";
import {
  CONFIG, codeSource, empty, findProject, fold, IN_JSON, parseJson, selectStates,
  type Empty, type Project, type RepoState, type Row, type Source, type Stale,
} from "./common.ts";
import type { SearchKind } from "./search.ts";

/** Commits of the current index that touched the note's files after the note's commit. */
export type { Stale };
export type NoteView = {
  id: number; session_id: string; created_at: string; branch: string; commit: string; auto: boolean; dirty: boolean;
  refs: NoteRefs; sections?: NoteSections; later_files: string[]; stale: Stale; source: Source; agent?: string;
};
export type RepoStateView = {
  project: string; repo: string; branch: string;
  index: { commit: string; submitted_at: string } | null;
  notes: NoteView[];
  /** Active knowledge items of the repo and its project, at most five, titles only. Optional so a client still reads a hub that predates them. */
  knowledge?: KnowledgeLine[];
  unwritten: { session_id: string; created_at: string; files: string[]; source: Source }[];
};
export type FileView = {
  path: string; notes: NoteView[];
  /** Active knowledge items that name the file in their refs. Optional like `RepoStateView.knowledge`. */
  knowledge?: KnowledgeFileLine[];
  commits: { hash: string; date: string; author: string; message: string; source: Source }[];
  features: string[]; symbols: { name: string; kind: string; line: number }[];
};
/** A recalled knowledge item also carries `body`, `item_kind` (decision, convention, ...), `refs.files`, `updated_at` and, when it has file refs, `stale`. */
export type RecallItem = {
  key: string; kind: SearchKind; title: string; snippet: string; source: Source; note?: NoteView;
  body?: string; item_kind?: KnowledgeKind; stale?: Stale; refs?: { files: string[] }; updated_at?: string;
};

const MAX_NOTES = 3;
const MAX_UNWRITTEN = 5;
const MAX_FILE_COMMITS = 10;
const MAX_RECALL = 3;
/** Only this many characters of a prompt are examined. */
const PROMPT_CHARS = 2000;
/** Bounds on what one prompt can ask the database for. */
const MAX_TOKENS = 60;
const MAX_WORDS = 30;
const SNIPPET_CHARS = 200;
/** Candidate chunks read from the full-text index before the two-word check. */
const CANDIDATES = 100;

/**
 * Words that never make a prompt match by themselves: common Vietnamese (folded, no diacritics)
 * and English function words and filler verbs. Deliberately short; a word missing here only
 * costs a weaker match because an item still needs two different meaningful words.
 */
const STOP_WORDS = new Set([
  // Vietnamese
  "anh", "chi", "em", "toi", "minh", "ban", "oi", "nhe", "nha", "chao", "cam", "xin", "vui", "long",
  "va", "la", "cua", "cho", "voi", "trong", "tren", "duoi", "mot", "nhung", "cac", "nhieu", "khong", "chua", "co",
  "duoc", "bi", "boi", "tai", "theo", "ve", "nay", "kia", "do", "day", "thi", "ma", "de", "neu", "khi", "cung",
  "van", "con", "lai", "nua", "roi", "da", "dang", "se", "can", "muon", "giup", "lam", "hay", "the", "nao",
  "gi", "sao", "nhu", "tu", "den", "ra", "vao", "len", "xuong", "rat", "hon", "qua", "sua", "them", "xem",
  // English
  "the", "and", "for", "with", "this", "that", "from", "are", "was", "were", "have", "has", "had", "not", "but",
  "you", "your", "can", "could", "should", "would", "will", "please", "hello", "thanks", "thank", "how", "what",
  "why", "when", "where", "which", "who", "there", "their", "then", "than", "into", "out", "about", "just",
  "also", "some", "any", "all", "get", "got", "let", "need", "want", "help", "fix", "add", "make", "use", "see",
]);

const TICKET = /[A-Z][A-Z0-9]+-\d+/g;
const FILE_EXTENSION = /\.[A-Za-z0-9]{1,5}$/;
const IDENTIFIER = /^[A-Za-z_][A-Za-z0-9_]{2,99}$/;

const noteSource = (r: Row): Source => ({
  submission_id: r.id, repo: r.repo, branch: r.branch, commit: r.commit, file: "note.md", line: 1, kind: "note",
});
const snippetOf = (text: string) => {
  const flat = text.replace(/\s+/g, " ").trim();
  return [...flat].length > SNIPPET_CHARS ? `${[...flat].slice(0, SNIPPET_CHARS).join("")}…` : flat;
};

/** Work-note rows (with their submission columns) of one repo, newest first. */
const NOTE_SELECT = `SELECT s.id AS id, s.created_at AS created_at, s.repo AS repo, s.branch AS branch, s."commit" AS "commit",
    w.session_id AS session_id, w.auto AS auto, w.dirty AS dirty, w.refs_json AS refs_json, w.sections_json AS sections_json, w.agent AS agent
  FROM work_notes w JOIN submissions s ON s.id = w.submission_id`;
const NEWEST_FIRST = "ORDER BY s.created_at DESC, s.id DESC";

const notesOfRepo = (db: Database, project: Project, repo: string): Row[] =>
  db.query(`${NOTE_SELECT} WHERE s.project_id = ? AND s.repo = ? ${NEWEST_FIRST}`).all(project.id, repo) as Row[];

const notesByIds = (db: Database, project: Project, ids: number[]): Row[] =>
  ids.length
    ? db.query(`${NOTE_SELECT} WHERE s.project_id = ? AND s.id ${IN_JSON} ${NEWEST_FIRST}`).all(project.id, JSON.stringify(ids)) as Row[]
    : [];

const refsOf = (r: Row): NoteRefs => {
  const refs = JSON.parse(r.refs_json) as Partial<NoteRefs>;
  return { files: refs.files ?? [], symbols: refs.symbols ?? [], features: refs.features ?? [], tickets: refs.tickets ?? [] };
};

type IndexedCommits = { hashes: string[]; files: Set<string>[] };

/**
 * Turns note rows into `NoteView`s. The index a note is compared with is the one repo-state of
 * its repo chosen like every other query (`branch`, else the project's default, else the
 * freshest branch); commits and same-session notes are read once per repo.
 */
function noteViewer(db: Database, project: Project, branch?: string) {
  const states = new Map(selectStates(db, project, branch).map((s) => [s.repo, s]));
  const commitsOf = new Map<string, IndexedCommits>();
  const sessions = new Map<string, Row[]>();

  const indexed = (state: RepoState): IndexedCommits => {
    let c = commitsOf.get(state.rsk);
    if (!c) {
      const rows = db.query("SELECT hash, files_json FROM commits WHERE repo_state_key = ? ORDER BY id").all(state.rsk) as Row[];
      c = { hashes: rows.map((r) => r.hash), files: rows.map((r) => new Set(parseJson(r.files_json) as string[])) };
      commitsOf.set(state.rsk, c);
    }
    return c;
  };
  /** The index orders commits newest first, so the ones after the note's commit have lower positions. */
  const stale = (row: Row, files: string[]): Stale => {
    const state = states.get(row.repo);
    if (!state) return { unknown: true };
    const c = indexed(state);
    const at = c.hashes.indexOf(row.commit);
    if (at < 0) return { unknown: true };
    let commits = 0;
    for (let i = 0; i < at; i++) if (files.some((f) => c.files[i].has(f))) commits++;
    return { commits, index_commit: state.commit };
  };
  const laterFiles = (row: Row, own: string[]): string[] => {
    const k = `${row.repo}|${row.session_id}`;
    let all = sessions.get(k);
    if (!all) {
      all = db.query(`${NOTE_SELECT} WHERE s.project_id = ? AND s.repo = ? AND w.session_id = ? ${NEWEST_FIRST}`)
        .all(project.id, row.repo, row.session_id) as Row[];
      sessions.set(k, all);
    }
    const out = new Set<string>();
    for (const n of [...all].reverse()) { // oldest first, so files keep the order the session touched them
      const later = n.created_at > row.created_at || (n.created_at === row.created_at && n.id > row.id);
      if (!n.auto || !later || n.branch !== row.branch) continue; // another checkout's work in the same session is not this note's
      for (const f of refsOf(n).files) if (!own.includes(f)) out.add(f);
    }
    return [...out];
  };

  return (row: Row): NoteView => {
    const refs = refsOf(row);
    return {
      id: row.id, session_id: row.session_id, created_at: row.created_at, branch: row.branch, commit: row.commit,
      auto: !!row.auto, dirty: !!row.dirty, refs,
      ...(row.sections_json ? { sections: JSON.parse(row.sections_json) as NoteSections } : {}),
      later_files: laterFiles(row, refs.files), stale: stale(row, refs.files), source: noteSource(row),
      ...(row.agent ? { agent: row.agent as string } : {}),
    };
  };
}

/** Is the repo known to the hub: enrolled, or at least one submission names it. */
function repoKnown(db: Database, project: Project, repo: string): boolean {
  return !!db.query("SELECT 1 FROM repos WHERE project_id = ? AND name = ?").get(project.id, repo)
    || !!db.query("SELECT 1 FROM submissions WHERE project_id = ? AND repo = ? LIMIT 1").get(project.id, repo);
}

/**
 * What a session should know on start: the index the hub holds, up to three prose notes (the
 * newest of each session and branch, asked branch first), and sessions that left only automatic notes on a branch.
 * Notes are shared across checkouts and branches of the repo.
 */
export function repoState(db: Database, project: string, repo: string, branch: string): RepoStateView | Empty {
  const p = findProject(db, project);
  if (!p) return empty("project_not_found");
  if (!repoKnown(db, p, repo)) return empty("repo_not_found");

  const state = selectStates(db, p, branch).find((s) => s.repo === repo);
  const submitted = state
    ? (db.query("SELECT created_at FROM submissions WHERE id = ?").get(state.submission_id) as { created_at: string })
    : undefined;

  // Keyed by session and branch: a session opened in a parent folder writes one note per checkout, all with
  // its session id. Two checkouts on the same branch in one session still share a key (the newer note wins).
  const key = (row: Row) => `${row.session_id}\n${row.branch}`;
  const prose = new Map<string, Row>();
  const autos = new Map<string, Row[]>();
  for (const row of notesOfRepo(db, p, repo)) { // newest first: the first prose note of a key is its newest
    if (!row.auto) {
      if (!prose.has(key(row))) prose.set(key(row), row);
    } else {
      autos.set(key(row), [...(autos.get(key(row)) ?? []), row]);
    }
  }
  const view = noteViewer(db, p, branch);
  const notes = [...prose.values()]
    .sort((a, b) => Number(b.branch === branch) - Number(a.branch === branch)) // stable: newest first within a group
    .slice(0, MAX_NOTES).map(view);
  const unwritten = [...autos]
    .filter(([k]) => !prose.has(k))
    .slice(0, MAX_UNWRITTEN)
    .map(([, rows]) => ({
      session_id: rows[0].session_id, created_at: rows[0].created_at,
      files: [...new Set(rows.flatMap((r) => refsOf(r).files))], source: noteSource(rows[0]),
    }));
  return {
    project, repo, branch,
    index: state ? { commit: state.commit, submitted_at: submitted!.created_at } : null,
    notes, knowledge: knowledgeLines(db, p.id, repo), unwritten,
  };
}

/** Notes of `repo` whose `note_refs` of `kind` has one of `values` (exact) or a value ending in `suffix` + that value. */
function notesReferencing(db: Database, p: Project, repo: string | null, kind: string, value: string, suffix: "/" | "." | null): number[] {
  const rows = db.query(
    `SELECT DISTINCT r.submission_id AS id FROM note_refs r JOIN submissions s ON s.id = r.submission_id
     WHERE s.project_id = ?1 AND (?2 IS NULL OR r.repo = ?2) AND r.kind = ?3
       AND (r.value = ?4 OR (?5 IS NOT NULL AND length(r.value) > length(?4) + 1
            AND substr(r.value, -(length(?4) + 1)) = ?5 || ?4))`,
  ).all(p.id, repo, kind, value, suffix) as { id: number }[];
  return rows.map((r) => r.id);
}

/** Notes that reference the symbol, by its name or its qualified name. */
export function notesForSymbol(db: Database, project: Project, repo: string, branch: string, name: string, qualified: string): NoteView[] {
  const ids = new Set<number>();
  for (const value of new Set([name, qualified])) for (const id of notesReferencing(db, project, repo, "symbol", value, null)) ids.add(id);
  const view = noteViewer(db, project, branch);
  return notesByIds(db, project, [...ids]).map(view);
}

/** What the hub knows about one file of a repo: notes that name it, its commits, features and symbols. */
export function fileHistory(db: Database, project: string, repo: string, path: string): FileView | Empty {
  const p = findProject(db, project);
  if (!p) return empty("project_not_found");
  if (!repoKnown(db, p, repo)) return empty("repo_not_found");

  const view = noteViewer(db, p);
  const notes = notesByIds(db, p, notesReferencing(db, p, repo, "file", path, null)).map(view);
  const state = selectStates(db, p).find((s) => s.repo === repo);
  let commits: FileView["commits"] = [];
  let features: string[] = [];
  let symbols: FileView["symbols"] = [];
  if (state) {
    commits = (db.query(
      `SELECT hash, date, author, message FROM commits WHERE repo_state_key = ?1
         AND ?2 IN (SELECT value FROM json_each(files_json)) ORDER BY id LIMIT ?3`,
    ).all(state.rsk, path, MAX_FILE_COMMITS) as Row[]).map((c) => ({
      hash: c.hash, date: c.date ?? "", author: c.author ?? "", message: c.message ?? "",
      source: codeSource(state, { file: c.hash }, "commit"),
    }));
    const syms = db.query(
      "SELECT name, kind, loc_line, feature FROM symbols WHERE repo_state_key = ? AND loc_file = ? ORDER BY loc_line, id",
    ).all(state.rsk, path) as Row[];
    symbols = syms.map((s) => ({ name: s.name, kind: s.kind, line: s.loc_line }));
    const fromTable = db.query(
      "SELECT code FROM features WHERE repo_state_key = ?1 AND ?2 IN (SELECT value FROM json_each(files_json)) ORDER BY id",
    ).all(state.rsk, path) as Row[];
    features = [...new Set([...fromTable.map((f) => f.code as string), ...syms.map((s) => s.feature as string | null).filter((f): f is string => !!f)])];
  }
  const knowledge = [...knowledgeForFile(db, p.id, repo, path, state), ...knowledgeRejectedForFile(db, p.id, repo, path)];
  if (!notes.length && !knowledge.length && !commits.length && !features.length && !symbols.length) return empty("no_match");
  return { path, notes, knowledge, commits, features, symbols };
}

/** `finish` fills in what is costly to compute, and runs only for the items that are returned. */
type Found = { item: RecallItem; repo: string | undefined; sid: number; finish?: () => void };

/**
 * Items that clearly match a user prompt, at most three; `[]` when nothing does. Reads only the
 * first 2,000 characters. With an identifier in the prompt (feature code, ticket, file path or
 * name, symbol name) the answer is what the hub holds on that identifier: notes first, then the
 * feature, symbol or file itself. Without one, an item matches when it contains at least two
 * different meaningful words of the prompt. Knowledge items (of the repo, then of its project) come
 * first, then same-repo items, notes before other kinds, newest first; `exclude` lists keys already shown.
 */
export function recall(db: Database, q: { project: string; repo: string; prompt: string; exclude: string[] }): RecallItem[] {
  const p = findProject(db, q.project);
  if (!p) return [];
  const prompt = q.prompt.slice(0, PROMPT_CHARS);
  const view = noteViewer(db, p);
  const states = selectStates(db, p);
  const byRsk = new Map(states.map((s) => [s.rsk, s]));
  const rsks = JSON.stringify(states.map((s) => s.rsk));

  const indexState = states.find((s) => s.repo === q.repo);
  const knowledge = (ids: number[]) => knowledgeBySubmission(db, p.id, q.repo, ids, indexState).map(knowledgeItem);
  const found = byIdentifier(db, p, prompt, view, byRsk, rsks, q.repo, knowledge) ?? byWords(db, p, prompt, q.repo, states, view, knowledge);
  const seen = new Set(q.exclude);
  const items: Found[] = [];
  for (const f of found) {
    if (seen.has(f.item.key)) continue;
    seen.add(f.item.key);
    items.push(f);
  }
  const rank = (f: Found) => [f.item.kind === "knowledge" ? 0 : 1, f.repo === q.repo ? 0 : 1, f.item.kind === "note" ? 0 : 1];
  items.sort((a, b) => {
    const [ra, rb] = [rank(a), rank(b)];
    return ra[0] - rb[0] || ra[1] - rb[1] || ra[2] - rb[2] || b.sid - a.sid;
  });
  return items.slice(0, MAX_RECALL).map((f) => {
    f.finish?.();
    return f.item;
  });
}

const keyOf = (kind: SearchKind, source: Source) => `${kind}:${source.submission_id}:${source.file}:${source.line ?? 0}`;

function noteItem(row: Row, view: (r: Row) => NoteView): Found {
  const note = view(row);
  const text = noteText(row);
  const item: RecallItem = {
    key: keyOf("note", note.source), kind: "note", title: `Ghi chú phiên làm việc (${row.branch})`,
    snippet: snippetOf(text), source: note.source, note,
  };
  return { item, repo: row.repo, sid: row.id };
}

/** A recalled knowledge item. Its key is the item's, not a version's, so it holds across rewrites and cannot equal a note's. */
function knowledgeItem(k: RecalledKnowledge): Found {
  const item: RecallItem = {
    key: `knowledge:${k.repo ?? ""}:${k.key}`, kind: "knowledge", title: k.title, snippet: snippetOf(k.body), source: k.source,
    body: k.body, item_kind: k.kind, updated_at: k.updated_at,
  };
  const finish = () => {
    item.refs = { files: k.files() };
    const stale = k.stale();
    if (stale) item.stale = stale;
  };
  return { item, repo: k.repo ?? "", sid: k.source.submission_id, finish };
}

/** Text of a note for the snippet: its prose sections, or the file list of an automatic note. */
function noteText(row: Row): string {
  if (row.sections_json) return Object.values(JSON.parse(row.sections_json) as NoteSections).filter((s) => s.trim()).join(" ");
  return refsOf(row).files.join(" ");
}

/** Splits a prompt into candidate tokens: whitespace and brackets separate, edge punctuation goes. */
function tokensOf(prompt: string): string[] {
  const raw = prompt.split(/[\s,;()[\]{}"'`<>]+/).map((t) => t.replace(/^[.,:;!?]+|[.,:;!?]+$/g, "")).filter(Boolean);
  return [...new Set(raw)].slice(0, MAX_TOKENS);
}

/** Matches by identifier, or `null` when the prompt names none (the word rule then applies). */
function byIdentifier(
  db: Database, p: Project, prompt: string,
  view: (r: Row) => NoteView, byRsk: Map<string, RepoState>, rsks: string, repo: string,
  knowledge: (ids: number[]) => Found[],
): Found[] | null {
  const noteIds = new Set<number>();
  const hits: Found[] = [];
  let named = false;
  /** Submissions naming the identifier; a knowledge version counts only when it is the newest, active one of an item of this repo or the project. */
  const referencing = (kind: string, value: string, suffix: "/" | "." | null): number[] => {
    const ids = notesReferencing(db, p, null, kind, value, suffix);
    if (!ids.length) return ids;
    const ignored = new Set((db.query(
      `SELECT k.submission_id AS id FROM knowledge k WHERE k.submission_id IN (SELECT value FROM json_each(?))
         AND NOT (k.status = 'active' AND k.repo IN (?, '')
           AND k.version = (SELECT max(m.version) FROM knowledge m WHERE m.project_id = k.project_id AND m.repo = k.repo AND m.key = k.key))`,
    ).all(JSON.stringify(ids), repo) as { id: number }[]).map((r) => r.id));
    return ids.filter((id) => !ignored.has(id));
  };

  const codes = extractFeatureCodes(prompt.toUpperCase(), CONFIG);
  const tickets = [...new Set(prompt.match(TICKET) ?? [])];
  for (const code of codes) {
    const ids = referencing("feature", code, null); // a code the hub knows nothing about is no identifier
    const hitsBefore = hits.length;
    for (const id of ids) noteIds.add(id);
    for (const r of db.query(`SELECT * FROM features WHERE repo_state_key ${IN_JSON} AND code = ? ORDER BY id`).all(rsks, code) as Row[]) {
      const state = byRsk.get(r.repo_state_key)!;
      const files = parseJson(r.files_json) as string[];
      const source = codeSource(state, { file: files[0] ?? "" });
      hits.push({
        item: {
          key: keyOf("feature", source), kind: "feature", title: r.name ? `${r.code} ${r.name}` : r.code,
          snippet: `${r.code}: ${files.length} file`, source,
        },
        repo: state.repo, sid: state.submission_id,
      });
    }
    if (ids.length || hits.length > hitsBefore) named = true;
  }
  for (const t of tickets) {
    const ids = referencing("ticket", t, null);
    for (const id of ids) noteIds.add(id);
    if (ids.length) named = true;
  }

  const names = tokensOf(prompt);
  for (const token of names.filter((t) => t.includes("/") || FILE_EXTENSION.test(t))) {
    const before = noteIds.size;
    for (const id of referencing("file", token, "/")) noteIds.add(id);
    const files = db.query(
      `SELECT * FROM files WHERE repo_state_key ${IN_JSON}
         AND (path = ?2 OR (length(path) > length(?2) + 1 AND substr(path, -(length(?2) + 1)) = '/' || ?2)) ORDER BY id`,
    ).all(rsks, token) as Row[];
    // A bare name shared by several files of one repo says nothing about which; only a full path is that precise.
    const perRepo = new Map<string, number>();
    for (const f of files) perRepo.set(f.repo_state_key, (perRepo.get(f.repo_state_key) ?? 0) + 1);
    for (const f of files) {
      if (f.path !== token && perRepo.get(f.repo_state_key)! > 1) continue;
      const state = byRsk.get(f.repo_state_key)!;
      const source = codeSource(state, { file: f.path });
      hits.push({
        item: { key: keyOf("file", source), kind: "file", title: f.path, snippet: f.path, source },
        repo: state.repo, sid: state.submission_id,
      });
      named = true;
    }
    if (noteIds.size > before) named = true;
  }

  const symbolNames = names.filter((t) => IDENTIFIER.test(t));
  if (symbolNames.length) {
    const rows = db.query(`SELECT * FROM symbols WHERE repo_state_key ${IN_JSON} AND name ${IN_JSON} ORDER BY id`)
      .all(rsks, JSON.stringify(symbolNames)) as Row[];
    const owners = new Map<string, number>();
    for (const r of rows) owners.set(r.name, (owners.get(r.name) ?? 0) + 1);
    for (const r of rows) {
      if (owners.get(r.name) !== 1) continue; // a name shared by several symbols is not a clear match
      const state = byRsk.get(r.repo_state_key)!;
      const source = codeSource(state, r);
      const title = r.container ? `${r.container}.${r.name}` : r.name;
      hits.push({
        item: { key: keyOf("symbol", source), kind: "symbol", title, snippet: r.signature ?? title, source },
        repo: state.repo, sid: state.submission_id,
      });
      named = true;
      for (const id of notesReferencing(db, p, null, "symbol", r.name, null)) noteIds.add(id);
      if (r.container) for (const id of notesReferencing(db, p, null, "symbol", title, null)) noteIds.add(id);
    }
  }

  if (!named) return null;
  return [...knowledge([...noteIds]), ...notesByIds(db, p, [...noteIds]).map((r) => noteItem(r, view)), ...hits];
}

const quote = (w: string) => `"${w.replaceAll('"', '""')}"`;
/** Most extra spellings of one word searched in the full-text index (see `dVariants`). */
const MAX_D_VARIANTS = 4;
/**
 * The FTS tokenizer folds diacritics but keeps `đ` apart from `d`, while people type Vietnamese
 * with and without it. `word` is already folded (every `đ` is `d`): returns it plus the spelling with
 * every `d` as `đ` and the ones with a single `d` as `đ`, at most `MAX_D_VARIANTS` extra.
 */
function dVariants(word: string): string[] {
  const spots = [...word].flatMap((c, i) => (c === "d" ? [i] : []));
  if (!spots.length) return [word];
  const swap = (at: number[]) => [...word].map((c, i) => (at.includes(i) ? "đ" : c)).join("");
  const variants = [swap(spots), ...spots.map((i) => swap([i]))];
  return [word, ...new Set(variants)].slice(0, MAX_D_VARIANTS + 1);
}
const wordSet = (s: string) => new Set(fold(s).split(/[^a-z0-9]+/).filter(Boolean));

/** Matches by meaningful words: an item must contain at least two different ones. */
function byWords(
  db: Database, p: Project, prompt: string, repo: string, states: RepoState[],
  view: (r: Row) => NoteView, knowledge: (ids: number[]) => Found[],
): Found[] {
  const words = [...wordSet(prompt)].filter((w) => w.length >= 3 && !STOP_WORDS.has(w)).slice(0, MAX_WORDS);
  if (words.length < 2) return [];
  const terms = new Set(words.flatMap(dVariants));
  const rows = db.query(
    `SELECT c.submission_id AS sid, c.file AS file, c.heading AS heading, c.line AS line, c.origin AS origin, c.text AS text,
       s.repo AS repo, s.branch AS branch, s."commit" AS "commit"
     FROM chunks_fts JOIN chunks c ON c.id = chunks_fts.rowid JOIN submissions s ON s.id = c.submission_id
     WHERE chunks_fts MATCH ? AND c.project_id = ? AND c.origin IN ('note', 'document', 'repo-doc', 'knowledge')
       AND (c.origin != 'repo-doc' OR c.submission_id ${IN_JSON})
       AND (c.origin != 'knowledge' OR c.submission_id IN (
         SELECT k.submission_id FROM knowledge k WHERE k.project_id = c.project_id AND k.status = 'active' AND k.repo IN (?, '')))
     ORDER BY bm25(chunks_fts) LIMIT ?`,
  ).all([...terms].map(quote).join(" OR "), p.id, JSON.stringify(states.map((s) => s.submission_id)), repo, CANDIDATES) as Row[];

  const matching = rows.filter((r) => {
    const have = wordSet(`${r.heading ?? ""} ${r.text ?? ""}`);
    return words.filter((w) => have.has(w)).length >= 2;
  });
  const noteRows = new Map(notesByIds(db, p, matching.filter((r) => r.origin === "note").map((r) => r.sid)).map((r) => [r.id as number, r]));
  const items = new Map(knowledge(matching.filter((r) => r.origin === "knowledge").map((r) => r.sid)).map((f) => [f.sid, f]));
  const out: Found[] = [];
  for (const r of matching) {
    if (r.origin === "knowledge") {
      const found = items.get(r.sid);
      if (found) out.push(found);
      continue;
    }
    if (r.origin === "note") {
      const note = noteRows.get(r.sid);
      if (note) {
        out.push(noteItem(note, view));
        continue;
      }
    }
    const kind: SearchKind = r.origin === "note" ? "note" : "doc";
    const source: Source = {
      submission_id: r.sid, repo: r.repo || undefined, branch: r.branch || undefined, commit: r.commit || undefined,
      file: r.file, line: r.line ?? undefined, kind,
    };
    out.push({
      item: { key: keyOf(kind, source), kind, title: r.heading ? `${r.file} › ${r.heading}` : r.file, snippet: snippetOf(r.text ?? ""), source },
      repo: r.repo || undefined, sid: r.sid,
    });
  }
  return out;
}
