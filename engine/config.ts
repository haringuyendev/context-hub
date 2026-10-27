import { existsSync, readFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";

export type CtxhubConfig = {
  project: string;
  repo: string;
  conventions: "his-server";
  default_branch: string;
  feature_regex: string;
  exclude: string[];
  server_url?: string;
};

export const DEFAULT_FEATURE_REGEX = "(?<![A-Za-z0-9])([A-Z][A-Z0-9]{1,2})F([0-9]{5})(?![0-9])";

export const DEFAULT_EXCLUDE = [
  ".env*", "*.pem", "*.key", "appsettings.*.json", "Deploy/Data/**",
  "bin/**", "obj/**", ".gitnexus/**", ".git/**", "node_modules/**",
];

/** Reads `ctxhub.json` in repoRoot and layers it over the his-server defaults. */
export function loadConfig(repoRoot: string): CtxhubConfig {
  const name = basename(resolve(repoRoot));
  const defaults: CtxhubConfig = {
    project: name,
    repo: name,
    conventions: "his-server",
    default_branch: "main",
    feature_regex: DEFAULT_FEATURE_REGEX,
    exclude: [...DEFAULT_EXCLUDE],
  };
  const file = join(repoRoot, "ctxhub.json");
  if (!existsSync(file)) return defaults;

  let raw: unknown;
  try {
    raw = JSON.parse(readFileSync(file, "utf8"));
  } catch (e) {
    throw new Error(`ctxhub.json: invalid JSON (${(e as Error).message})`);
  }
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) {
    throw new Error("ctxhub.json: expected a JSON object");
  }
  const user = raw as Record<string, unknown>;
  const str = (k: string): string | undefined => {
    const v = user[k];
    if (v === undefined) return undefined;
    if (typeof v !== "string" || v === "") throw new Error(`ctxhub.json: "${k}" must be a non-empty string`);
    return v;
  };

  const cfg: CtxhubConfig = { ...defaults };
  cfg.project = str("project") ?? cfg.project;
  cfg.repo = str("repo") ?? cfg.repo;
  cfg.default_branch = str("default_branch") ?? cfg.default_branch;
  cfg.feature_regex = str("feature_regex") ?? cfg.feature_regex;
  cfg.server_url = str("server_url");
  if (user.conventions !== undefined && user.conventions !== "his-server") {
    throw new Error(`ctxhub.json: unsupported conventions "${String(user.conventions)}"`);
  }
  if (user.exclude !== undefined) {
    if (!Array.isArray(user.exclude) || !user.exclude.every((x) => typeof x === "string")) {
      throw new Error(`ctxhub.json: "exclude" must be an array of strings`);
    }
    cfg.exclude = user.exclude as string[];
  }
  return cfg;
}
