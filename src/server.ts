#!/usr/bin/env bun
/**
 * HTTP server of the hub, one port:
 *   GET  /health        no auth
 *   POST /api/submit    multipart code-index upload (dev/admin), for the dev-side hook
 *   GET  /api/repo, /api/state, /api/file; POST /api/repos, /api/recall, /api/note   see api.ts
 *   ALL  /mcp           MCP Streamable HTTP, stateless: a fresh server per request for its user
 *
 * Every route but /health needs `Authorization: Bearer <token>`. Errors are `{ error, reason }`.
 *   CTXHUB_DATA=./data PORT=7777 bun src/server.ts
 */
import type { Database } from "bun:sqlite";
import { join } from "node:path";
import { WebStandardStreamableHTTPServerTransport } from "@modelcontextprotocol/sdk/server/webStandardStreamableHttp.js";
import { Hono, type Context, type MiddlewareHandler } from "hono";
import { bodyLimit } from "hono/body-limit";
import type { ContentfulStatusCode } from "hono/utils/http-status";
import { authenticate, HttpError, requireRole, type AuthUser, type Role } from "./auth.ts";
import { registerApiRoutes } from "./api.ts";
import { openDb } from "./db.ts";
import { purgeIfDue } from "./sessions.ts";
import { ingestCodeIndex } from "./ingest.ts";
import { createMcpServer, DOCUMENT_MAX_BYTES, errorBody } from "./mcp.ts";

const SUBMIT_MAX_BYTES = 50 * 1024 * 1024;
/** A JSON-RPC body that fits `payload` bytes in base64, plus 1MB for the rest of the message. */
const base64Body = (payload: number) => Math.ceil((payload * 4) / 3) + 1024 * 1024;
/** `/mcp` body limit per role: a ba only submits documents (10MB), dev/admin also code indexes (50MB). */
const mcpMaxBody = (role: Role) => base64Body(role === "ba" ? DOCUMENT_MAX_BYTES : SUBMIT_MAX_BYTES);

type Env = { Variables: { user: AuthUser } };

const fail = (c: Context, status: number, reason: string) =>
  c.json({ error: status, reason }, status as ContentfulStatusCode);

export function createApp({ db, dataDir }: { db: Database; dataDir: string }): Hono<Env> {
  const app = new Hono<Env>();

  app.onError((e, c) => {
    const body = errorBody(e);
    return fail(c, body.error, body.reason);
  });

  app.get("/health", (c) => c.json({ ok: true }));

  const auth: MiddlewareHandler<Env> = async (c, next) => {
    const user = authenticate(db, c.req.header("authorization") ?? "");
    if (!user) return fail(c, 401, "unauthorized");
    c.set("user", user);
    await next();
  };
  app.use("/api/*", auth);
  app.use("/mcp", auth);

  app.post(
    "/api/submit",
    (c, next) => {
      requireRole(c.get("user"), "dev", "admin");
      return next();
    },
    bodyLimit({ maxSize: SUBMIT_MAX_BYTES, onError: (c) => fail(c, 413, "too_large") }),
    async (c) => {
      const form = await c.req.formData().catch(() => {
        throw new HttpError(422, "invalid_multipart");
      });
      const field = (name: string): FormDataEntryValue => {
        const v = form.get(name);
        if (v === null || v === "") throw new HttpError(422, `missing_field:${name}`);
        return v;
      };
      if (field("kind") !== "code-index") throw new HttpError(422, "unsupported_kind");
      const project = String(field("project"));
      const summary = String(field("summary"));
      const index = field("index");
      if (typeof index === "string") throw new HttpError(422, "missing_field:index");
      if (index.size > SUBMIT_MAX_BYTES) throw new HttpError(413, "too_large");
      const indexGz = new Uint8Array(await index.arrayBuffer());
      const { id, status } = ingestCodeIndex(db, dataDir, { user: c.get("user"), project, indexGz, summary });
      return c.json({ id, status }, status === "stale" ? 409 : 200);
    },
  );

  registerApiRoutes(app, db, dataDir);

  app.all(
    "/mcp",
    (c, next) => bodyLimit({ maxSize: mcpMaxBody(c.get("user").role), onError: (c) => fail(c, 413, "too_large") })(c, next),
    async (c) => {
      const server = createMcpServer(db, dataDir, c.get("user"));
      const transport = new WebStandardStreamableHTTPServerTransport({
        sessionIdGenerator: undefined, enableJsonResponse: true, maxRequestBodySize: mcpMaxBody(c.get("user").role),
      });
      await server.connect(transport);
      return transport.handleRequest(c.req.raw);
    },
  );

  return app;
}

if (import.meta.main) {
  const dataDir = process.env.CTXHUB_DATA ?? "./data";
  const port = Number(process.env.PORT ?? 7777);
  const db = openDb(join(dataDir, "hub.sqlite"));
  const app = createApp({ db, dataDir });
  // Retention also runs while nobody sends or reads anything; unref'd so the timer never keeps a process alive.
  setInterval(() => { try { purgeIfDue(db); } catch (e) { console.error("session purge failed", e); } }, 60 * 60 * 1000).unref();
  console.log(`context-hub listening on http://${process.env.HOST ?? "0.0.0.0"}:${port}  data=${dataDir}`);
  Bun.serve({ port, hostname: process.env.HOST ?? "0.0.0.0", fetch: app.fetch, idleTimeout: 120 });
}
