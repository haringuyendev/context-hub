#!/usr/bin/env bun
import { join } from "node:path";
import { parseArgs } from "node:util";
import { openDb } from "./db";
import { createUser, revokeUser, type Role } from "./auth";

const USAGE = `hub-admin
  user add <name> --role ba|dev|admin
  user revoke <name>
  user list
  project add <slug> <name> --default-branch <b>`;

function fail(msg: string): never {
  console.error(msg);
  process.exit(1);
}

const { positionals, values } = parseArgs({
  args: Bun.argv.slice(2),
  allowPositionals: true,
  options: { role: { type: "string" }, "default-branch": { type: "string" } },
});

const [group, action, ...rest] = positionals;
const db = openDb(join(process.env.CTXHUB_DATA ?? "./data", "hub.sqlite"));

try {
  if (group === "user" && action === "add" && rest.length === 1) {
    const role = values.role;
    if (role !== "ba" && role !== "dev" && role !== "admin") fail("--role phải là ba, dev hoặc admin");
    const { token } = createUser(db, rest[0], role as Role);
    console.log(`user ${rest[0]} (${role}) đã tạo. Token chỉ hiện một lần:`);
    console.log(`token: ${token}`);
  } else if (group === "user" && action === "revoke" && rest.length === 1) {
    revokeUser(db, rest[0]);
    console.log(`user ${rest[0]} đã bị thu hồi`);
  } else if (group === "user" && action === "list" && rest.length === 0) {
    const rows = db.query("SELECT name, role, created_at, revoked_at FROM users ORDER BY id").all() as {
      name: string; role: string; created_at: string; revoked_at: string | null;
    }[];
    for (const u of rows) console.log([u.name, u.role, u.created_at, u.revoked_at ? "revoked" : ""].join("\t").trimEnd());
  } else if (group === "project" && action === "add" && rest.length === 2) {
    const branch = values["default-branch"];
    if (!branch) fail("thiếu --default-branch <b>");
    const [slug, name] = rest;
    if (db.query("SELECT 1 FROM projects WHERE slug = ?").get(slug)) fail(`project ${slug} đã tồn tại`);
    db.query("INSERT INTO projects(slug, name, default_branch) VALUES (?, ?, ?)").run(slug, name, branch);
    console.log(`project ${slug} đã tạo`);
  } else {
    fail(USAGE);
  }
} catch (e) {
  fail(e instanceof Error ? e.message : String(e));
}
