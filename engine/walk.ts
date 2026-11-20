import { Glob } from "bun";
import { readdir } from "node:fs/promises";
import { join } from "node:path";
import type { CtxhubConfig } from "./config.ts";

const EXTENSIONS = [".cs", ".sql", ".md", ".repx", ".ts", ".tsx"];

const TS_BUILD_DIRS = new Set(["node_modules", "dist", ".next"]);

/** Declaration files and TypeScript under dependency or build-output folders are never source. */
function isTypeScriptNoise(rel: string): boolean {
  if (!/\.tsx?$/.test(rel)) return false;
  return rel.endsWith(".d.ts") || rel.split("/").slice(0, -1).some((dir) => TS_BUILD_DIRS.has(dir));
}

/**
 * Exclude patterns are gitignore-like: a pattern with no "/" matches the file
 * name at any depth; a pattern with "/" matches the repo-relative path, and
 * also under any parent directory.
 */
export function compileExclude(patterns: string[]): (rel: string) => boolean {
  const matchers = patterns.map((p) => {
    if (!p.includes("/")) {
      const g = new Glob(p);
      return (rel: string) => g.match(rel.slice(rel.lastIndexOf("/") + 1));
    }
    const a = new Glob(p);
    const b = new Glob(`**/${p}`);
    return (rel: string) => a.match(rel) || b.match(rel);
  });
  return (rel) => matchers.some((m) => m(rel));
}

/** Repo-relative posix paths of indexable files (every file with `allExtensions`), sorted ascending. */
export async function walk(
  repoRoot: string,
  cfg: CtxhubConfig,
  opts: { allExtensions?: boolean } = {},
): Promise<string[]> {
  const excluded = compileExclude(cfg.exclude);
  const out: string[] = [];

  async function visit(rel: string): Promise<void> {
    const entries = await readdir(join(repoRoot, rel), { withFileTypes: true });
    for (const e of entries) {
      const childRel = rel === "" ? e.name : `${rel}/${e.name}`;
      if (e.isDirectory()) {
        // a directory is pruned when a file directly inside it would be excluded (e.g. "bin/**")
        if (excluded(childRel) || excluded(`${childRel}/x`)) continue;
        await visit(childRel);
      } else if (e.isFile()) {
        if (!opts.allExtensions) {
          if (!EXTENSIONS.some((x) => e.name.endsWith(x))) continue;
          if (isTypeScriptNoise(childRel)) continue;
        }
        if (excluded(childRel)) continue;
        out.push(childRel);
      }
    }
  }

  await visit("");
  return out.sort();
}
