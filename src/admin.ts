#!/usr/bin/env bun
import { userInfo } from "node:os";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { configDir, tokenFile } from "../engine/submit.ts";
import { openDb } from "./db";
import { allowRunTool, claudeSettingsPath } from "./allow-run-tool";
import { AlreadyInitialized, backup, initLocal, restore } from "./local";
import { listRepos } from "./repos";
import { deleteSubmission } from "./submissions";
import { createUser, revokeUser, type AuthUser, type Role } from "./auth";
import { scrubToolLog } from "./toollog";
import { acceptCandidate, listCandidates, rejectCandidate, type CandidateState } from "./candidates";
import { usageStats } from "./usage";
import { KNOWLEDGE_KINDS, type KnowledgeKind } from "./knowledge";

const USAGE = `hub-admin
  user add <name> --role ba|dev|admin
  user revoke <name>
  user list
  submission list <project-slug>
  submission delete <id>
  project add <slug> <name> --default-branch <b>
  repo list
  candidate list <project-slug> [--state pending|accepted|rejected]
  candidate accept <id> --project <slug> --as <user> --kind decision|convention|fact|guide --title <t>
  candidate reject <id> --project <slug> --as <user>
  log scrub [--dry-run]
  stats [--days N]
  init [--owner <name>] [--port <n>]
  backup <file>
  restore <file> [--owner <name>] [--port <n>]`;

function fail(msg: string): never {
  console.error(msg);
  process.exit(1);
}

const { positionals, values } = parseArgs({
  args: Bun.argv.slice(2),
  allowPositionals: true,
  options: { days: { type: "string" }, role: { type: "string" }, "default-branch": { type: "string" }, owner: { type: "string" }, port: { type: "string" }, kind: { type: "string" }, project: { type: "string" }, as: { type: "string" }, title: { type: "string" }, state: { type: "string" }, "dry-run": { type: "boolean" } },
});

const [group, action, ...rest] = positionals;
const dataDir = process.env.CTXHUB_DATA ?? "./data";
const installDir = join(import.meta.dir, "..");

function portOption(): number | undefined {
  if (values.port === undefined) return undefined;
  const port = Number(values.port);
  if (!Number.isInteger(port) || port < 1 || port > 65535) fail("--port phải là số nguyên từ 1 đến 65535");
  return port;
}

/** `init`, `backup` and `restore` manage the data directory itself, so they run before any db is opened. */
async function runLocal(): Promise<void> {
  if (group === "init" && positionals.length === 1) {
    const owner = values.owner ?? userInfo().username;
    const port = portOption();
    let fresh = true;
    try {
      initLocal({ dataDir, owner, port, installDir });
      console.log(`đã khởi tạo hub trong ${resolve(dataDir)}, admin ${owner}`);
      console.log(`token của ${owner} ghi vào ${tokenFile()} (quyền 0600); cấu hình ở ${join(configDir(), "config.json")}`);
    } catch (e) {
      if (!(e instanceof AlreadyInitialized)) throw e;
      fresh = false; // a re-run still brings the tool permissions up to date (e.g. after the plugin was renamed)
      console.log(`${e.message}: giữ nguyên hub và token, chỉ cập nhật quyền cho các tool hub`);
    }
    const settingsPath = claudeSettingsPath();
    const allowed = allowRunTool(settingsPath);
    console.log(
      allowed === "added" ? `đã cho phép 5 tool (hub_find_output, hub_resume, hub_stats, hub_doctor, hub_index) trong ${settingsPath} (bản cũ: ${settingsPath}.bak-ctxhub)`
        : allowed === "present" ? `5 tool đã được cho phép từ trước trong ${settingsPath}`
        : `chưa cho phép 5 tool: ${settingsPath} không đọc được hoặc sai kiểu, đã giữ nguyên; tự thêm 5 tool này vào permissions.allow`,
    );
    console.log("hub_exec, hub_batch, hub_fetch, hub_purge không được cho phép sẵn: Claude Code sẽ hỏi xác nhận mỗi lần chạy, như các tool chạy lệnh khác");
    if (fresh) console.log(`chạy server: HOST=127.0.0.1 PORT=${port ?? 7777} CTXHUB_DATA=${resolve(dataDir)} bun ${join(installDir, "src", "server.ts")}`);
  } else if (group === "backup" && positionals.length === 2) {
    await backup(dataDir, action!);
    console.log(`đã sao lưu ${resolve(dataDir)} vào ${resolve(action!)} (quyền 0600)`);
  } else if (group === "restore" && positionals.length === 2) {
    const { owner } = await restore(action!, { dataDir, owner: values.owner, port: portOption(), installDir });
    console.log(`đã khôi phục vào ${resolve(dataDir)}; token mới của ${owner} ghi vào ${tokenFile()} (quyền 0600)`);
    console.log("token cũ không còn dùng được; token, .ctxhub/ của từng repo và hook git không nằm trong file sao lưu");
  } else {
    fail(USAGE);
  }
}

