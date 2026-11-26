/**
 * REST routes the plugin's hooks call (hooks speak HTTP only): repo lookup and enrolment, repo
 * state, file history, prompt recall and work notes. Registered by `createApp` after the auth
 * middleware, so every handler can rely on `c.get("user")`. Errors are `{ error, reason }`.
 */
import type { Database } from "bun:sqlite";
import { Hono, type Context } from "hono";
import { bodyLimit } from "hono/body-limit";
import type { ContentfulStatusCode } from "hono/utils/http-status";
import { HttpError, requireRole, type AuthUser } from "./auth.ts";
import { FIELDS, FORMAT_VERSION } from "./format.ts";
import { ingestWorkNote, type WorkNoteInput } from "./notes.ts";
import { fileHistory, isEmpty, recall, repoState } from "./queries.ts";
import { findProject } from "./queries/common.ts";
import { ERROR_LINE_MAX, HINT_NAME_MAX, hintForError, hintForFile, hintForName } from "./hint.ts";
import { latestHandoff, ownHandoff, renderHandoff } from "./handoff.ts";
import { ingestStandaloneDiscovery } from "./ingest-fast-search.ts";
import { getSession, ingestRecords, type RecordsBody } from "./sessions.ts";
import { recordUsage } from "./usage.ts";
import { enrollRepo, findRepoByOrigin, findRepoByPath, type RepoConfig } from "./repos.ts";

export type ApiEnv = { Variables: { user: AuthUser } };

/** Body limit of the JSON write/recall routes. */
export const API_JSON_MAX_BYTES = 256 * 1024;

/** The packet text a caller may ask for: at most the default, at least enough for the closing `more` line and a record. */
const HANDOFF_DEFAULT_BYTES = 4096;
const HANDOFF_MIN_BYTES = 256;
const tooLarge = (c: Context) => c.json({ error: 413, reason: "too_large" }, 413 as ContentfulStatusCode);
const limited = bodyLimit({ maxSize: API_JSON_MAX_BYTES, onError: tooLarge });
/** A batch of 200 session records may be larger than the other JSON bodies. */
export const SESSION_RECORDS_MAX_BYTES = 4 * 1024 * 1024;
const limitedRecords = bodyLimit({ maxSize: SESSION_RECORDS_MAX_BYTES, onError: tooLarge });
export const DISCOVERY_MAX_BYTES = 16 * 1024 * 1024;
const limitedDiscovery = bodyLimit({ maxSize: DISCOVERY_MAX_BYTES, onError: tooLarge });

async function jsonBody(c: Context): Promise<Record<string, unknown>> {
  const body = await c.req.json().catch(() => {
    throw new HttpError(422, "invalid_json");
  });
  if (body === null || typeof body !== "object" || Array.isArray(body)) throw new HttpError(422, "invalid_json");
  return body as Record<string, unknown>;
}

/** A required string field of the body or the query. */
const USAGE_TOOLS: readonly string[] = ["hub_exec", "hub_batch", "hub_index", "hub_fetch", "hub_find_output", "hub_resume", "hub_stats", "hub_doctor", "hub_purge", "hook_deny", "hook_replace", "hub_run"]; // hub_run is gone, but plugins <=0.3.0 still report it; accepted for one more release

function text(source: Record<string, unknown>, name: string): string {
  const v = source[name];
  if (typeof v !== "string" || v === "") throw new HttpError(422, `missing_field:${name}`);
  return v;
}

/** An optional string field; absent or not a string reads as empty and the data layer decides if that is allowed. */
const optionalText = (source: Record<string, unknown>, name: string): string => (typeof source[name] === "string" ? (source[name] as string) : "");

const query = (c: Context, name: string) => text(c.req.query(), name);

/** A query result that may be `Empty` becomes a value or a 404 carrying the reason. */
function orNotFound<T>(result: T | { items: []; reason: string }): T {
  if (isEmpty(result)) throw new HttpError(404, result.reason);
  return result as T;
}

