import type { Database } from "bun:sqlite";
import { HttpError, requireRole, type AuthUser } from "./auth";
import { findProject } from "./queries/common";
import { DEFAULT_FEATURE_REGEX } from "../engine/config.ts";

export type RepoConfig = {
  project: string;
  repo: string;
  origin: string;
  conventions: "his-server" | "generic";
  default_branch: string;
  exclude: string[];
  feature_regex: string;
};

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

const toConfig = (r: RepoRow): RepoConfig => ({
  project: r.slug, repo: r.name, origin: r.origin, conventions: r.conventions as RepoConfig["conventions"],
  default_branch: r.default_branch, exclude: JSON.parse(r.exclude_json), feature_regex: r.feature_regex,
});

const SELECT = `SELECT r.*, p.slug AS slug FROM repos r JOIN projects p ON p.id = r.project_id`;

const CONVENTIONS = ["his-server", "generic"];

/** Refuses a config the engine would later misread; nothing is written on failure. */
function validate(cfg: RepoConfig): void {
  for (const name of ["project", "repo", "origin", "default_branch"] as const) {
    if (typeof cfg[name] !== "string" || cfg[name] === "") throw new HttpError(422, `missing_field:${name}`);
  }
  if (!CONVENTIONS.includes(cfg.conventions)) throw new HttpError(422, "invalid_field:conventions");
  if (!Array.isArray(cfg.exclude) || cfg.exclude.some((x) => typeof x !== "string")) throw new HttpError(422, "invalid_field:exclude");
}

/** Records a repo under its normalised origin; re-enrolling in the same project updates the config. */
export function enrollRepo(db: Database, user: AuthUser, cfg: RepoConfig): { id: number; created: boolean } {
  requireRole(user, "dev", "admin");
  validate(cfg);
  const origin = normalizeOrigin(cfg.origin);
  const values = [cfg.conventions, cfg.default_branch, JSON.stringify(cfg.exclude), cfg.feature_regex || DEFAULT_FEATURE_REGEX] as const;
  // One transaction: a refused enrolment must not leave a freshly created project behind.
  return db.transaction(() => {
    let project = findProject(db, cfg.project);
    const existing = db.query("SELECT id, project_id, name FROM repos WHERE origin = ?").get(origin) as
      { id: number; project_id: number; name: string } | null;
    if (existing && existing.project_id !== project?.id) throw new HttpError(409, "origin_in_other_project");
    if (existing && existing.name !== cfg.repo) throw new HttpError(409, "repo_name_mismatch");
    if (!existing && project && db.query("SELECT 1 FROM repos WHERE project_id = ? AND name = ?").get(project.id, cfg.repo)) {
      throw new HttpError(409, "repo_name_taken");
    }
    if (!project) {
      if (user.role !== "admin") throw new HttpError(404, "project_not_found");
      db.query("INSERT INTO projects(slug, name, default_branch) VALUES (?, ?, ?)").run(cfg.project, cfg.project, cfg.default_branch);
      project = findProject(db, cfg.project)!;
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
  const row = db.query(`${SELECT} WHERE r.origin = ?`).get(normalizeOrigin(origin)) as RepoRow | null;
  return row ? toConfig(row) : null;
}

export function listRepos(db: Database, project?: string): RepoConfig[] {
  const rows = (project === undefined
    ? db.query(`${SELECT} ORDER BY r.id`).all()
    : db.query(`${SELECT} WHERE p.slug = ? ORDER BY r.id`).all(project)) as RepoRow[];
  return rows.map(toConfig);
}