if (group === "init" || group === "backup" || group === "restore") {
  try {
    await runLocal();
  } catch (e) {
    fail(e instanceof Error ? e.message : String(e));
  }
  process.exit(0);
}

const db = openDb(join(dataDir, "hub.sqlite"));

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
  } else if (group === "candidate" && action === "list" && rest.length === 1) {
    const project = db.query("SELECT id FROM projects WHERE slug = ?").get(rest[0]) as { id: number } | null;
    if (!project) fail(`project ${rest[0]} không tồn tại`);
    const state = values.state;
    if (state !== undefined && state !== "pending" && state !== "accepted" && state !== "rejected") fail("--state phải là pending, accepted hoặc rejected");
    for (const c of listCandidates(db, project.id, state as CandidateState | undefined)) {
      console.log([c.id, c.state, c.repo, c.session_id, c.text.replace(/\s+/g, " ").slice(0, 120)].join("\t"));
    }
  } else if (group === "candidate" && (action === "accept" || action === "reject") && rest.length === 1) {
    if (!/^\d+$/.test(rest[0])) fail("id phải là số nguyên");
    const projectSlug = values.project;
    if (!projectSlug) fail("thiếu --project <slug>");
    if (!db.query("SELECT 1 FROM projects WHERE slug = ?").get(projectSlug)) fail(`project ${projectSlug} không tồn tại`);
    const asName = values.as;
    if (!asName) fail("thiếu --as <user> (admin hoặc dev đang duyệt)");
    const actor = db.query("SELECT id, name, role FROM users WHERE name = ? AND role IN ('admin', 'dev') AND revoked_at IS NULL").get(asName) as AuthUser | null;
    if (!actor) fail(`--as ${asName}: không phải admin hoặc dev còn hiệu lực`);
    if (action === "reject") {
      rejectCandidate(db, actor, projectSlug, Number(rest[0]));
      console.log(`ứng viên ${rest[0]} đã bị từ chối bởi ${actor.name}`);
    } else {
      const kind = values.kind;
      if (!kind || !(KNOWLEDGE_KINDS as readonly string[]).includes(kind)) fail("--kind phải là decision, convention, fact hoặc guide");
      if (!values.title) fail("thiếu --title <t>");
      const key = acceptCandidate(db, dataDir, actor, projectSlug, Number(rest[0]), kind as KnowledgeKind, values.title, { agent: "admin-cli" });
      console.log(`ứng viên ${rest[0]} thành mục tri thức ${key} (duyệt bởi ${actor.name})`);
    }
  } else if (group === "repo" && action === "list" && rest.length === 0) {
    for (const r of listRepos(db)) console.log([r.project, r.repo, r.origin, r.conventions, r.default_branch].join("\t"));
  } else if (group === "log" && action === "scrub" && rest.length === 0) {
    const dryRun = values["dry-run"] === true;
    const r = scrubToolLog(db, { dryRun });
    console.log(`đã xem ${r.examined} dòng tool_log`);
    console.log(dryRun ? `sẽ viết lại ${r.rewritten} dòng (--dry-run: chưa ghi gì)` : `đã viết lại ${r.rewritten} dòng`);
  } else if (group === "stats" && action === undefined) {
    const days = values.days === undefined ? 30 : Number(values.days);
    if (!Number.isInteger(days) || days < 1) fail("--days phải là số nguyên dương");
    const s = usageStats(db, days);
    console.log(`${days} ngày gần nhất`);
    console.log(`calls\t${s.calls}`);
    console.log(`served\t${s.served} byte`);
    console.log(`source\t${s.source} byte`);
    console.log(`saved_ratio\t${(s.saved_ratio * 100).toFixed(1)}%`);
    console.log(`reuse\t${s.reuse}`);
    for (const [tool, n] of Object.entries(s.by_tool)) console.log(`tool ${tool}\t${n}`);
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
