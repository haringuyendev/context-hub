import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { openDb } from "../src/db";

const ROOT = resolve(import.meta.dir, "..");
let dir: string;
let dataDir: string;

const SECRETS = ["SECRET-DOING", "SECRET-TEXT", "SECRET-SUMMARY", "SECRET-RAW"];
const sections = { doing: "SECRET-DOING", next: "-" };
const OLD_ROWS: [string, string][] = [
  ["hub_note", JSON.stringify({ project: "his", repo: "his-server", sections })],
  ["hub_submit", JSON.stringify({ kind: "session-note", project: "his", text: "SECRET-TEXT", summary: "SECRET-SUMMARY" })],
  ["hub_search", JSON.stringify({ query: "tìm kiếm", project: "his" })],
  ["hub_note", JSON.stringify({ project: "his", sections: { bytes: 5 }, note: { bytes: 7 } })], // already the current shape
  ["hub_submit", "not json SECRET-RAW"],
];

function seed(): void {
  const db = openDb(join(dataDir, "hub.sqlite"));
  const insert = db.query("INSERT INTO tool_log(tool, args_json, result_count) VALUES (?, ?, 1)");
  for (const [tool, args] of OLD_ROWS) insert.run(tool, args);
  db.close();
}

function rows(): { tool: string; args_json: string }[] {
  const db = openDb(join(dataDir, "hub.sqlite"));
  try {
    return db.query("SELECT tool, args_json FROM tool_log ORDER BY id").all() as { tool: string; args_json: string }[];
  } finally {
    db.close();
  }
}

function scrub(...flags: string[]): { code: number; out: string } {
  const r = Bun.spawnSync(["bun", join(ROOT, "src", "admin.ts"), "log", "scrub", ...flags], {
    env: { ...process.env, CTXHUB_DATA: dataDir }, stdout: "pipe", stderr: "pipe", cwd: dir,
  });
  return { code: r.exitCode, out: r.stdout.toString() + r.stderr.toString() };
}

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "ctxhub-logscrub-"));
  dataDir = join(dir, "data");
  seed();
});
afterEach(() => rmSync(dir, { recursive: true, force: true }));

describe("admin log scrub", () => {
  test("log scrub replaces raw argument text in old rows with sizes and leaves current rows untouched", () => {
    const before = rows();
    const r = scrub();
    expect(r.code).toBe(0);
    const after = rows();
    expect(JSON.parse(after[0]!.args_json)).toEqual({
      project: "his", repo: "his-server", sections: { bytes: Buffer.byteLength(JSON.stringify(sections)) },
    });
    expect(JSON.parse(after[1]!.args_json)).toEqual({
      kind: "session-note", project: "his", text: { bytes: 11 }, summary: { bytes: 14 },
    });
    expect(after[2]).toEqual({ ...before[2]!, args_json: JSON.stringify({ query: { bytes: 11 }, project: "his" }) });
    expect(after[3]).toEqual(before[3]!);
    expect(JSON.parse(after[4]!.args_json)).toEqual({ bytes: Buffer.byteLength("not json SECRET-RAW") });
    expect(after.map((a) => a.tool)).toEqual(before.map((b) => b.tool));
    for (const s of SECRETS) expect(JSON.stringify(after)).not.toContain(s);
  });

  test("log scrub --dry-run reports and changes nothing", () => {
    const before = rows();
    const r = scrub("--dry-run");
    expect(r.code).toBe(0);
    expect(r.out).toMatch(/5 dòng/);
    expect(r.out).toMatch(/4 dòng/);
    expect(rows()).toEqual(before);
  });

  test("a second scrub rewrites nothing", () => {
    scrub();
    const once = rows();
    const second = scrub();
    expect(second.code).toBe(0);
    expect(second.out).toMatch(/viết lại 0 dòng/);
    expect(rows()).toEqual(once);
  });

  test("the scrub output contains no argument text", () => {
    for (const flags of [[], ["--dry-run"], []]) {
      const r = scrub(...flags);
      expect(r.code).toBe(0);
      for (const s of SECRETS) expect(r.out).not.toContain(s);
      expect(r.out).not.toContain("tìm kiếm");
    }
  });
});
