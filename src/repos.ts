import type { Database } from "bun:sqlite";
import { isAbsolute, resolve } from "node:path";
import { HttpError, requireRole, type AuthUser } from "./auth";
import { findProject } from "./queries/common";
import { DEFAULT_FEATURE_REGEX } from "../engine/config.ts";

export type RepoConfig = {
  project: string;
  repo: string;
  /** Normalised git origin; empty for a repo identified by its path. */
  origin: string;
  /** Absolute real path on the machine that enrolled it; only for a repo without a remote. */
  local_path?: string;
  conventions: "his-server" | "generic" | "folder";
  default_branch: string;
  exclude: string[];
  feature_regex: string;
};

/** Every `RepoConfig` field `enrollRepo` reads; kept next to the type and checked against the validator by tests/data-format.test.ts. */
export const REPO_FIELD_NAMES = ["project", "repo", "origin", "local_path", "conventions", "default_branch", "exclude", "feature_regex"] as const;
/** Request fields beside the config: `move` is read by `POST /api/repos` and passed to `enrollRepo` as an option. */
export const REPO_OPTION_NAMES = ["move"] as const;

const stripTail = (path: string) => path.replace(/\/+$/, "").replace(/\.git$/, "").replace(/\/+$/, "");

/** `host[:port]/path` for any common git remote form; host lower-cased, path case kept. */
export function normalizeOrigin(url: string): string {
  const s = url.trim();
  // userinfo (a user, a password or a token) runs to the last @ before the path and is dropped
  const scheme = s.match(/^[a-z][a-z0-9+.-]*:\/\/(?:[^/]*@)?([^/@]+)(\/.*)?$/i);
  if (scheme) return scheme[1].toLowerCase() + stripTail(scheme[2] ?? "");
  const scp = s.match(/^(?:[^@/:]+@)?([^:/]+):(?!\/)(.+)$/);
  if (scp) return scp[1].toLowerCase() + "/" + stripTail(scp[2]);
  const slash = s.indexOf("/");
  return slash < 0 ? s.toLowerCase() : s.slice(0, slash).toLowerCase() + s.slice(slash);
}

type RepoRow = {
  id: number; project_id: number; slug: string; name: string; origin: string; conventions: string;
  default_branch: string; exclude_json: string; feature_regex: string;
};

// A path-identified repo keeps `local:<absolute path>` in the origin column; nothing outside this file sees that key.
const PATH_KEY = "local:";
const pathKey = (path: string) => PATH_KEY + resolve(path);

const toConfig = (r: RepoRow): RepoConfig => {
  const byPath = r.origin.startsWith(PATH_KEY);
  return {
    project: r.slug, repo: r.name, origin: byPath ? "" : r.origin, ...(byPath ? { local_path: r.origin.slice(PATH_KEY.length) } : {}),
    conventions: r.conventions as RepoConfig["conventions"],
    default_branch: r.default_branch, exclude: JSON.parse(r.exclude_json), feature_regex: r.feature_regex,
  };
};

/** A client origin that is, or normalises to, a path key could claim someone else's folder: refused. */
function clientOrigin(origin: string): string {
  const normalized = normalizeOrigin(origin);
  if (/^local:/i.test(origin.trim()) || normalized.startsWith(PATH_KEY)) throw new HttpError(422, "invalid_field:origin");
  return normalized;
}

const SELECT = `SELECT r.*, p.slug AS slug FROM repos r JOIN projects p ON p.id = r.project_id`;

const CONVENTIONS = ["his-server", "generic", "folder"];

/** Refuses a config the engine would later misread; nothing is written on failure. */
function validate(cfg: RepoConfig): void {
  for (const name of ["project", "repo", "default_branch"] as const) {
    if (typeof cfg[name] !== "string" || cfg[name] === "") throw new HttpError(422, `missing_field:${name}`);
  }
  const origin = typeof cfg.origin === "string" ? cfg.origin : "";
  const path = cfg.local_path;
  if (origin === "" && (path === undefined || path === "")) throw new HttpError(422, "missing_field:origin");
  if (origin !== "" && path !== undefined && path !== "") throw new HttpError(422, "invalid_field:local_path");
  if (origin === "" && (typeof path !== "string" || !isAbsolute(path))) throw new HttpError(422, "invalid_field:local_path");
  if (!CONVENTIONS.includes(cfg.conventions)) throw new HttpError(422, "invalid_field:conventions");
  if (cfg.conventions === "folder" && origin !== "") throw new HttpError(422, "invalid_field:conventions"); // a folder has no remote
  if (!Array.isArray(cfg.exclude) || cfg.exclude.some((x) => typeof x !== "string")) throw new HttpError(422, "invalid_field:exclude");
}

