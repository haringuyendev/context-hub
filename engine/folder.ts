import { existsSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { compileExclude } from "./walk.ts";

export const FOLDER_MAX_FILES = 20_000;

/**
 * Files of a folder that is not a git repo: relative paths with `/`, sorted. No git is involved.
 * Skipped: entries matching `exclude`, every subfolder that holds a `.git` entry (a nested repo owns its files),
 * symbolic links (never followed, so a loop cannot trap the walk, and a link cannot lead out of the folder)
 * and folders that cannot be read. Stops at `max` files.
 */
export function listFolderFiles(root: string, exclude: string[], max = FOLDER_MAX_FILES): string[] {
  const excluded = compileExclude(exclude);
  const out: string[] = [];

  const visit = (rel: string): void => {
    if (out.length >= max) return;
    let entries;
    try {
      entries = readdirSync(join(root, rel), { withFileTypes: true });
    } catch {
      return; // unreadable folder
    }
    entries.sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
    for (const e of entries) {
      if (out.length >= max) return;
      const childRel = rel === "" ? e.name : `${rel}/${e.name}`;
      if (e.isDirectory()) {
        // pruned when a file directly inside would be excluded (e.g. "node_modules/**"), as `walk` does
        if (excluded(childRel) || excluded(`${childRel}/x`) || existsSync(join(root, childRel, ".git"))) continue;
        visit(childRel);
      } else if (e.isFile() && !excluded(childRel)) {
        out.push(childRel);
      }
    }
  };

  visit("");
  return out.sort();
}
