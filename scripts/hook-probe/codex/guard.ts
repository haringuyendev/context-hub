// Shared guard for the Codex probes: refuse to run unless CODEX_HOME is set and is NOT the user's real
// Codex home (compared at run time against the current user's home directory, nothing hard-coded).
import { realpathSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

const real = (p: string) => {
  try {
    return realpathSync(p);
  } catch {
    return resolve(p);
  }
};

export function requireTempCodexHome(): string {
  const h = process.env.CODEX_HOME;
  if (!h) {
    console.error("refusing to run: CODEX_HOME is not set (use a temporary directory)");
    process.exit(2);
  }
  const realHome = real(join(homedir(), ".codex"));
  const mine = real(h);
  if (mine === realHome || mine.startsWith(realHome + "/")) {
    console.error("refusing to run: CODEX_HOME points at the real ~/.codex");
    process.exit(2);
  }
  return mine;
}
