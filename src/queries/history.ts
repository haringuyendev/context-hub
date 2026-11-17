import type { Database } from "bun:sqlite";
import { extractFeatureCodes } from "../../engine/features.ts";
import { HttpError } from "../auth.ts";
import { CONFIG, empty, findProject, opt, type Empty, type Row, type Source } from "./common.ts";

export type RepoSummary = {
  repo: string; branch: string; commit: string; submission_id: number;
  submitted_at: string; submitter?: string; divergent: boolean; warnings: number; source: Source;
};

/** Every project with the current submission of each repo-branch. */
export function listProjects(db: Database): { slug: string; name: string; repos: RepoSummary[] }[] {
  const projects = db.query("SELECT id, slug, name FROM projects ORDER BY slug").all() as Row[];
  const repos = db.query(
    `SELECT rs.repo, rs.branch, rs."commit" AS "commit", rs.submission_id, s.created_at, s.divergent, s.meta_json, u.name AS submitter
     FROM repo_state rs JOIN submissions s ON s.id = rs.submission_id LEFT JOIN users u ON u.id = s.submitter_id
     WHERE rs.project_id = ? ORDER BY rs.repo, rs.branch`,
  );
  return projects.map((p) => ({
    slug: p.slug, name: p.name,
    repos: (repos.all(p.id) as Row[]).map((r) => ({
      repo: r.repo, branch: r.branch, commit: r.commit, submission_id: r.submission_id, submitted_at: r.created_at,
      submitter: opt(r.submitter), divergent: r.divergent === 1, warnings: JSON.parse(r.meta_json ?? "{}").warnings ?? 0,
      source: { submission_id: r.submission_id, repo: r.repo, branch: r.branch, commit: r.commit, file: "summary.md", line: 1, kind: "note" },
    })),
  }));
}

export type TimelineFilter = { author?: string; feature?: string; since?: string };
export type TimelineSubmission = {
  id: number; kind: string; repo: string; branch: string; commit: string; submitter?: string; submitted_at: string;
  summary: string; features: string[]; source: Source;
};
export type TimelineCommit = {
  hash: string; date: string; author: string; message: string; features: string[]; jira: string[]; files: string[];
  repo: string; branch: string; source: Source;
};

/**
 * Submissions (newest first) and git commits of a project. `author` is the hub user name
 * (exact) for submissions and a case-insensitive substring of the git author for commits.
 * `since` is any date `Date` parses; an unparseable one is a 422 `invalid_since`.
 */
export function timeline(
  db: Database, project: string, filter: TimelineFilter,
): { submissions: TimelineSubmission[]; commits: TimelineCommit[] } | Empty {
  const p = findProject(db, project);
  if (!p) return empty("project_not_found");
  const code = filter.feature?.toUpperCase() ?? null;
  const since = sinceMs(filter.since);
  const rows = db.query(
    `SELECT s.id, s.kind, s.repo, s.branch, s."commit" AS "commit", s.created_at, s.summary, s.meta_json, u.name AS submitter,
       (SELECT c.id FROM chunks c WHERE c.submission_id = s.id AND c.origin != 'repo-doc' ORDER BY c.id LIMIT 1) AS chunk_id,
       (SELECT k.key FROM knowledge k WHERE k.submission_id = s.id) AS knowledge_key,
       (SELECT k.title FROM knowledge k WHERE k.submission_id = s.id) AS knowledge_title
     FROM submissions s LEFT JOIN users u ON u.id = s.submitter_id
     WHERE s.project_id = ?1 AND (?2 IS NULL OR u.name = ?2) AND (?3 IS NULL OR datetime(s.created_at) >= datetime(?3))
       AND (?4 IS NULL OR instr(upper(coalesce(s.summary, '')), ?4) > 0 OR EXISTS (
         SELECT 1 FROM chunks c WHERE c.submission_id = s.id
           AND (instr(upper(c.text), ?4) > 0 OR EXISTS (SELECT 1 FROM json_each(c.features_json) WHERE value = ?4))))
     ORDER BY s.created_at DESC, s.id DESC`,
  ).all(p.id, filter.author ?? null, since === null ? null : new Date(since).toISOString(), code) as Row[];
  const chunk = db.query("SELECT file, line, text FROM chunks WHERE id = ?");
  const submissions = rows.map((s): TimelineSubmission => {
    const c = s.chunk_id === null ? null : (chunk.get(s.chunk_id) as Row);
    if (s.kind === "knowledge") return knowledgeSubmission(s);
    const summary: string = s.summary ?? c?.text ?? "";
    const file = s.kind === "code-index" ? "summary.md" : c?.file ?? JSON.parse(s.meta_json ?? "{}").filename ?? "";
    return {
      id: s.id, kind: s.kind, repo: s.repo, branch: s.branch, commit: s.commit, submitter: opt(s.submitter), submitted_at: s.created_at,
      summary, features: extractFeatureCodes(summary, CONFIG),
      source: {
        submission_id: s.id, repo: s.repo || undefined, branch: s.branch || undefined, commit: s.commit || undefined,
        file, line: s.kind === "code-index" ? 1 : opt(c?.line), kind: s.kind === "document" ? "doc" : "note",
      },
    };
  });
  const result = { submissions, commits: commitsOf(db, p.id, filter.author, code, since) };
  return submissions.length || result.commits.length ? result : empty("no_match");
}

