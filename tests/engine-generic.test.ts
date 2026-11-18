import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { buildIndex } from "../engine/build.ts";
import { loadConfig } from "../engine/config.ts";
import { workdirOf } from "../engine/cache.ts";

const FIXTURES = join(import.meta.dir, "fixtures");
const dirs: string[] = [];
const savedWorkdir = process.env.CTXHUB_WORKDIR;

async function git(cwd: string, ...args: string[]): Promise<void> {
  const p = Bun.spawn(["git", ...args], { cwd, stdout: "pipe", stderr: "pipe" });
  const [err, code] = await Promise.all([new Response(p.stderr).text(), p.exited]);
  if (code !== 0) throw new Error(`git ${args.join(" ")}: ${err}`);
}

function tempDir(): string {
  const dir = mkdtempSync(join(tmpdir(), "ctxhub-generic-"));
  dirs.push(dir);
  return dir;
}

async function fixtureRepo(name: string, ctxhubJson?: object): Promise<string> {
  const dir = tempDir();
  cpSync(join(FIXTURES, name), dir, { recursive: true, filter: (src) => basename(src) !== ".ctxhub" });
  if (ctxhubJson) writeFileSync(join(dir, "ctxhub.json"), JSON.stringify(ctxhubJson));
  await git(dir, "init", "-q", "-b", "main");
  await git(dir, "config", "user.name", "Tester");
  await git(dir, "config", "user.email", "t@example.com");
  await git(dir, "config", "commit.gpgsign", "false");
  await git(dir, "add", "-A");
  await git(dir, "commit", "-q", "-m", "chore: import");
  return dir;
}

function writeRepoJson(root: string, body: object): void {
  mkdirSync(workdirOf(root), { recursive: true });
  writeFileSync(join(workdirOf(root), "repo.json"), JSON.stringify(body));
}

beforeEach(() => {
  process.env.CTXHUB_WORKDIR = tempDir();
});

afterEach(() => {
  if (savedWorkdir === undefined) delete process.env.CTXHUB_WORKDIR;
  else process.env.CTXHUB_WORKDIR = savedWorkdir;
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

describe("generic conventions", () => {
  test("generic index lists files, commits and md chunks", async () => {
    const root = await fixtureRepo("mini-web");
    writeRepoJson(root, { conventions: "generic" });
    const { index } = await buildIndex(root, {});
    expect(index.conventions).toBe("generic");
    expect(index.files).toEqual(
      [
      "README.md", "app/api/patients/route.ts", "docs/guide.md", "prisma/schema.prisma", "src/api/his-client.ts", "src/app.ts",
      "src/broken.ts", "src/cart/total.test.ts", "src/cart/total.ts", "src/nest/orders.controller.ts", "src/nest/orders.module.ts",
      "src/routes/orders.ts", "src/server.ts", "src/services/order-service.ts", "tsconfig.json",
    ].sort(),
    );
    expect(index.symbols.length).toBe(0);
    expect(index.docs.length).toBeGreaterThanOrEqual(2);
    expect(index.docs.some((d) => d.file === "docs/guide.md")).toBe(true);
    expect(index.commits.length).toBeGreaterThanOrEqual(1);
  });

  test("generic skips excluded dirs", async () => {
    const root = await fixtureRepo("mini-web", { conventions: "generic" });
    mkdirSync(join(root, "dist"));
    writeFileSync(join(root, "dist", "out.js"), "console.log(1);\n");
    await git(root, "add", "-A");
    await git(root, "commit", "-q", "-m", "build output");
    const { index } = await buildIndex(root, {});
    expect(index.files).not.toContain("dist/out.js");
    expect(index.files).toContain("src/app.ts");
  });

  test("his-server index also lists files", async () => {
    const root = await fixtureRepo("mini-his");
    const { index } = await buildIndex(root, {});
    expect(index.files).toContain("HIS.Server/Service/M02/M02F00720Service.cs");
    expect([...index.files]).toEqual([...index.files].sort());
  });
});

describe("loadConfig", () => {
  test("repo.json supplies the config when ctxhub.json is absent", async () => {
    const root = await fixtureRepo("mini-web");
    writeRepoJson(root, { project: "medviet", repo: "mini-web", conventions: "generic", default_branch: "main" });
    const cfg = loadConfig(root);
    expect(cfg.conventions).toBe("generic");
    expect(cfg.project).toBe("medviet");
    expect(cfg.exclude).toContain("dist/**");
  });

  test("repo.json supplies server_url", async () => {
    const root = await fixtureRepo("mini-web");
    writeRepoJson(root, { server_url: "http://hub.example:8080" });
    expect(loadConfig(root).server_url).toBe("http://hub.example:8080");
    writeFileSync(join(root, "ctxhub.json"), JSON.stringify({ server_url: "http://own.example" }));
    expect(loadConfig(root).server_url).toBe("http://own.example");
  });

  test("ctxhub.json wins over repo.json", async () => {
    const root = await fixtureRepo("mini-web", { project: "mine", conventions: "his-server" });
    writeRepoJson(root, { project: "theirs", repo: "from-cache", conventions: "generic" });
    const cfg = loadConfig(root);
    expect(cfg.project).toBe("mine");
    expect(cfg.conventions).toBe("his-server");
    expect(cfg.repo).toBe("from-cache");
  });

  test("malformed repo.json is ignored", async () => {
    const root = await fixtureRepo("mini-web");
    mkdirSync(workdirOf(root), { recursive: true });
    writeFileSync(join(workdirOf(root), "repo.json"), "{ not json");
    expect(loadConfig(root).conventions).toBe("his-server");
    writeRepoJson(root, { conventions: "rails", project: 3 });
    expect(loadConfig(root).conventions).toBe("his-server");
  });

  test("unsupported conventions still throws", async () => {
    const root = await fixtureRepo("mini-web", { conventions: "rails" });
    expect(() => loadConfig(root)).toThrow('unsupported conventions "rails"');
  });
});
