import { afterAll, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { cpSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import type { Database } from "bun:sqlite";
import { buildIndex } from "../engine/build.ts";
import { initParser } from "../engine/csharp.ts";
import { initTypeScript } from "../engine/typescript.ts";
import type { IndexJson } from "../engine/types.ts";
import { createUser, type AuthUser } from "../src/auth.ts";
import { openDb } from "../src/db.ts";
import { hintForName } from "../src/hint.ts";
import { ingestCodeIndex } from "../src/ingest.ts";
import { createApp } from "../src/server.ts";
import { searchTerm } from "../plugin/core/events/search.ts";

const HIS = join(import.meta.dir, "fixtures", "mini-his");
const dirs: string[] = [];
const tempDir = (prefix: string): string => {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  dirs.push(dir);
  return dir;
};

let his: IndexJson;
let savedWorkdir: string | undefined;
let db: Database;
let dataDir: string;
let user: AuthUser;
let token: string;

beforeAll(async () => {
  savedWorkdir = process.env.CTXHUB_WORKDIR;
  process.env.CTXHUB_WORKDIR = tempDir("ctxhub-hwork-");
  await initParser();
  await initTypeScript();
  const root = tempDir("ctxhub-hfix-");
  cpSync(HIS, root, { recursive: true, filter: (p) => basename(p) !== ".ctxhub" });
  his = (await buildIndex(root, {})).index;
});
afterAll(() => {
  if (savedWorkdir === undefined) delete process.env.CTXHUB_WORKDIR;
  else process.env.CTXHUB_WORKDIR = savedWorkdir;
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});
beforeEach(() => {
  db = openDb(":memory:");
  db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('his', 'HIS', 'main')");
  token = createUser(db, "ba", "ba").token;
  createUser(db, "hai", "dev");
  user = db.query("SELECT id, name, role FROM users WHERE name = 'hai'").get() as AuthUser;
  dataDir = tempDir("ctxhub-hdata-");
  ingestCodeIndex(db, dataDir, { user, project: "his", indexGz: Bun.gzipSync(new TextEncoder().encode(JSON.stringify(his))), summary: "s" });
});

const ask = (name: string) => hintForName(db, user, { project: "his", repo: his.repo, name });

describe("searchTerm", () => {
  test("searchTerm reads the pattern of grep, rg, git grep and find -name", () => {
    expect(searchTerm('grep -rn "Foo" src')).toBe("Foo");
    expect(searchTerm("rg -t cs CUPrescription")).toBe("CUPrescription");
    expect(searchTerm("git grep -n 'M02F00720'")).toBe("M02F00720");
    expect(searchTerm("find . -name '*Prescription*.cs'")).toBe("Prescription");
    expect(searchTerm("cat x | grep Foo")).toBe("Foo");
    expect(searchTerm("grep -e Barista -n src/a.cs")).toBe("Barista");
    expect(searchTerm("grep -A 3 -i Handler src")).toBe("Handler");
    expect(searchTerm("ls -la")).toBeNull();
    expect(searchTerm("echo grep")).toBeNull();
  });

  test("a regex pattern yields its longest literal part", () => {
    expect(searchTerm("grep -E 'get(User|Role)ByIdentity\\(' src")).toBe("ByIdentity");
    expect(searchTerm("rg 'class\\s+CUPrescription\\b'")).toBe("CUPrescription");
    expect(searchTerm("grep '^[a-z]+$' x")).toBeNull();
    expect(searchTerm("grep 'ab' x")).toBeNull();
    expect(searchTerm("grep -rn '\\d+' .")).toBeNull();
  });
});

describe("hintForName", () => {
  test("hint for a symbol name lists callers, callees and flows with file and line", () => {
    const h = ask("CUPrescription")!;
    expect(h.name).toBe("CUPrescription");
    expect(h.callees.some((c) => /CUPrescriptionHandler\.Handle \(HIS\.Server\/Features\/Command\/M02\/M02F00720Commands\.cs:\d+\)/.test(c))).toBe(true);
    expect(h.flows.some((f) => /cuprescription.* \(HIS\.API\/Controllers\/M02\/M02F00720Controller\.cs:\d+\)/.test(f))).toBe(true);
    const save = ask("Save")!;
    expect(save.callers.some((c) => /Handle \(.*M02F00720Commands\.cs:\d+\)/.test(c))).toBe(true);
    for (const list of [h.callers, h.callees, h.flows]) expect(list.length).toBeLessThanOrEqual(5);
  });

  test("an unknown name returns null", () => {
    expect(ask("NoSuchThing")).toBeNull();
    expect(hintForName(db, user, { project: "nope", repo: his.repo, name: "CUPrescription" })).toBeNull();
    expect(hintForName(db, user, { project: "his", repo: "other", name: "CUPrescription" })).toBeNull();
  });
});

describe("GET /api/hint", () => {
  const get = (path: string, auth = true) =>
    createApp({ db, dataDir }).request(path, auth ? { headers: { authorization: `Bearer ${token}` } } : {});
  const q = (name: string) => `/api/hint?kind=name&project=his&repo=${encodeURIComponent(his.repo)}&q=${encodeURIComponent(name)}`;

  test("the hint endpoint needs a token", async () => {
    expect((await get(q("CUPrescription"), false)).status).toBe(401);
    const res = await get(q("CUPrescription")); // any signed-in role, a BA too
    expect(res.status).toBe(200);
    expect((await res.json()).name).toBe("CUPrescription");
    expect((await get(q("NoSuchThing"))).status).toBe(404);
    expect((await get(q("CUPrescription").replace("kind=name", "kind=x"))).status).toBe(422);
  });
});