/** A knowledge version in the timeline: its title, and a source `getSource` opens as the item (the older versions share the key). */
function knowledgeSubmission(s: Row): TimelineSubmission {
  return {
    id: s.id, kind: s.kind, repo: s.repo, branch: s.branch, commit: s.commit, submitter: opt(s.submitter), submitted_at: s.created_at,
    summary: s.knowledge_title ?? "", features: [],
    source: { submission_id: s.id, repo: s.repo || undefined, file: s.knowledge_key ?? "", kind: "knowledge" },
  };
}

/** Commits of every repo-branch of the project, newest first, one per hash. */
function commitsOf(
  db: Database, projectId: number, rawAuthor: string | undefined, code: string | null, since: number | null,
): TimelineCommit[] {
  const rows = db.query(
    `SELECT c.*, rs.repo, rs.branch, rs.submission_id, rs."commit" AS state_commit
     FROM commits c JOIN repo_state rs ON c.repo_state_key = rs.project_id || '|' || rs.repo || '|' || rs.branch
     WHERE rs.project_id = ? ORDER BY c.date DESC, c.id`,
  ).all(projectId) as Row[];
  const author = rawAuthor?.toLowerCase();
  const seen = new Set<string>();
  const out: TimelineCommit[] = [];
  for (const r of rows) {
    const features: string[] = JSON.parse(r.features_json);
    if (seen.has(r.hash)) continue;
    if (author && !String(r.author ?? "").toLowerCase().includes(author)) continue;
    if (code && !features.includes(code)) continue;
    if (since !== null && !(Date.parse(r.date) >= since)) continue;
    seen.add(r.hash);
    out.push({
      hash: r.hash, date: r.date, author: r.author, message: r.message, features, jira: JSON.parse(r.jira_json),
      files: JSON.parse(r.files_json), repo: r.repo, branch: r.branch,
      source: { submission_id: r.submission_id, repo: r.repo, branch: r.branch, commit: r.state_commit, file: r.hash, kind: "commit" },
    });
  }
  return out;
}

/** `since` as epoch ms: commit dates carry timezone offsets, so instants are compared, not strings. */
function sinceMs(since: string | undefined): number | null {
  if (since === undefined) return null;
  const ms = Date.parse(since);
  if (Number.isNaN(ms)) throw new HttpError(422, "invalid_since");
  return ms;
}

/** Records one MCP tool call for usage stats. */
export function logTool(db: Database, userId: number, tool: string, args: unknown, count: number): void {
  db.query("INSERT INTO tool_log(user_id, tool, args_json, result_count) VALUES (?, ?, ?, ?)").run(userId, tool, JSON.stringify(args), count);
}
