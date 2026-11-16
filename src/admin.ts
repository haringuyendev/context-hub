#!/usr/bin/env bun
import { join } from "node:path";
import { parseArgs } from "node:util";
import { openDb } from "./db";
import { deleteSubmission } from "./submissions";
import { createUser, revokeUser, type Role } from "./auth";

const USAGE = `hub-admin
  user add <name> --role ba|dev|admin
  user revoke <name>
  user list
  submission list <project-slug>
  submission delete <id>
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
  } else if (group === "submission" && action === "list" && rest.length === 1) {
    const project = db.query("SELECT id FROM projects WHERE slug = ?").get(rest[0]) as { id: number } | null;
    if (!project) fail(`project ${rest[0]} không tồn tại`);
    const rows = db.query(
      `SELECT s.id, s.kind, s.created_at, u.name AS submitter, s.repo, s.branch, s."commit" AS "commit"
       FROM submissions s LEFT JOIN users u ON u.id = s.submitter_id WHERE s.project_id = ? ORDER BY s.id DESC`,
    ).all(project.id) as { id: number; kind: string; created_at: string; submitter: string | null; repo: string; branch: string; commit: string }[];
    for (const s of rows) {
      const repo = s.repo ? `${s.repo}@${s.branch}` : "";
      console.log([s.id, s.kind, s.created_at, s.submitter ?? "", repo, s.commit.slice(0, 7)].join("  ").trimEnd());
    }
  } else if (group === "submission" && action === "delete" && rest.length === 1) {
    if (!/^\d+$/.test(rest[0])) fail("id phải là số nguyên");
    const id = Number(rest[0]);
    const row = db.query("SELECT repo, branch FROM submissions WHERE id = ?").get(id) as { repo: string; branch: string } | null;
    const r = deleteSubmission(db, process.env.CTXHUB_DATA ?? "./data", id);
    console.log(`deleted submission ${id} (${r.kind}, project ${r.project})`);
    if (r.clearedRepoState) console.log(`repo state cleared for ${row!.repo}@${row!.branch}; the next submission is treated as first`);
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
