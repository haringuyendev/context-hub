#!/usr/bin/env bun
/**
 * HTTP server: REST API + MCP (Streamable HTTP) on one port, for agents on other machines.
 *
 *   CTXHUB_TOKEN=secret bun src/server.ts
 *
 *   GET  /health
 *   GET  /projects
 *   GET  /projects/:slug/brief?max_chars=&log_days=
 *   GET  /search?q=&project=&limit=
 *   GET  /docs/*path
 *   PUT  /docs/*path            { body, title?, tags?, author? }
 *   POST /projects/:slug/log    { text, author }
 *   POST /projects/:slug/decide { title, context, decision, alternatives?, consequences?, author? }
 *   POST /projects               { slug, title, summary? }
 *   POST /sync                  { message?, author? }
 *   ALL  /mcp                   MCP Streamable HTTP (stateless)
 *
 * Auth: if CTXHUB_TOKEN is set, every request needs `Authorization: Bearer <token>`.
 */
import { WebStandardStreamableHTTPServerTransport } from "@modelcontextprotocol/sdk/server/webStandardStreamableHttp.js";
import { Hono } from "hono";
import { cors } from "hono/cors";
import { addDecision, brief, HUB_ROOT, listProjects, logEntry, readDoc, search, writeDoc } from "./store.ts";
import { createMcpServer } from "./mcp.ts";
import { autoPull, sync } from "./sync.ts";
import { scaffoldProject } from "./templates.ts";

const TOKEN = process.env.CTXHUB_TOKEN;
const PORT = Number(process.env.PORT ?? 7777);
const AUTO_SYNC = process.env.CTXHUB_AUTO_SYNC === "1";
const PULL_EVERY_MS = Number(process.env.CTXHUB_PULL_INTERVAL_SEC ?? 0) * 1000;

const app = new Hono();
app.use("*", cors());
app.use("*", async (c, next) => {
  if (!TOKEN || c.req.path === "/health") return next();
  const h = c.req.header("authorization") ?? "";
  if (h !== `Bearer ${TOKEN}`) return c.json({ error: "unauthorized" }, 401);
  return next();
});
app.onError((e, c) => c.json({ error: e.message }, 400));

const who = (v: unknown) => (typeof v === "string" && v ? v : "agent");
async function maybeSync(msg: string, author: string) {
  if (AUTO_SYNC) await sync(msg, author).catch(() => {});
}

app.get("/health", (c) => c.json({ ok: true, hub: HUB_ROOT }));
app.get("/projects", async (c) => c.json(await listProjects()));
app.get("/projects/:slug/brief", async (c) => {
  const q = c.req.query();
  const t = await brief(c.req.param("slug"), {
    maxChars: q.max_chars ? Number(q.max_chars) : undefined,
    logDays: q.log_days ? Number(q.log_days) : undefined,
  });
  return c.text(t);
});
app.get("/search", async (c) => {
  const q = c.req.query();
  if (!q.q) return c.json({ error: "q required" }, 400);
  return c.json(await search(q.q, { project: q.project || undefined, limit: q.limit ? Number(q.limit) : undefined }));
});
app.get("/docs/*", async (c) => {
  const p = c.req.path.replace(/^\/docs\//, "");
  const d = await readDoc(p);
  return d ? c.json(d) : c.json({ error: "not found" }, 404);
});
app.put("/docs/*", async (c) => {
  const p = c.req.path.replace(/^\/docs\//, "");
  const j = (await c.req.json()) as { body: string; title?: string; tags?: string[]; author?: string };
  const meta: Record<string, unknown> = {};
  if (j.title) meta.title = j.title;
  if (j.tags) meta.tags = j.tags;
  if (j.author) meta.last_author = j.author;
  const d = await writeDoc(p, j.body, meta);
  await maybeSync(`ctxhub: put ${p}`, who(j.author));
  return c.json({ path: d.path });
});
app.post("/projects/:slug/log", async (c) => {
  const j = (await c.req.json()) as { text: string; author?: string };
  const d = await logEntry(c.req.param("slug"), j.text, who(j.author));
  await maybeSync(`ctxhub: log ${c.req.param("slug")}`, who(j.author));
  return c.json({ path: d.path });
});
app.post("/projects/:slug/decide", async (c) => {
  const { title, ...fields } = (await c.req.json()) as {
    title: string; context: string; decision: string; alternatives?: string; consequences?: string; author?: string;
  };
  const d = await addDecision(c.req.param("slug"), title, fields);
  await maybeSync(`ctxhub: decide ${title}`, who(fields.author));
  return c.json({ path: d.path });
});
app.post("/projects", async (c) => {
  const j = (await c.req.json()) as { slug: string; title: string; summary?: string };
  return c.json({ created: await scaffoldProject(j.slug, j.title, j.summary) });
});
app.post("/sync", async (c) => {
  const j = ((await c.req.json().catch(() => ({}))) ?? {}) as { message?: string; author?: string };
  return c.json({ result: await sync(j.message ?? "ctxhub: update", j.author) });
});

// MCP over Streamable HTTP, stateless: a fresh server+transport per request.
app.all("/mcp", async (c) => {
  const server = createMcpServer();
  const transport = new WebStandardStreamableHTTPServerTransport({ sessionIdGenerator: undefined });
  await server.connect(transport);
  return transport.handleRequest(c.req.raw);
});

if (import.meta.main) {
  autoPull(PULL_EVERY_MS);
  console.log(`context-hub listening on http://0.0.0.0:${PORT}  hub=${HUB_ROOT}  auth=${TOKEN ? "token" : "none"}  autoSync=${AUTO_SYNC}`);
  Bun.serve({ port: PORT, hostname: "0.0.0.0", fetch: app.fetch, idleTimeout: 120 });
}

export default app;
