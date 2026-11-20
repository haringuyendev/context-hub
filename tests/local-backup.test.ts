import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { Database } from "bun:sqlite";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, symlinkSync, truncateSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { authenticate, createUser, rotateToken } from "../src/auth";
import { openDb } from "../src/db";
import type * as PluginConfig from "../plugin/core/config";
import { backup, initLocal, restore, type HubConfig } from "../src/local";
import { getSource, timeline } from "../src/queries";
import { createApp } from "../src/server";

// Compile-time drift guard (checked by `bunx tsc --noEmit`): src/ declares HubConfig again because it may not import plugin/.
type Same<A, B> = (<T>() => T extends A ? 1 : 2) extends (<T>() => T extends B ? 1 : 2) ? true : false;
const sameHubConfig: Same<PluginConfig.HubConfig, HubConfig> = true;
void sameHubConfig;

const ROOT = resolve(import.meta.dir, "..");
const HOOK = join(ROOT, "plugin", "hooks", "hook.ts");
const ORIGIN = "git@example.com:org/his.git";
const ENV_KEYS = ["CTXHUB_CONFIG_DIR", "CTXHUB_WORKDIR", "CTXHUB_TOKEN", "CTXHUB_URL"] as const;

const saved: Record<string, string | undefined> = {};
const dirs: string[] = [];
const servers: ReturnType<typeof Bun.serve>[] = [];
const dbs: ReturnType<typeof openDb>[] = [];
let configDir: string;

const tmp = (prefix: string) => {
  const d = mkdtempSync(join(tmpdir(), `ctxhub-${prefix}-`));
  dirs.push(d);
  return d;
};
const git = (cwd: string, ...args: string[]) => {
  const r = Bun.spawnSync(["git", ...args], { cwd, stdout: "pipe", stderr: "pipe" });
  if (r.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr.toString()}`);
  return r.stdout.toString().trim();
};
const mode = (file: string) => statSync(file).mode & 0o777;

beforeEach(() => {
  for (const k of ENV_KEYS) saved[k] = process.env[k];
  configDir = tmp("cfg");
  process.env.CTXHUB_CONFIG_DIR = configDir;
  delete process.env.CTXHUB_TOKEN;
  delete process.env.CTXHUB_URL;
});
afterEach(() => {
  for (const s of servers.splice(0)) s.stop(true);
  for (const d of dbs.splice(0)) d.close();
  for (const k of ENV_KEYS) {
    if (saved[k] === undefined) delete process.env[k];
    else process.env[k] = saved[k];
  }
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

/** A hub on this machine in a directory whose name has a space, served by a real server that keeps the db open. */
function startHub(port = 7777) {
  const dataDir = join(tmp("hub"), "hub data");
  const { token } = initLocal({ dataDir, owner: "hai", port, installDir: "/nonexistent" });
  const db = openDb(join(dataDir, "hub.sqlite"));
  dbs.push(db);
  const server = Bun.serve({ port: 0, fetch: createApp({ db, dataDir }).fetch });
  servers.push(server);
  const url = `http://127.0.0.1:${server.port}`;
  const call = async (path: string, body: unknown, bearer = token) => {
    const res = await fetch(url + path, { method: "POST", headers: { authorization: `Bearer ${bearer}`, "content-type": "application/json" }, body: JSON.stringify(body) });
    if (!res.ok) throw new Error(`${path}: ${res.status}`);
    return res.json();
  };
  const enrol = () => call("/api/repos", { project: "medviet", repo: "his", origin: ORIGIN, conventions: "his-server", default_branch: "main", exclude: [] });
  const note = (n: number) => call("/api/note", {
    project: "medviet", repo: "his", branch: "main", commit: "c1", session_id: `sess-${n}`, auto: false, dirty: false,
    refs: { files: [], symbols: [], features: [], tickets: [] },
    sections: { doing: `Đang làm dở số ${n}`, done: "xong", decisions: "", abandoned: "", pointers: "", next: `Bước tiếp theo số ${n}` },
  });
  return { dataDir, token, db, server, url, enrol, note };
}

const emptyTarget = () => join(tmp("new"), "restored hub");

