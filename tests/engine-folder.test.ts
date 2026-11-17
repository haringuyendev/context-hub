import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createUser } from "../src/auth";
import { openDb } from "../src/db";
import { isValidIndex } from "../src/ingest-rows";
import { findRepoByPath, listRepos } from "../src/repos";
import { createApp } from "../src/server";
import { buildIndex } from "../engine/build";
import { FOLDER_EXCLUDE, GENERIC_EXCLUDE } from "../engine/config";
import { listFolderFiles } from "../engine/folder";

const CLI = resolve(import.meta.dir, "..", "engine", "cli.ts");

const dirs: string[] = [];
const tmp = (prefix: string) => {
  const d = mkdtempSync(join(tmpdir(), `ctxhub-${prefix}-`));
  dirs.push(d);
  return d;
};
const put = (root: string, rel: string, text = "x") => {
  mkdirSync(join(root, rel, ".."), { recursive: true });
  writeFileSync(join(root, rel), text);
};
const git = (cwd: string, ...args: string[]) => {
  const r = Bun.spawnSync(["git", ...args], { cwd, stdout: "pipe", stderr: "pipe" });
  if (r.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr.toString()}`);
  return r.stdout.toString().trim();
};
afterEach(() => {
  for (const d of dirs.splice(0)) {
    try { chmodSync(join(d, "locked"), 0o755); } catch { /* not there */ }
    rmSync(d, { recursive: true, force: true });
  }
});

describe("listFolderFiles", () => {
  test("listFolderFiles skips excluded entries, nested repos and stops at the cap", () => {
    const root = tmp("folder");
    put(root, "b.txt");
    put(root, "a.md", "# a");
    put(root, "sub dir/Tệp con.txt");
    put(root, ".env");
    put(root, "deep/.env.local");
    put(root, "node_modules/x/index.js");
    put(root, "keys/server.pem");
    put(root, ".ctxhub/repo.json");
    put(root, "nested/inner.txt");
    mkdirSync(join(root, "nested", ".git"));
    put(root, "wt/inner.txt");
    writeFileSync(join(root, "wt", ".git"), "gitdir: /elsewhere"); // a worktree has a .git file
    put(root, "keep/ok.txt");

    const files = listFolderFiles(root, FOLDER_EXCLUDE);
    expect(files).toEqual(["a.md", "b.txt", "keep/ok.txt", "sub dir/Tệp con.txt"]);
    expect(files).toEqual([...files].sort());

    for (let i = 0; i < 12; i++) put(root, `many/f${String(i).padStart(2, "0")}.txt`);
    expect(listFolderFiles(root, FOLDER_EXCLUDE, 5)).toHaveLength(5);
    expect(listFolderFiles(root, FOLDER_EXCLUDE, 100)).toHaveLength(16);
  });

  test("symlinks are neither listed nor followed, so a loop ends", () => {
    const root = tmp("folder");
    const outside = tmp("outside");
    put(outside, "secret.txt");
    put(root, "real/a.txt");
    symlinkSync(root, join(root, "real", "loop"));
    symlinkSync(outside, join(root, "link-out"));
    symlinkSync(join(outside, "secret.txt"), join(root, "link.txt"));
    expect(listFolderFiles(root, FOLDER_EXCLUDE)).toEqual(["real/a.txt"]);
  });

  test("an unreadable subfolder is skipped", () => {
    const root = tmp("folder");
    put(root, "ok.txt");
    put(root, "locked/hidden.txt");
    chmodSync(join(root, "locked"), 0o000);
    expect(listFolderFiles(root, FOLDER_EXCLUDE)).toContain("ok.txt");
  });

  test("the folder excludes cover the generic ones and the workdir", () => {
    for (const p of GENERIC_EXCLUDE) expect(FOLDER_EXCLUDE).toContain(p);
    expect(FOLDER_EXCLUDE).toContain(".ctxhub/**");
  });
});

describe("a folder index", () => {
  test("a folder index has files and markdown docs and no commits", async () => {
    const root = tmp("folder");
    put(root, "readme.md", "# Quy trình\n\nBước một.\npassword = hunter2hunter2\n");
    put(root, "src/a.txt");
    put(root, ".env", "TOKEN=abc");
    put(root, "cert.pem", "-----BEGIN-----");
    put(root, "ctxhub.json", JSON.stringify({ conventions: "folder", project: "medviet", exclude: FOLDER_EXCLUDE }));

    // no git process may start: a fake git on PATH records every call
    const bin = tmp("bin");
    const calls = join(bin, "calls.log");
    writeFileSync(join(bin, "git"), `#!/bin/sh\necho "$@" >> '${calls}'\nexit 1\n`, { mode: 0o755 });
    const path = process.env.PATH;
    process.env.PATH = `${bin}:${path}`;
    let built;
    try {
      built = await buildIndex(root, { full: true });
    } finally {
      process.env.PATH = path;
    }
    expect(existsSync(calls)).toBe(false);

    const { index } = built;
    expect(index).toMatchObject({ branch: "", commit: "", ancestors: [], commits: [] });
    expect(index.files).toEqual(["ctxhub.json", "readme.md", "src/a.txt"]);
    expect(index.docs.length).toBeGreaterThan(0);
    expect(index.docs.every((d) => d.loc.file === "readme.md")).toBe(true);
    expect(JSON.stringify(index)).not.toContain("hunter2hunter2");
    expect(JSON.stringify(index)).not.toContain(root);
  });
});

