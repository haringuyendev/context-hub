import type { AgentAdapter } from "../adapters.ts";
import { relevant, stripHubData } from "../frame.ts";
import { hub } from "../hub.ts";
import { loadJournal, startJournal, updateJournal } from "../journal.ts";
import { renderRecall } from "../render.ts";
import { cachedContext, resolveRepo, type RepoContext } from "../repo.ts";
import { appendRecords, toRecord } from "../session-log.ts";
import { sessionRoots } from "../session-index.ts";
import type { RecallItem } from "../types.ts";
import { NO_SESSION } from "./session-start.ts";

/** The items that answer the prompt; one that shares no specific word with it is not worth the room. */
const answering = (prompt: string, items: RecallItem[]) => items.filter((it) => {
  const r = it.note?.refs;
  const named = r ? [...r.features, ...r.tickets, ...r.files, ...r.symbols].join(" ") : ""; // what a note is about, beside its words
  return relevant(prompt, { title: it.title, text: [it.body ?? it.snippet ?? "", named, it.source.file ?? ""].join("\n") });
});

const recall = (project: string, repo: string, prompt: string, exclude: string[]) =>
  hub<{ items: RecallItem[] }>("POST", "/api/recall", { project, repo, prompt, exclude });

/** Context for a prompt that clearly matches something the hub holds; null otherwise. Items shown earlier in the session are not shown again. */
export async function onPrompt(a: AgentAdapter, input: any): Promise<string | null> {
  const prompt = stripHubData(a.prompt(input)); // the hub's own earlier blocks are never searched
  if (!prompt) return null;
  const sessionId = a.sessionId(input) || NO_SESSION;
  const ctx = await resolveRepo(a.cwd(input));
  if (!ctx) {
    const text = await recallTouched(sessionId, prompt);
    return text ? a.context("prompt", text) : null;
  }
  const journal = loadJournal(ctx, sessionId) ?? (await startJournal(ctx, sessionId));
  const said = toRecord("user", { text: prompt });
  if (said) { // before the recall: a silent hub still leaves the prompt in the log
    appendRecords(ctx, sessionId, [said]);
    updateJournal(ctx, sessionId, () => {}); // the prompt is the natural point to merge what shell hooks appended since the last one
  }
  const found = await recall(ctx.cfg.project, ctx.cfg.repo, prompt, journal.injected);
  const items = answering(prompt, found?.items ?? []);
  if (!items.length) return null;
  const text = await renderRecall(ctx, items);
  // An item the size cap cut off was not shown, so it may come again.
  const shown = items.filter((it) => text.includes(JSON.stringify(it.source))).map((it) => it.key);
  updateJournal(ctx, sessionId, (j) => { j.injected.push(...shown.filter((k) => !j.injected.includes(k))); });
  return a.context("prompt", text);
}

/**
 * A session folder the hub does not know (a parent of many checkouts): recall only from the repos the session touched,
 * in one hub call for the project of the repo touched last (R28). Each shown item is remembered in the journal of the
 * repo it belongs to. Null before any touch.
 */
async function recallTouched(sessionId: string, prompt: string): Promise<string | null> {
  const touched = sessionRoots(sessionId).map((r) => cachedContext(r.root)).filter((c): c is RepoContext => c !== null);
  if (touched.length === 0) return null;
  const { project, repo } = touched[0]!.cfg;
  const byRepo = new Map<string, RepoContext>();
  for (const c of touched) if (c.cfg.project === project && !byRepo.has(c.cfg.repo)) byRepo.set(c.cfg.repo, c); // newest checkout wins
  const exclude = [...new Set(touched.flatMap((c) => loadJournal(c, sessionId)?.injected ?? []))];
  const found = await recall(project, repo, prompt, exclude);
  // a knowledge item of the whole project (no repo) belongs to the project queried, so it may come too
  const projectWide = (it: RecallItem) => it.kind === "knowledge" && !it.source.repo;
  const items = answering(prompt, found?.items ?? []).filter((it) => projectWide(it) || (it.source.repo !== undefined && byRepo.has(it.source.repo)));
  if (items.length === 0) return null;
  const ctxOf = (it: RecallItem) => byRepo.get(it.source.repo ?? "") ?? touched[0]!;
  const text = await renderRecall(ctxOf, items);
  for (const c of new Set(items.map(ctxOf))) { // a project-wide item is remembered in the journal of the repo queried
    const shown = items.filter((it) => ctxOf(it) === c && text.includes(JSON.stringify(it.source))).map((it) => it.key);
    if (shown.length) updateJournal(c, sessionId, (j) => { j.injected.push(...shown.filter((k) => !j.injected.includes(k))); });
  }
  return text;
}