export function registerApiRoutes(app: Hono<ApiEnv>, db: Database, dataDir: string): void {
  const devOnly = (c: Context<ApiEnv>, next: () => Promise<void>) => {
    requireRole(c.get("user"), "dev", "admin");
    return next();
  };

  app.get("/api/format", (c) => c.json({ format_version: FORMAT_VERSION, kinds: Object.keys(FIELDS) }));

  app.get("/api/repo", (c) => {
    const { origin, path } = c.req.query();
    if (!origin && !path) throw new HttpError(422, "missing_field:origin");
    if (origin && path) throw new HttpError(422, "invalid_field:path");
    const repo = origin ? findRepoByOrigin(db, origin) : findRepoByPath(db, path!);
    if (!repo) throw new HttpError(404, "repo_not_found");
    return c.json(repo);
  });

  app.post("/api/repos", devOnly, limited, async (c) => {
    const body = await jsonBody(c);
    const cfg: RepoConfig = {
      project: text(body, "project"), repo: text(body, "repo"), origin: optionalText(body, "origin"),
      conventions: text(body, "conventions") as RepoConfig["conventions"], default_branch: text(body, "default_branch"),
      exclude: (body.exclude ?? []) as string[], // the data layer rejects anything but an array of strings
      feature_regex: typeof body.feature_regex === "string" ? body.feature_regex : "",
    };
    const localPath = optionalText(body, "local_path");
    if (localPath !== "") cfg.local_path = localPath;
    return c.json(enrollRepo(db, c.get("user"), cfg, { move: body.move === true }));
  });

  app.get("/api/state", (c) => {
    const project = query(c, "project");
    const repo = query(c, "repo");
    const branch = c.req.query("branch") || findProject(db, project)?.default_branch || "";
    return c.json(orNotFound(repoState(db, project, repo, branch)));
  });

  app.get("/api/file", (c) => c.json(orNotFound(fileHistory(db, query(c, "project"), query(c, "repo"), query(c, "path")))));

  app.get("/api/hint", (c) => {
    const kind = query(c, "kind");
    if (kind !== "name" && kind !== "file" && kind !== "error") throw new HttpError(422, "invalid_field:kind");
    const project = query(c, "project");
    const repo = query(c, "repo");
    const user = c.get("user");
    let found: object | null;
    if (kind === "file") {
      const file = query(c, "path");
      if (file.length > 500) throw new HttpError(422, "invalid_field:path");
      found = hintForFile(db, user, { project, repo, file });
    } else if (kind === "error") {
      const error_line = query(c, "error_line");
      if (error_line.length > ERROR_LINE_MAX) throw new HttpError(422, "invalid_field:error_line");
      found = hintForError(db, user, { project, repo, error_line });
    } else {
      const name = query(c, "q");
      if (name.length > HINT_NAME_MAX) throw new HttpError(422, "invalid_field:q");
      found = hintForName(db, user, { project, repo, name });
    }
    if (!found) throw new HttpError(404, "no_match");
    return c.json(found);
  });

  app.post("/api/recall", limited, async (c) => {
    const body = await jsonBody(c);
    const exclude = Array.isArray(body.exclude) ? body.exclude.filter((x): x is string => typeof x === "string") : [];
    const items = recall(db, { project: text(body, "project"), repo: text(body, "repo"), prompt: text(body, "prompt"), exclude });
    return c.json({ items });
  });

  /** Size-only measures of the local sandbox tools; reads tool, served, source and nothing else. */
  app.post("/api/usage", limited, async (c) => {
    const body = await jsonBody(c);
    const { tool, served, source } = body;
    if (typeof tool !== "string" || !USAGE_TOOLS.includes(tool)) throw new HttpError(400, "invalid_field:tool");
    if (!Number.isInteger(served) || (served as number) < 0) throw new HttpError(400, "invalid_field:served");
    if (!Number.isInteger(source) || (source as number) < 0) throw new HttpError(400, "invalid_field:source");
    recordUsage(db, { user: c.get("user").id, tool, served: served as number, source: source as number });
    return c.json({ ok: true });
  });

  app.post("/api/note", devOnly, limited, async (c) => {
    const body = await jsonBody(c);
    return c.json(ingestWorkNote(db, dataDir, c.get("user"), body as unknown as WorkNoteInput));
  });

  app.post("/api/submit-discovery", devOnly, limitedDiscovery, async (c) => {
    const body = await jsonBody(c);
    const graph = body.graph ?? body.discovery_graph;
    if (graph === undefined) throw new HttpError(422, "missing_field:graph");
    const ancestors = Array.isArray(body.ancestors) ? (body.ancestors as string[]) : undefined;
    if (body.ancestors !== undefined && !Array.isArray(body.ancestors)) throw new HttpError(422, "invalid_field:ancestors");
    return c.json(
      ingestStandaloneDiscovery(db, c.get("user"), {
        project: text(body, "project"),
        repo: text(body, "repo"),
        branch: optionalText(body, "branch") || undefined,
        commit: optionalText(body, "commit") || undefined,
        ancestors,
        graph,
      }),
    );
  });

  app.post("/api/session/records", devOnly, limitedRecords, async (c) => {
    const body = await jsonBody(c);
    return c.json(ingestRecords(db, c.get("user"), body as unknown as RecordsBody));
  });

  app.get("/api/handoff", devOnly, (c) => {
    const base = { project: query(c, "project"), repo: query(c, "repo"), branch: query(c, "branch"), head: c.req.query("head") || undefined };
    const agentSession = c.req.query("agent_session") || undefined;
    const agent = c.req.query("agent") || undefined;
    const asked = Number(c.req.query("max_bytes") ?? HANDOFF_DEFAULT_BYTES);
    const maxBytes = Number.isInteger(asked) ? Math.min(HANDOFF_DEFAULT_BYTES, Math.max(HANDOFF_MIN_BYTES, asked)) : HANDOFF_DEFAULT_BYTES;
    const found = c.req.query("self") === "1"
      ? (agentSession ? ownHandoff(db, c.get("user"), { ...base, agentSession, agent }) : null)
      : latestHandoff(db, c.get("user"), { ...base, excludeAgentSession: agentSession, excludeAgent: agent });
    if (!found) throw new HttpError(404, "no_handoff");
    return c.json({ ...found, text: renderHandoff(found, maxBytes) });
  });

  app.get("/api/session/:id", devOnly, (c) => {
    const id = Number(c.req.param("id"));
    if (!Number.isInteger(id) || id < 1) throw new HttpError(422, "invalid_field:id");
    const from = Number(c.req.query("from") ?? 0);
    const found = getSession(db, c.get("user"), id, Number.isInteger(from) && from > 0 ? from : 0);
    if (!found) throw new HttpError(404, "session_not_found");
    return c.json(found);
  });
}