describe("local hub", () => {
  test("init creates an admin, config.json and a 0600 token", () => {
    const dataDir = join(tmp("hub"), "hub data");
    const { token } = initLocal({ dataDir, owner: "hai", installDir: "/opt/ctxhub" });
    const db = openDb(join(dataDir, "hub.sqlite"));
    dbs.push(db);
    expect(authenticate(db, token)).toMatchObject({ name: "hai", role: "admin" });
    expect(JSON.parse(readFileSync(join(configDir, "config.json"), "utf8"))).toEqual({
      server_url: "http://127.0.0.1:7777", mode: "local", data_dir: dataDir, install_dir: "/opt/ctxhub",
    });
    expect(readFileSync(join(configDir, "token"), "utf8").trim()).toBe(token);
    expect(mode(join(configDir, "token"))).toBe(0o600);
  });

  test("init uses the port it is given and refuses a hub that already has users", () => {
    const dataDir = join(tmp("hub"), "data");
    initLocal({ dataDir, owner: "hai", port: 7901, installDir: "/x" });
    expect(JSON.parse(readFileSync(join(configDir, "config.json"), "utf8")).server_url).toBe("http://127.0.0.1:7901");
    expect(() => initLocal({ dataDir, owner: "other", installDir: "/x" })).toThrow("đã khởi tạo");
  });

  test("rotateToken replaces the token and rejects an unknown user", () => {
    const db = openDb(":memory:");
    const old = createUser(db, "hai", "admin").token;
    const { token } = rotateToken(db, "hai");
    expect(authenticate(db, old)).toBeNull();
    expect(authenticate(db, token)?.name).toBe("hai");
    expect(() => rotateToken(db, "ghost")).toThrow("ghost");
  });
});

