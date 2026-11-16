import { readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import type { CtxhubConfig } from "./config.ts";
import { chunkMarkdown } from "./docs.ts";
import type { DocChunk } from "./types.ts";
import { compileExclude } from "./walk.ts";

const isFile = (path: string): boolean => {
  try {
    return statSync(path).isFile();
  } catch {
    return false; // deleted in the work tree, or a submodule
  }
};

/** Committed files that still exist and are not excluded, sorted ascending. */
export function listTracked(root: string, cfg: CtxhubConfig, tracked: Set<string>): string[] {
  const excluded = compileExclude(cfg.exclude);
  return [...tracked].filter((f) => !excluded(f) && isFile(join(root, f))).sort();
}

/** Language-agnostic collection: the file list and every markdown file as search chunks. */
export async function collectGeneric(
  root: string,
  cfg: CtxhubConfig,
  tracked: Set<string>,
): Promise<{ files: string[]; docs: DocChunk[] }> {
  const files = listTracked(root, cfg, tracked);
  const docs = files
    .filter((f) => f.endsWith(".md"))
    .flatMap((f) => chunkMarkdown(f, readFileSync(join(root, f), "utf8"), cfg));
  return { files, docs };
}
