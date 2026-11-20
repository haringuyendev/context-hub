import type { AgentAdapter, CanonicalEvent } from "./adapters.ts";
import { cachedContext, realPath, rootOfDir } from "./repo.ts";

/**
 * Tells the local store which session is live in this repo, so `hub_resume` (served by the MCP bridge, a process that never sees
 * hook input) reads that session's journal. Claude Code only, on a tool event or a session start, and only in a repo the cache
 * already knows: no git, no hub call, and the store is opened only then. Any failure is swallowed; a hook never waits on this.
 */
export async function trackSession(a: AgentAdapter, input: any, event: CanonicalEvent | null): Promise<void> {
  try {
    if (a.id !== "claude-code" || (event !== "tool" && event !== "session_start")) return;
    const session = a.sessionId(input);
    const cwd = a.cwd(input);
    if (!session || !cwd) return;
    const root = rootOfDir(realPath(cwd));
    if (!root || !cachedContext(root)) return;
    const { openStore } = await import("./output-store.ts");
    const store = openStore();
    try { store.setCurrentSession(root, session); } finally { store.close(); }
  } catch { /* the bridge falls back to the repo's newest journal */ }
}
