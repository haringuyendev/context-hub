#!/usr/bin/env bun
/**
 * ctxhub — CLI for humans and agents that can run shell commands.
 *
 *   ctxhub projects
 *   ctxhub brief <project> [--max-chars N] [--log-days N]
 *   ctxhub get <path>
 *   ctxhub search "<query>" [--project slug] [--limit N]
 *   ctxhub put <path> [--title T] [--tags a,b]   (body from stdin)
 *   ctxhub log <project> "<text>" [--author name]
 *   ctxhub decide <project> "<title>" --context "..." --decision "..." [--alternatives ...] [--consequences ...] [--author name]
 *   ctxhub new-project <slug> "<title>" [--summary "..."]
 *   ctxhub sync [-m message]
 */
import { addDecision, brief, HUB_ROOT, listProjects, logEntry, readDoc, search, writeDoc } from "./store.ts";
import { sync } from "./sync.ts";
import { scaffoldProject } from "./templates.ts";

type Flags = Record<string, string | boolean>;
function parse(argv: string[]): { pos: string[]; flags: Flags } {
  const pos: string[] = [];
  const flags: Flags = {};
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a.startsWith("--")) {
      const k = a.slice(2);
      const next = argv[i + 1];
      if (next !== undefined && !next.startsWith("--")) {
        flags[k] = next;
        i++;
      } else flags[k] = true;
    } else if (a === "-m") {
      flags.message = argv[++i];
    } else pos.push(a);
  }
  return { pos, flags };
}

const str = (v: string | boolean | undefined, d = ""): string => (typeof v === "string" ? v : d);
const num = (v: string | boolean | undefined, d: number): number => (typeof v === "string" ? Number(v) : d);
const author = (f: Flags) => str(f.author, process.env.CTXHUB_AUTHOR ?? process.env.USER ?? "unknown");

async function readStdin(): Promise<string> {
  const chunks: Buffer[] = [];
  for await (const c of process.stdin) chunks.push(c as Buffer);
  return Buffer.concat(chunks).toString("utf8");
}

async function main() {
  const { pos, flags } = parse(process.argv.slice(2));
  const [cmd, a1, a2] = pos;
  switch (cmd) {
    case "projects": {
      const ps = await listProjects();
      if (flags.json) return console.log(JSON.stringify(ps, null, 2));
      if (!ps.length) return console.log(`(no projects yet in ${HUB_ROOT})`);
      for (const p of ps) console.log(`${p.slug.padEnd(24)} ${p.status.padEnd(10)} ${p.title}${p.summary ? " — " + p.summary : ""}`);
      return;
    }
    case "brief":
      if (!a1) throw new Error("usage: ctxhub brief <project>");
      return console.log(await brief(a1, { maxChars: num(flags["max-chars"], 24000), logDays: num(flags["log-days"], 3) }));
    case "get": {
      if (!a1) throw new Error("usage: ctxhub get <path>");
      const d = await readDoc(a1);
      if (!d) throw new Error(`not found: ${a1}`);
      if (flags.json) return console.log(JSON.stringify(d, null, 2));
      return console.log(d.body);
    }
    case "search": {
      if (!a1) throw new Error('usage: ctxhub search "<query>"');
      const hits = await search(a1, { project: str(flags.project) || undefined, limit: num(flags.limit, 10) });
      if (flags.json) return console.log(JSON.stringify(hits, null, 2));
      if (!hits.length) return console.log("(no results)");
      for (const h of hits) console.log(`${h.score.toFixed(1).padStart(6)}  ${h.path}\n        ${h.snippet}`);
      return;
    }
    case "put": {
      if (!a1) throw new Error("usage: echo body | ctxhub put <path> [--title T] [--tags a,b]");
      const body = await readStdin();
      const meta: Record<string, unknown> = {};
      if (flags.title) meta.title = str(flags.title);
      if (flags.tags) meta.tags = str(flags.tags).split(",").map((s) => s.trim());
      const d = await writeDoc(a1, body, meta);
      return console.log(`wrote ${d.path}`);
    }
    case "log": {
      if (!a1 || !a2) throw new Error('usage: ctxhub log <project> "<text>"');
      const d = await logEntry(a1, a2, author(flags));
      return console.log(`logged to ${d.path}`);
    }
    case "decide": {
      if (!a1 || !a2 || !flags.context || !flags.decision)
        throw new Error('usage: ctxhub decide <project> "<title>" --context "..." --decision "..."');
      const d = await addDecision(a1, a2, {
        context: str(flags.context),
        decision: str(flags.decision),
        alternatives: str(flags.alternatives) || undefined,
        consequences: str(flags.consequences) || undefined,
        author: author(flags),
      });
      return console.log(`created ${d.path}`);
    }
    case "new-project": {
      if (!a1 || !a2) throw new Error('usage: ctxhub new-project <slug> "<title>" [--summary "..."]');
      const files = await scaffoldProject(a1, a2, str(flags.summary));
      return console.log(`created project ${a1}:\n  ` + files.join("\n  "));
    }
    case "sync":
      return console.log(await sync(str(flags.message, "ctxhub: update"), author(flags)));
    case "root":
      return console.log(HUB_ROOT);
    default:
      console.log(`ctxhub — shared project context (hub: ${HUB_ROOT})

  projects                       list projects
  brief <project>                compiled context pack for a project (start here)
  get <path>                     print one doc (e.g. projects/foo/state.md)
  search "<query>"               full-text search  [--project slug] [--limit N]
  put <path>                     write a doc, body from stdin  [--title T] [--tags a,b]
  log <project> "<text>"         append a journal entry  [--author name]
  decide <project> "<title>" --context ... --decision ...   add a decision record
  new-project <slug> "<title>"   scaffold a new project  [--summary "..."]
  sync                           git commit + pull --rebase + push  [-m msg]
  root                           print hub directory

  add --json to projects/get/search for machine output.`);
  }
}

main().catch((e) => {
  console.error(`error: ${e.message ?? e}`);
  process.exit(1);
});
