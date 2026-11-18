import { afterAll, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { appendFileSync, cpSync, mkdtempSync, rmSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Database } from "bun:sqlite";
import { buildIndex } from "../engine/build";
import type { IndexJson } from "../engine/types";
import { createUser, type AuthUser } from "../src/auth";
import { openDb } from "../src/db";
import { ingestCodeIndex } from "../src/ingest";
import { search, type SearchHit } from "../src/queries/search";
import type { Empty } from "../src/queries/common";

const FIXTURES = join(import.meta.dir, "fixtures");
const dirs: string[] = [];

function tempDir(): string {
  const dir = mkdtempSync(join(tmpdir(), "ctxhub-mem-"));
  dirs.push(dir);
  return dir;
}

async function git(cwd: string, ...args: string[]): Promise<void> {
  const p = Bun.spawn(["git", ...args], { cwd, stdout: "ignore", stderr: "pipe" });
  const [err, code] = await Promise.all([new Response(p.stderr).text(), p.exited]);
  if (code !== 0) throw new Error(`git ${args.join(" ")}: ${err}`);
}

async function initRepo(dir: string, repo: string, message: string, untracked?: string): Promise<void> {
  await git(dir, "init", "-q", "-b", "main");
  if (untracked) appendFileSync(join(dir, ".git", "info", "exclude"), `${untracked}\n`);
  await git(dir, "config", "user.name", "Tester");
  await git(dir, "config", "user.email", "t@example.com");
  await git(dir, "config", "commit.gpgsign", "false");
  await git(dir, "remote", "add", "origin", `https://example.com/${repo}.git`);
  await git(dir, "add", "-A");
  await git(dir, "commit", "-q", "-m", message);
}

const gz = (index: unknown) => Bun.gzipSync(new TextEncoder().encode(JSON.stringify(index)));
const hits = (r: SearchHit[] | Empty): SearchHit[] => (Array.isArray(r) ? r : []);

let his: IndexJson;
let web: IndexJson;
let web2: IndexJson; // same repo, next commit: src/cart/total.test.ts removed
let db: Database;
let dataDir: string;
let user: AuthUser;

beforeAll(async () => {
  delete process.env.CTXHUB_WORKDIR;
  const hisDir = tempDir();
  cpSync(join(FIXTURES, "mini-his"), hisDir, { recursive: true });
  await initRepo(hisDir, "his-server", "feat(M02F00720): kê đơn");
  his = (await buildIndex(hisDir, {})).index;

  const webDir = tempDir();
  cpSync(join(FIXTURES, "mini-web"), webDir, { recursive: true });
  writeFileSync(join(webDir, "ctxhub.json"), JSON.stringify({ conventions: "generic" }));
  await initRepo(webDir, "mini-web", "chore: import", "ctxhub.json"); // config stays untracked: the file list is the fixture's 15
  web = (await buildIndex(webDir, {})).index;
  unlinkSync(join(webDir, "src", "cart", "total.test.ts"));
  await git(webDir, "commit", "-q", "-am", "chore: drop test");
  web2 = (await buildIndex(webDir, {})).index;
});

afterAll(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

beforeEach(() => {
  db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('p', 'P', 'main')");
  createUser(db, "hai", "dev");
  user = db.query("SELECT id, name, role FROM users WHERE name = 'hai'").get() as AuthUser;
  dataDir = mkdtempSync(join(tmpdir(), "ctxhub-mem-data-"));
  dirs.push(dataDir);
});

const ingest = (index: unknown) => ingestCodeIndex(db, dataDir, { user, project: "p", indexGz: gz(index), summary: "Tóm tắt" });
const count = (sql: string) => (db.query(sql).get() as { n: number }).n;

describe("memory ingest: generic index, file list, partial path and name search", () => {
  test("ingests a generic index", () => {
    expect(web.conventions).toBe("generic");
    expect(ingest(web).status).toBe("replaced");
    expect(count("SELECT COUNT(*) n FROM files")).toBe(15);
  });

  test("old index without files still ingests", () => {
    const old: Record<string, unknown> = { ...his };
    delete old.files;
    expect(ingest(old).status).toBe("replaced");
    expect(count("SELECT COUNT(*) n FROM files")).toBe(0);
  });

  test("search finds a symbol by part of its name", () => {
    ingest(his);
    const found = hits(search(db, "F00720Serv", { project: "p" }));
    expect(found.some((h) => h.kind === "symbol" && h.title.includes("M02F00720Service"))).toBe(true);
  });

  test("search finds a file by part of its path", () => {
    ingest(web);
    const found = hits(search(db, "cart/tot", { project: "p" })).filter((h) => h.kind === "file");
    const total = found.find((h) => h.source.file === "src/cart/total.ts");
    expect(total).toBeDefined();
    expect(total!.source.repo).toBe(web.repo);
    expect(total!.source.branch).toBe("main");
    expect(total!.source.commit).toBe(web.commit);
  });

  test("replacing an index replaces its files and paths", () => {
    ingest(web);
    expect(count("SELECT COUNT(*) n FROM files WHERE path = 'src/cart/total.test.ts'")).toBe(1);
    expect(ingest(web2).status).toBe("replaced");
    expect(count("SELECT COUNT(*) n FROM files")).toBe(14);
    expect(count("SELECT COUNT(*) n FROM files WHERE path = 'src/cart/total.test.ts'")).toBe(0);
    expect(count("SELECT COUNT(*) n FROM paths_fts WHERE paths_fts MATCH '\"total.test\"'")).toBe(0);
    const found = hits(search(db, "total.test", { project: "p", kinds: ["file"] }));
    expect(found.some((h) => h.source.file === "src/cart/total.test.ts")).toBe(false);
  });

  test("trigram query with FTS special characters does not throw", () => {
    ingest(web);
    const r = search(db, '"a*b:(c', { project: "p" });
    expect(Array.isArray(r) || (r as Empty).items?.length === 0).toBe(true);
  });
});
