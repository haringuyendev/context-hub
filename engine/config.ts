import { existsSync, readFileSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { workdirOf } from "./cache.ts";

export type Conventions = "his-server" | "generic" | "folder";

export type CtxhubConfig = {
  project: string;
  repo: string;
  conventions: Conventions;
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

export const GENERIC_EXCLUDE = [...DEFAULT_EXCLUDE, "dist/**", "build/**", ".next/**", "coverage/**"];

/** A folder has no .gitignore to lean on, so this list is its only filter; `.ctxhub/` is the plugin's own workdir. */
export const FOLDER_EXCLUDE = [...GENERIC_EXCLUDE, ".ctxhub/**"];

export const defaultExclude = (conventions: Conventions): string[] =>
  [...(conventions === "folder" ? FOLDER_EXCLUDE : conventions === "generic" ? GENERIC_EXCLUDE : DEFAULT_EXCLUDE)];

const STRING_FIELDS = ["project", "repo", "default_branch", "feature_regex", "server_url"] as const;

/**
 * Fields of one config file. `ctxhub.json` (strict) throws on any problem; `<workdir>/repo.json`
 * is a cache, so it is lenient: unreadable or malformed content is ignored.
 */
function readFields(file: string, label: string, strict: boolean): Partial<CtxhubConfig> {
  if (!existsSync(file)) return {};
  const bad = (msg: string): Partial<CtxhubConfig> => {
    if (strict) throw new Error(`${label}: ${msg}`);
    return {};
  };

  let raw: unknown;
  try {
    raw = JSON.parse(readFileSync(file, "utf8"));
  } catch (e) {
    return bad(`invalid JSON (${(e as Error).message})`);
  }
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return bad("expected a JSON object");

  const user = raw as Record<string, unknown>;
  const out: Partial<CtxhubConfig> = {};
  for (const k of STRING_FIELDS) {
    const v = user[k];
    if (v === undefined) continue;
    if (typeof v !== "string" || v === "") {
      if (strict) throw new Error(`${label}: "${k}" must be a non-empty string`);
      continue;
    }
    out[k] = v;
  }
  if (user.conventions !== undefined) {
    if (user.conventions === "his-server" || user.conventions === "generic" || user.conventions === "folder") out.conventions = user.conventions;
    else if (strict) throw new Error(`${label}: unsupported conventions "${String(user.conventions)}"`);
  }
  if (user.exclude !== undefined) {
    if (Array.isArray(user.exclude) && user.exclude.every((x) => typeof x === "string")) {
      out.exclude = user.exclude as string[];
    } else if (strict) {
      throw new Error(`${label}: "exclude" must be an array of strings`);
    }
  }
  return out;
}

/**
 * The repo name `ctxhub.json` or the hub's cached `repo.json` gives, if either does. That is the name the
 * hub enrolled, so it wins over the one git derives (origin's last segment or folder basename).
 */
export function configuredRepoName(repoRoot: string): string | undefined {
  return readFields(join(repoRoot, "ctxhub.json"), "ctxhub.json", true).repo
    ?? readFields(join(workdirOf(repoRoot), "repo.json"), "repo.json", false).repo;
}

/**
 * Layers `ctxhub.json` in repoRoot over `<workdir>/repo.json` over the defaults.
 * Without either file the conventions are `his-server`.
 */
export function loadConfig(repoRoot: string): CtxhubConfig {
  const name = basename(resolve(repoRoot));
  const user = readFields(join(repoRoot, "ctxhub.json"), "ctxhub.json", true);
  const cached = readFields(join(workdirOf(repoRoot), "repo.json"), "repo.json", false);
  const pick = <K extends keyof CtxhubConfig>(k: K): CtxhubConfig[K] | undefined => user[k] ?? cached[k];

  const conventions = pick("conventions") ?? "his-server";
  return {
    project: pick("project") ?? name,
    repo: pick("repo") ?? name,
    conventions,
    default_branch: pick("default_branch") ?? "main",
    feature_regex: pick("feature_regex") ?? DEFAULT_FEATURE_REGEX,
    exclude: pick("exclude") ? [...pick("exclude")!] : defaultExclude(conventions),
    ...(pick("server_url") ? { server_url: pick("server_url") } : {}),
  };
}
