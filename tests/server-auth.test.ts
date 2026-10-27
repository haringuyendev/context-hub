import { describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openDb } from "../src/db";
import { createUser, revokeUser, authenticate, requireRole, HttpError } from "../src/auth";

const ROOT = join(import.meta.dir, "..");

describe("auth", () => {
  test("createUser issues ch_ token of length 35 and authenticate resolves role", () => {
    const db = openDb(":memory:");
    const { token } = createUser(db, "linh", "ba");
    expect(token.startsWith("ch_")).toBe(true);
    expect(token).toHaveLength(35);
    expect(/^ch_[A-Za-z0-9]{32}$/.test(token)).toBe(true);
    const u = authenticate(db, token);
    expect(u?.name).toBe("linh");
    expect(u?.role).toBe("ba");
    expect(typeof u?.id).toBe("number");
  });

  test("accepts a Bearer header value", () => {
    const db = openDb(":memory:");
    const { token } = createUser(db, "linh", "ba");
    expect(authenticate(db, `Bearer ${token}`)?.name).toBe("linh");
  });

  test("unknown, empty, malformed tokens give null", () => {
    const db = openDb(":memory:");
    createUser(db, "linh", "ba");
    expect(authenticate(db, "ch_" + "a".repeat(32))).toBeNull();
    expect(authenticate(db, "")).toBeNull();
    expect(authenticate(db, "Bearer ")).toBeNull();
    expect(authenticate(db, "Basic abc")).toBeNull();
  });

  test("token is stored only as sha256 hex hash", () => {
    const db = openDb(":memory:");
    const { token } = createUser(db, "linh", "ba");
    const row = db.query("SELECT token_hash FROM users WHERE name='linh'").get() as { token_hash: string };
    expect(row.token_hash).toMatch(/^[0-9a-f]{64}$/);
    expect(row.token_hash).not.toContain(token);
  });

  test("revoked user cannot authenticate", () => {
    const db = openDb(":memory:");
    const { token } = createUser(db, "linh", "ba");
    revokeUser(db, "linh");
    expect(authenticate(db, token)).toBeNull();
  });

  test("duplicate user and bad role throw, revoke unknown throws", () => {
    const db = openDb(":memory:");
    createUser(db, "linh", "ba");
    expect(() => createUser(db, "linh", "dev")).toThrow();
    expect(() => createUser(db, "x", "boss" as any)).toThrow();
    expect(() => revokeUser(db, "nobody")).toThrow();
  });

  test("two users get different tokens", () => {
    const db = openDb(":memory:");
    expect(createUser(db, "a", "dev").token).not.toBe(createUser(db, "b", "dev").token);
  });

  test("requireRole throws 403 with exact message", () => {
    const user = { id: 1, name: "linh", role: "ba" as const };
    let err: unknown;
    try { requireRole(user, "dev"); } catch (e) { err = e; }
    expect(err).toBeInstanceOf(HttpError);
    expect((err as HttpError).status).toBe(403);
    expect((err as HttpError).message).toBe("role ba không được phép");
    expect(() => requireRole(user, "dev", "ba")).not.toThrow();
  });
});

describe("hub-admin CLI", () => {
  function run(dir: string, ...args: string[]) {
    const p = Bun.spawnSync(["bun", join(ROOT, "src/admin.ts"), ...args], {
      env: { ...process.env, CTXHUB_DATA: dir },
      cwd: dir,
    });
    return { code: p.exitCode, out: p.stdout.toString(), err: p.stderr.toString() };
  }

  test("user add prints token once, list hides it, duplicates exit 1, revoke marks", () => {
    const dir = mkdtempSync(join(tmpdir(), "hubadmin-"));
    try {
      const add = run(dir, "user", "add", "linh", "--role", "ba");
      expect(add.code).toBe(0);
      const m = add.out.match(/^token: (ch_[A-Za-z0-9]{32})$/m);
      expect(m).not.toBeNull();
      expect(existsSync(join(dir, "hub.sqlite"))).toBe(true);

      const dup = run(dir, "user", "add", "linh", "--role", "dev");
      expect(dup.code).toBe(1);
      expect(dup.err).toContain("linh");

      const list = run(dir, "user", "list");
      expect(list.code).toBe(0);
      expect(list.out).toContain("linh");
      expect(list.out).toContain("ba");
      expect(list.out).not.toContain(m![1]);
      expect(list.out).not.toContain("revoked");

      expect(run(dir, "user", "revoke", "linh").code).toBe(0);
      expect(run(dir, "user", "list").out).toContain("revoked");
      expect(run(dir, "user", "revoke", "ghost").code).toBe(1);
      expect(run(dir, "user", "add", "x", "--role", "boss").code).toBe(1);
    } finally { rmSync(dir, { recursive: true, force: true }); }
  });

  test("project add and duplicate slug exits 1", () => {
    const dir = mkdtempSync(join(tmpdir(), "hubadmin-"));
    try {
      expect(run(dir, "project", "add", "his", "HIS Server", "--default-branch", "main").code).toBe(0);
      const dup = run(dir, "project", "add", "his", "Other", "--default-branch", "main");
      expect(dup.code).toBe(1);
      expect(dup.err).toContain("his");
    } finally { rmSync(dir, { recursive: true, force: true }); }
  });
});