describe("backup and restore", () => {
  test("backup while the server is running restores every submission", async () => {
    const hub = startHub();
    await hub.enrol();
    for (const n of [1, 2, 3]) await hub.note(n);

    const file = join(tmp("bak"), "hub.tar.gz");
    await backup(hub.dataDir, file); // the server above still holds the db open

    const target = emptyTarget();
    await restore(file, { dataDir: target, installDir: "/nonexistent" });
    const db = openDb(join(target, "hub.sqlite"));
    dbs.push(db);
    const result = timeline(db, "medviet", {});
    if ("reason" in result) throw new Error(result.reason);
    expect(result.submissions).toHaveLength(3);
    for (const s of result.submissions) {
      const got = getSource(db, target, s.source);
      if ("reason" in got) throw new Error(got.reason);
      expect(got.text).toContain("Đang làm dở số");
      expect(existsSync(join(target, "submissions", String(s.id), "note.md"))).toBe(true);
    }
  });

  test("backup file has mode 0600", async () => {
    const hub = startHub();
    const file = join(tmp("bak"), "hub.tar.gz");
    await backup(hub.dataDir, file);
    expect(mode(file)).toBe(0o600);
    await backup(hub.dataDir, file); // overwriting keeps it private
    expect(mode(file)).toBe(0o600);
    expect(readdirSync(join(file, "..")).filter((f) => f.includes(".tmp"))).toEqual([]);
  });

  test("backup refuses a file inside the data directory", async () => {
    const hub = startHub();
    await expect(backup(hub.dataDir, join(hub.dataDir, "inside.tar.gz"))).rejects.toThrow("trong thư mục dữ liệu");
    expect(existsSync(join(hub.dataDir, "inside.tar.gz"))).toBe(false);
  });

  test("restore refuses a non-empty directory and writes nothing", async () => {
    const hub = startHub();
    const file = join(tmp("bak"), "hub.tar.gz");
    await backup(hub.dataDir, file);
    const before = readdirSync(configDir).sort();

    const target = emptyTarget();
    mkdirSync(target, { recursive: true });
    writeFileSync(join(target, "keep.txt"), "mine");
    await expect(restore(file, { dataDir: target, installDir: "/nonexistent" })).rejects.toThrow("không trống");
    expect(readdirSync(target)).toEqual(["keep.txt"]);
    expect(readFileSync(join(target, "keep.txt"), "utf8")).toBe("mine");
    expect(readdirSync(configDir).sort()).toEqual(before);
    expect(readdirSync(join(target, ".."))).toEqual(["restored hub"]); // no staging leftovers
  });

  test("restore into an existing empty directory works", async () => {
    const hub = startHub();
    const file = join(tmp("bak"), "hub.tar.gz");
    await backup(hub.dataDir, file);
    const target = emptyTarget();
    mkdirSync(target, { recursive: true });
    await restore(file, { dataDir: target, installDir: "/nonexistent" });
    expect(existsSync(join(target, "hub.sqlite"))).toBe(true);
  });

  test("restore issues a new working token and the old token no longer works", async () => {
    const hub = startHub();
    const file = join(tmp("bak"), "hub.tar.gz");
    await backup(hub.dataDir, file);

    const newConfig = tmp("cfg2");
    process.env.CTXHUB_CONFIG_DIR = newConfig;
    const target = emptyTarget();
    const r = await restore(file, { dataDir: target, port: 7902, installDir: "/opt/ctxhub" });
    expect(r.owner).toBe("hai");
    expect(r.token).not.toBe(hub.token);

    const db = openDb(join(target, "hub.sqlite"));
    dbs.push(db);
    expect(authenticate(db, hub.token)).toBeNull();
    expect(authenticate(db, r.token)).toMatchObject({ name: "hai", role: "admin" });
    expect(readFileSync(join(newConfig, "token"), "utf8").trim()).toBe(r.token);
    expect(mode(join(newConfig, "token"))).toBe(0o600);
    expect(JSON.parse(readFileSync(join(newConfig, "config.json"), "utf8"))).toEqual({
      server_url: "http://127.0.0.1:7902", mode: "local", data_dir: target, install_dir: "/opt/ctxhub",
    });
    // the original hub, still running, is untouched
    expect(authenticate(hub.db, hub.token)?.name).toBe("hai");
  });

  test("restore picks the earliest admin as owner unless one is named", async () => {
    const hub = startHub();
    createUser(hub.db, "second", "admin");
    createUser(hub.db, "dev1", "dev");
    const file = join(tmp("bak"), "hub.tar.gz");
    await backup(hub.dataDir, file);
    expect((await restore(file, { dataDir: emptyTarget(), installDir: "/x" })).owner).toBe("hai");
    expect((await restore(file, { dataDir: emptyTarget(), owner: "second", installDir: "/x" })).owner).toBe("second");
    await expect(restore(file, { dataDir: emptyTarget(), owner: "ghost", installDir: "/x" })).rejects.toThrow("ghost");
  });

  test("restore rejects a truncated or corrupt backup and leaves everything alone", async () => {
    const hub = startHub();
    await hub.enrol();
    for (const n of [1, 2, 3]) await hub.note(n);
    const good = join(tmp("bak"), "hub.tar.gz");
    await backup(hub.dataDir, good);
    const cut = join(tmp("bak"), "cut.tar.gz");
    writeFileSync(cut, readFileSync(good));
    truncateSync(cut, Math.floor(statSync(good).size / 2));
    const junk = join(tmp("bak"), "junk.tar.gz");
    writeFileSync(junk, "this is not an archive");

    const before = readdirSync(configDir).sort();
    for (const bad of [cut, junk]) {
      const target = emptyTarget();
      await expect(restore(bad, { dataDir: target, installDir: "/x" })).rejects.toThrow("sao lưu");
      expect(existsSync(target)).toBe(false);
      expect(readdirSync(join(target, ".."))).toEqual([]);
    }
    expect(readdirSync(configDir).sort()).toEqual(before);
  });

  test("restore refuses an archive that contains a symlink and writes nothing", async () => {
    const hub = startHub();
    const good = join(tmp("bak"), "hub.tar.gz");
    await backup(hub.dataDir, good);
    // victim: a real hub db outside the target that a followed link would modify
    const victim = join(tmp("victim"), "other.sqlite");
    const victimDb = new Database(victim, { create: true });
    victimDb.run("CREATE TABLE t(x)");
    victimDb.close();
    const before = readFileSync(victim);

    for (const member of ["hub.sqlite", "submissions/1/payload"]) {
      const stage = tmp("evil");
      const real = tmp("unpacked");
      await Bun.spawn(["tar", "-xzf", good, "-C", real]).exited;
      if (member === "hub.sqlite") rmSync(join(real, "hub.sqlite"));
      else mkdirSync(join(real, "submissions", "1"), { recursive: true });
      symlinkSync(victim, join(real, member));
      const evil = join(stage, "evil.tar.gz");
      await Bun.spawn(["tar", "-czf", evil, "-C", real, "hub.sqlite", "submissions"]).exited;

      const target = emptyTarget();
      const configBefore = readdirSync(configDir).sort();
      await expect(restore(evil, { dataDir: target, installDir: "/x" })).rejects.toThrow("sao lưu");
      expect(existsSync(target)).toBe(false);
      expect(readdirSync(join(target, ".."))).toEqual([]);
      expect(readdirSync(configDir).sort()).toEqual(configBefore);
      expect(readFileSync(victim).equals(before)).toBe(true);
    }
  });

  test("restore then session start works with an empty config dir", async () => {
    const hub = startHub();
    await hub.enrol();
    await hub.note(7);
    const file = join(tmp("bak"), "hub.tar.gz");
    await backup(hub.dataDir, file);

    // a new machine: nothing but the backup file; reserve a free port for the restored server
    const probe = Bun.serve({ port: 0, fetch: () => new Response("") });
    const port = probe.port;
    probe.stop(true);
    const newConfig = tmp("cfg-new");
    process.env.CTXHUB_CONFIG_DIR = newConfig;
    expect(readdirSync(newConfig)).toEqual([]);
    const target = emptyTarget();
    await restore(file, { dataDir: target, port, installDir: "/nonexistent" });
    const db = openDb(join(target, "hub.sqlite"));
    dbs.push(db);
    servers.push(Bun.serve({ port, fetch: createApp({ db, dataDir: target }).fetch }));

    // clone the repo that was enrolled on the old machine: its origin is all the new hub needs
    const source = tmp("source");
    git(source, "init", "-q", "-b", "main");
    git(source, "config", "user.email", "t@example.com");
    git(source, "config", "user.name", "T");
    writeFileSync(join(source, "a.txt"), "a");
    git(source, "add", "a.txt");
    git(source, "commit", "-q", "-m", "init");
    const clone = join(tmp("clone"), "his");
    git(source, "clone", "-q", source, clone);
    git(clone, "remote", "set-url", "origin", ORIGIN);

    const env: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: newConfig, CTXHUB_WORKDIR: tmp("work") };
    delete env.CTXHUB_TOKEN;
    const input = JSON.stringify({ session_id: "s1", cwd: clone, hook_event_name: "SessionStart", source: "startup" });
    const proc = Bun.spawn(["bun", HOOK, "--agent", "claude-code"], {
      env: env as Record<string, string>, stdin: new TextEncoder().encode(input), stdout: "pipe", stderr: "pipe",
    });
    const [stdout, code] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
    expect(code).toBe(0);
    const context = JSON.parse(stdout).hookSpecificOutput.additionalContext as string;
    expect(context).toContain("Đang làm dở số 7");
  });
});

