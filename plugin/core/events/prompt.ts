import type { AgentAdapter } from "../adapters.ts";
import { hub } from "../hub.ts";
import { loadJournal, startJournal, updateJournal } from "../journal.ts";
import { renderRecall } from "../render.ts";
import { resolveRepo, type RepoContext } from "../repo.ts";
import { sessionRoots } from "../session-index.ts";
import type { RecallItem } from "../types.ts";
import { NO_SESSION } from "./session-start.ts";

/** A session folder the hub does not know (a parent of many checkouts): the repo the session touched last, if any. */
async function lastTouchedRepo(sessionId: string): Promise<RepoContext | null> {
  const last = sessionRoots(sessionId)[0];
  return last ? resolveRepo(last.root) : null;
}

/** Context for a prompt that clearly matches something the hub holds; null otherwise. Items shown earlier in the session are not shown again. */
export async function onPrompt(a: AgentAdapter, input: any): Promise<string | null> {
  const prompt = a.prompt(input).trim();
  if (!prompt) return null;
  const sessionId = a.sessionId(input) || NO_SESSION;
  const ctx = await resolveRepo(a.cwd(input)) ?? await lastTouchedRepo(sessionId);
  if (!ctx) return null;
  const journal = loadJournal(ctx, sessionId) ?? (await startJournal(ctx, sessionId));
  const found = await hub<{ items: RecallItem[] }>("POST", "/api/recall", {
    project: ctx.cfg.project, repo: ctx.cfg.repo, prompt, exclude: journal.injected,
  });
  if (!found?.items?.length) return null;
  const text = await renderRecall(ctx, found.items);
  // An item the size cap cut off was not shown, so it may come again.
  const shown = found.items.filter((it) => text.includes(JSON.stringify(it.source))).map((it) => it.key);
  updateJournal(ctx, sessionId, (j) => { j.injected.push(...shown.filter((k) => !j.injected.includes(k))); });
  return a.context("prompt", text);
}
