// Shared guard for the Antigravity probe scripts: the target must be a temporary directory that was handed in
// (under /tmp, /private/tmp or the system temp area), never under the real home. Scripts that only add to an
// existing probe directory also require the marker file that make-fixture.ts wrote when it created it.
import { existsSync, mkdirSync, realpathSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

export const MARKER = ".agy-probe-root";
const TEMP_ROOTS = ["/tmp", "/private/tmp", "/var/folders", "/private/var/folders"];

const real = (p: string) => {
  try {
    return realpathSync(p);
  } catch {
    return resolve(p);
  }
};

export function requireTempDir(arg: string | undefined, opts: { create?: boolean } = {}): string {
  if (!arg) {
    console.error("refusing: pass a temporary directory");
    process.exit(2);
  }
  const dir = real(arg);
  const home = real(homedir());
  const inTemp = TEMP_ROOTS.some((r) => dir.startsWith(r + "/"));
  if (!inTemp || dir === home || dir.startsWith(home + "/")) {
    console.error(`refusing: ${dir} is not a temporary directory outside the real home`);
    process.exit(2);
  }
  if (opts.create) {
    mkdirSync(dir, { recursive: true });
    writeFileSync(join(dir, MARKER), "created by scripts/hook-probe/antigravity\n");
  } else if (!existsSync(join(dir, MARKER))) {
    console.error(`refusing: ${dir} has no ${MARKER} (create it with make-fixture.ts first)`);
    process.exit(2);
  }
  return dir;
}

// Non-exiting variant for the scripts that run as a hook or as an MCP server (they must never disturb the agent):
// returns the marked temp root that contains `path` (the path itself or one of its ancestors), or null.
// Null means "not a probe directory": the caller writes nothing.
export function findMarkedTempRoot(path: string | undefined): string | null {
  if (!path) return null;
  let dir = real(path);
  const home = real(homedir());
  for (let i = 0; i < 6; i++) {
    const inTemp = TEMP_ROOTS.some((r) => dir.startsWith(r + "/"));
    if (!inTemp || dir === home || dir.startsWith(home + "/")) return null;
    if (existsSync(join(dir, MARKER))) return dir;
    const up = resolve(dir, "..");
    if (up === dir) return null;
    dir = up;
  }
  return null;
}