/**
 * Records a repo under its normalised origin, or under its path when it has no remote; re-enrolling in the same
 * project updates the config. `move` rebinds the repo of that name (project, name) to the identity given now, origin
 * or path in any direction; notes, index and state are keyed by (project, name) and stay with it. An identity another
 * repo holds is still refused (`origin_in_other_project`, `repo_name_mismatch`).
 */
export function enrollRepo(db: Database, user: AuthUser, cfg: RepoConfig, opts: { move?: boolean } = {}): { id: number; created: boolean } {
  requireRole(user, "dev", "admin");
  validate(cfg);
  const byPath = cfg.origin === "" || typeof cfg.origin !== "string";
  const origin = byPath ? pathKey(cfg.local_path!) : clientOrigin(cfg.origin);
  const values = [cfg.conventions, cfg.default_branch, JSON.stringify(cfg.exclude), cfg.feature_regex || DEFAULT_FEATURE_REGEX] as const;
  // One transaction: a refused enrolment must not leave a freshly created project behind.
  return db.transaction(() => {
    let project = findProject(db, cfg.project);
    const existing = db.query("SELECT id, project_id, name FROM repos WHERE origin = ?").get(origin) as
      { id: number; project_id: number; name: string } | null;
    if (existing && existing.project_id !== project?.id) throw new HttpError(409, "origin_in_other_project");
    if (existing && existing.name !== cfg.repo) throw new HttpError(409, "repo_name_mismatch");
    const sameName = !existing && project
      ? db.query("SELECT id, origin FROM repos WHERE project_id = ? AND name = ?").get(project.id, cfg.repo) as { id: number; origin: string } | null
      : null;
    if (sameName && !opts.move) throw new HttpError(409, "repo_name_taken");
    if (!project) {
      if (user.role !== "admin") throw new HttpError(404, "project_not_found");
      db.query("INSERT INTO projects(slug, name, default_branch) VALUES (?, ?, ?)").run(cfg.project, cfg.project, cfg.default_branch);
      project = findProject(db, cfg.project)!;
    }
    if (sameName) {
      db.query("UPDATE repos SET origin = ?, conventions = ?, default_branch = ?, exclude_json = ?, feature_regex = ? WHERE id = ?")
        .run(origin, ...values, sameName.id);
      return { id: sameName.id, created: false };
    }
    if (existing) {
      db.query("UPDATE repos SET conventions = ?, default_branch = ?, exclude_json = ?, feature_regex = ? WHERE id = ?")
        .run(...values, existing.id);
      return { id: existing.id, created: false };
    }
    const r = db.query(
      "INSERT INTO repos(project_id, name, origin, conventions, default_branch, exclude_json, feature_regex) VALUES (?, ?, ?, ?, ?, ?, ?)",
    ).run(project.id, cfg.repo, origin, ...values);
    return { id: Number(r.lastInsertRowid), created: true };
  })();
}

export function findRepoByOrigin(db: Database, origin: string): RepoConfig | null {
  const row = db.query(`${SELECT} WHERE r.origin = ?`).get(clientOrigin(origin)) as RepoRow | null;
  return row ? toConfig(row) : null;
}

/** The repo enrolled under this absolute path (a trailing slash is the same folder); null for a relative path. */
export function findRepoByPath(db: Database, path: string): RepoConfig | null {
  if (!isAbsolute(path)) return null;
  const row = db.query(`${SELECT} WHERE r.origin = ?`).get(pathKey(path)) as RepoRow | null;
  return row ? toConfig(row) : null;
}

export function listRepos(db: Database, project?: string): RepoConfig[] {
  const rows = (project === undefined
    ? db.query(`${SELECT} ORDER BY r.id`).all()
    : db.query(`${SELECT} WHERE p.slug = ? ORDER BY r.id`).all(project)) as RepoRow[];
  return rows.map(toConfig);
}