describe("admin command line", () => {
  test("init, backup and restore run through bun src/admin.ts without a token on the screen", () => {
    const base = tmp("cli");
    const dataDir = join(base, "data dir");
    const file = join(base, "out.tar.gz");
    const target = join(base, "restored");
    const run = (args: string[], env: Record<string, string>) => {
      const r = Bun.spawnSync(["bun", join(ROOT, "src", "admin.ts"), ...args], {
        env: { ...process.env, CTXHUB_CONFIG_DIR: configDir, ...env }, stdout: "pipe", stderr: "pipe", cwd: base,
      });
      return { code: r.exitCode, out: r.stdout.toString() + r.stderr.toString() };
    };
    const init = run(["init", "--owner", "hai", "--port", "7903"], { CTXHUB_DATA: dataDir });
    expect(init.code).toBe(0);
    const token = readFileSync(join(configDir, "token"), "utf8").trim();
    expect(init.out).not.toContain(token);
    const list = run(["repo", "list"], { CTXHUB_DATA: dataDir });
    expect(list.code).toBe(0);
    expect(run(["backup", file], { CTXHUB_DATA: dataDir }).code).toBe(0);
    const restored = run(["restore", file], { CTXHUB_DATA: target });
    expect(restored.code).toBe(0);
    expect(restored.out).not.toContain(readFileSync(join(configDir, "token"), "utf8").trim());
    expect(run(["restore", file], { CTXHUB_DATA: target }).code).toBe(1); // target is no longer empty
  });
});
