#!/usr/bin/env bun
/**
 * MCP server exposing the hub. Two transports:
 *   bun src/mcp.ts                → stdio (for Claude Code / Codex / Cursor / Gemini CLI on this machine)
 *   embedded in server.ts         → Streamable HTTP at /mcp (for remote agents)
 *
 * Tools are deliberately few: brief, search, get, put, log, decide, projects.
 */
import { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { StdioServerTransport } from "@modelcontextprotocol/sdk/server/stdio.js";
import { z } from "zod";
import { addDecision, brief, listProjects, logEntry, readDoc, search, writeDoc } from "./store.ts";
import { sync } from "./sync.ts";
import { scaffoldProject } from "./templates.ts";

const text = (t: string) => ({ content: [{ type: "text" as const, text: t }] });
const AUTO_SYNC = process.env.CTXHUB_AUTO_SYNC === "1";
async function maybeSync(msg: string, author: string) {
  if (AUTO_SYNC) await sync(msg, author).catch(() => {});
}

export function createMcpServer(): McpServer {
  const server = new McpServer({ name: "context-hub", version: "0.1.0" });

  server.registerTool(
    "hub_projects",
    { description: "List all projects in the context hub with status and one-line summary. Call this first if you do not know the project slug.", inputSchema: {} },
    async () => text(JSON.stringify(await listProjects(), null, 2)),
  );

  server.registerTool(
    "hub_brief",
    {
      description:
        "START HERE. Returns a compiled, token-budgeted context pack for a project: overview, current state, decisions, conventions, recent log. One call gets any agent up to speed.",
      inputSchema: {
        project: z.string().describe("project slug (see hub_projects)"),
        max_chars: z.number().optional().describe("approx budget in characters, default 24000 (~6k tokens)"),
        log_days: z.number().optional().describe("how many recent log days to include, default 3"),
      },
    },
    async ({ project, max_chars, log_days }) => text(await brief(project, { maxChars: max_chars, logDays: log_days })),
  );

  server.registerTool(
    "hub_search",
    {
      description: "Full-text search across the hub (or one project). Returns ranked paths + snippets; follow up with hub_get.",
      inputSchema: {
        query: z.string(),
        project: z.string().optional(),
        limit: z.number().optional().default(10),
      },
    },
    async ({ query, project, limit }) => text(JSON.stringify(await search(query, { project, limit }), null, 2)),
  );

  server.registerTool(
    "hub_get",
    { description: "Read one hub document by path, e.g. projects/foo/state.md or projects/foo/decisions/0003-x.md", inputSchema: { path: z.string() } },
    async ({ path }) => {
      const d = await readDoc(path);
      return d ? text(`---\n${JSON.stringify(d.meta)}\n---\n${d.body}`) : text(`NOT FOUND: ${path}`);
    },
  );

  server.registerTool(
    "hub_put",
    {
      description:
        "Create or replace a hub document (markdown). Use for state.md updates, conventions, glossary, notes. For journal entries use hub_log; for decisions use hub_decide. Read the doc first with hub_get before replacing it.",
      inputSchema: {
        path: z.string().describe("relative path ending in .md under projects/<slug>/ or org/"),
        body: z.string().describe("full markdown body (frontmatter is managed for you)"),
        title: z.string().optional(),
        tags: z.array(z.string()).optional(),
        author: z.string().optional().describe("who is writing: user name or agent name/model"),
      },
    },
    async ({ path, body, title, tags, author }) => {
      const meta: Record<string, unknown> = {};
      if (title) meta.title = title;
      if (tags) meta.tags = tags;
      if (author) meta.last_author = author;
      const d = await writeDoc(path, body, meta);
      await maybeSync(`ctxhub: put ${path}`, author ?? "agent");
      return text(`wrote ${d.path}`);
    },
  );

  server.registerTool(
    "hub_log",
    {
      description:
        "Append a journal entry to the project's daily log. Do this at the end of a work session: what you did, what you learned, what is left. This is how other agents/people learn what happened.",
      inputSchema: {
        project: z.string(),
        text: z.string().describe("markdown; keep to the facts: done / learned / next / blockers"),
        author: z.string().describe("your identity, e.g. 'claude-fable-5-1 (gina)' or 'hai'"),
      },
    },
    async ({ project, text: t, author }) => {
      const d = await logEntry(project, t, author);
      await maybeSync(`ctxhub: log ${project}`, author);
      return text(`logged to ${d.path}`);
    },
  );

  server.registerTool(
    "hub_decide",
    {
      description: "Record an architectural/product decision (ADR). Use whenever a choice was made that future agents must respect.",
      inputSchema: {
        project: z.string(),
        title: z.string(),
        context: z.string().describe("why a decision was needed"),
        decision: z.string().describe("what was decided, first line is the summary"),
        alternatives: z.string().optional(),
        consequences: z.string().optional(),
        author: z.string().optional(),
      },
    },
    async ({ project, title, author, ...fields }) => {
      const d = await addDecision(project, title, { ...fields, author });
      await maybeSync(`ctxhub: decide ${project}: ${title}`, author ?? "agent");
      return text(`created ${d.path}`);
    },
  );

  server.registerTool(
    "hub_new_project",
    {
      description: "Scaffold a new project in the hub (index, state, conventions, glossary).",
      inputSchema: { slug: z.string(), title: z.string(), summary: z.string().optional() },
    },
    async ({ slug, title, summary }) => text((await scaffoldProject(slug, title, summary)).join("\n")),
  );

  server.registerTool(
    "hub_sync",
    { description: "Commit, pull --rebase and push the hub git repo so other machines see the changes.", inputSchema: { message: z.string().optional(), author: z.string().optional() } },
    async ({ message, author }) => text(await sync(message ?? "ctxhub: update", author)),
  );

  return server;
}

if (import.meta.main) {
  const server = createMcpServer();
  await server.connect(new StdioServerTransport());
}
