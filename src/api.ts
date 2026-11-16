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
import { ingestWorkNote, type WorkNoteInput } from "./notes.ts";
import { fileHistory, isEmpty, recall, repoState } from "./queries.ts";
import { findProject } from "./queries/common.ts";
import { enrollRepo, findRepoByOrigin, type RepoConfig } from "./repos.ts";

export type ApiEnv = { Variables: { user: AuthUser } };

/** Body limit of the JSON write/recall routes. */
export const API_JSON_MAX_BYTES = 256 * 1024;

const tooLarge = (c: Context) => c.json({ error: 413, reason: "too_large" }, 413 as ContentfulStatusCode);
const limited = bodyLimit({ maxSize: API_JSON_MAX_BYTES, onError: tooLarge });

async function jsonBody(c: Context): Promise<Record<string, unknown>> {
  const body = await c.req.json().catch(() => {
    throw new HttpError(422, "invalid_json");
  });
  if (body === null || typeof body !== "object" || Array.isArray(body)) throw new HttpError(422, "invalid_json");
  return body as Record<string, unknown>;
}

/** A required string field of the body or the query. */
function text(source: Record<string, unknown>, name: string): string {
  const v = source[name];
  if (typeof v !== "string" || v === "") throw new HttpError(422, `missing_field:${name}`);
  return v;
}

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

  app.get("/api/repo", (c) => {
    const repo = findRepoByOrigin(db, query(c, "origin"));
    if (!repo) throw new HttpError(404, "repo_not_found");
    return c.json(repo);
  });

  app.post("/api/repos", devOnly, limited, async (c) => {
    const body = await jsonBody(c);
    const cfg: RepoConfig = {
      project: text(body, "project"), repo: text(body, "repo"), origin: text(body, "origin"),
      conventions: text(body, "conventions") as RepoConfig["conventions"], default_branch: text(body, "default_branch"),
      exclude: Array.isArray(body.exclude) ? body.exclude.filter((x): x is string => typeof x === "string") : [],
      feature_regex: typeof body.feature_regex === "string" ? body.feature_regex : "",
    };
    return c.json(enrollRepo(db, c.get("user"), cfg));
  });

  app.get("/api/state", (c) => {
    const project = query(c, "project");
    const repo = query(c, "repo");
    const branch = c.req.query("branch") || findProject(db, project)?.default_branch || "";
    return c.json(orNotFound(repoState(db, project, repo, branch)));
  });

  app.get("/api/file", (c) => c.json(orNotFound(fileHistory(db, query(c, "project"), query(c, "repo"), query(c, "path")))));

  app.post("/api/recall", limited, async (c) => {
    const body = await jsonBody(c);
    const exclude = Array.isArray(body.exclude) ? body.exclude.filter((x): x is string => typeof x === "string") : [];
    const items = recall(db, { project: text(body, "project"), repo: text(body, "repo"), prompt: text(body, "prompt"), exclude });
    return c.json({ items });
  });

  app.post("/api/note", devOnly, limited, async (c) => {
    const body = await jsonBody(c);
    return c.json(ingestWorkNote(db, dataDir, c.get("user"), body as unknown as WorkNoteInput));
  });
}