describe("index validation for a folder", () => {
  const base = { engine_version: "1.0.0", repo: "r", ancestors: [] as string[], files: [] as string[] };
  test("an empty branch and commit are valid only together and with no commits", () => {
    expect(isValidIndex({ ...base, branch: "", commit: "", commits: [] })).toBe(true);
    expect(isValidIndex({ ...base, branch: "", commit: "" })).toBe(true);
    expect(isValidIndex({ ...base, branch: "main", commit: "" })).toBe(false);
    expect(isValidIndex({ ...base, branch: "", commit: "abc123" })).toBe(false);
    expect(isValidIndex({ ...base, branch: "", commit: "", commits: [{ hash: "a", date: "d", author: "x", message: "m", files: [], features: [], tickets: [], loc: { file: "git:a", line: 1 } }] })).toBe(false);
    expect(isValidIndex({ ...base, branch: "main", commit: "abc123", commits: [] })).toBe(true);
    expect(isValidIndex({ ...base, repo: "", branch: "", commit: "" })).toBe(false);
  });
});

describe("ctxhub-index enroll of a folder", () => {
  let db: ReturnType<typeof openDb>;
  let server: ReturnType<typeof Bun.serve>;
  let configDir: string;
  beforeEach(() => {
    db = openDb(":memory:");
    const token = createUser(db, "owner", "admin").token;
    server = Bun.serve({ port: 0, fetch: createApp({ db, dataDir: tmp("data") }).fetch });
    configDir = tmp("cfg");
    writeFileSync(join(configDir, "config.json"), JSON.stringify({ server_url: `http://127.0.0.1:${server.port}`, mode: "local", install_dir: "/nonexistent" }));
    writeFileSync(join(configDir, "token"), token);
  });
  afterEach(() => server.stop(true));

  async function enroll(args: string[]) {
    const env: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: configDir, CTXHUB_WORKDIR: "" };
    delete env.CTXHUB_TOKEN;
    delete env.CTXHUB_URL;
    const proc = Bun.spawn(["bun", CLI, "enroll", ...args], { env: env as Record<string, string>, stdout: "pipe", stderr: "pipe", stdin: "ignore" });
    const [stdout, stderr, code] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text(), proc.exited]);
    return { stdout, stderr, code };
  }

  test("enroll registers a non-git folder with the folder convention", async () => {
    const root = join(tmp("scan"), "Thư mục tài liệu");
    put(root, "a.md", "# a");
    const real = realpathSync.native(root);
    const r = await enroll(["--project", "medviet", "--repo", root + "/"]);
    expect(r.stderr).toBe("");
    expect(r.code).toBe(0);
    expect(r.stdout).toContain("folder");
    expect(findRepoByPath(db, real)).toMatchObject({
      project: "medviet", repo: "Thư mục tài liệu", origin: "", local_path: real, conventions: "folder", exclude: FOLDER_EXCLUDE,
    });
    const cached = JSON.parse(readFileSync(join(root, ".ctxhub", "repo.json"), "utf8"));
    expect(cached).toMatchObject({ repo: "Thư mục tài liệu", local_path: real, conventions: "folder" });
    expect(existsSync(join(root, ".git"))).toBe(false); // no git repo was made or touched
    expect((await enroll(["--project", "medviet", "--repo", root])).stdout).toContain("cập nhật");
    expect((await enroll(["--project", "medviet", "--repo", root, "--conventions", "generic"])).code).toBe(1); // a folder is always "folder"
  });

  test("a folder inside a git repo is refused and nothing is written", async () => {
    const top = tmp("top");
    git(top, "init", "-q", "-b", "main");
    put(top, "sub/a.md", "# a");
    const r = await enroll(["--project", "medviet", "--repo", join(top, "sub")]);
    expect(r.code).toBe(1);
    expect(r.stderr).toContain("thư mục nằm trong repo git");
    expect(r.stderr).toContain(realpathSync.native(top));
    expect(listRepos(db)).toHaveLength(0);
    expect(existsSync(join(top, "sub", ".ctxhub"))).toBe(false);
    expect(existsSync(join(top, ".ctxhub"))).toBe(false);
  });

  test("a path to a missing folder is an error", async () => {
    const r = await enroll(["--project", "medviet", "--repo", join(tmp("scan"), "nope")]);
    expect(r.code).toBe(1);
    expect(listRepos(db)).toHaveLength(0);
  });

  test("--all does not enrol a folder without git", async () => {
    const parent = tmp("scan");
    put(parent, "plain/a.md");
    const r = await enroll(["--project", "medviet", "--all", parent]);
    expect(r.code).toBe(1);
    expect(listRepos(db)).toHaveLength(0);
  });

  test("a differently-cased path to the same folder is the same repo", async () => {
    const root = join(tmp("scan"), "MixedCase");
    put(root, "a.md");
    const swapped = root.replace("MixedCase", "mixedcase");
    if (!existsSync(swapped)) return; // a case-sensitive filesystem: two names are two folders
    expect((await enroll(["--project", "medviet", "--repo", root])).code).toBe(0);
    const again = await enroll(["--project", "medviet", "--repo", swapped]);
    expect(again.code).toBe(0);
    expect(again.stdout).toContain("cập nhật");
    expect(listRepos(db)).toHaveLength(1);
  });
});
