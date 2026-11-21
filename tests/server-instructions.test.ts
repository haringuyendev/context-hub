import { afterEach, describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { RepoContext } from "../plugin/core/repo";
import { renderState } from "../plugin/core/render";
import { INSTRUCTIONS } from "../src/mcp";

const ROOT = join(import.meta.dir, "..");
const OLD_READ_TOOL = /hub_(projects|features|search|feature|symbol|impact|timeline|get|state|file)\b/;

describe("instructions", () => {
  test("INSTRUCTIONS is under 1280 bytes and says to call hub first", () => {
    expect(Buffer.byteLength(INSTRUCTIONS)).toBeLessThan(1280); // raised from 1024 for the feature/overview rule in change 2026-11-21-hub-fewer-turns
    expect(INSTRUCTIONS).toContain("Với câu hỏi về code hay việc cũ của repo đã ghi danh, gọi `hub` trước khi tự tìm.");
  });
});

const dirs: string[] = [];
afterEach(() => { for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true }); });

describe("instructions rules", () => {
  test("INSTRUCTIONS keeps the role and hub_state clauses", () => {
    expect(INSTRUCTIONS).toContain("Trả lời tiếng Việt");
    expect(INSTRUCTIONS).toContain("dev được nêu trực tiếp");
    expect(INSTRUCTIONS).toContain("(ghi chú làm dở, tri thức đang hiệu lực)");
  });
});

describe("state block", () => {
  test("the state block names HEAD and how to pass it", async () => {
    const root = mkdtempSync(join(tmpdir(), "ctxhub-head-"));
    dirs.push(root);
    const ctx: RepoContext = {
      root, workdir: join(root, ".ctxhub"), branch: "main", head: "abcdef0123456789",
      cfg: { project: "p", repo: "r", origin: "", conventions: "his-server", default_branch: "main", exclude: [], feature_regex: "" },
    };
    const out = await renderState(ctx, { project: "p", repo: "r", branch: "main", index: null, notes: [], unwritten: [] } as never, null);
    expect(out).toContain("HEAD abcdef0; truyền head vào hub để biết độ tươi");
    expect(Buffer.byteLength(out)).toBeLessThanOrEqual(4096);
  });
});

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((n) => {
    const p = join(dir, n);
    return statSync(p).isDirectory() ? (n === "node_modules" ? [] : files(p)) : [p];
  });
}

describe("install packages", () => {
  test("install packages mention hub and the write tools only", () => {
    const packaged = [
      ...["plugin/skills", "plugin/templates", "codex/skills", "antigravity/rules", "antigravity/skills"].flatMap((d) => files(join(ROOT, d))),
      join(ROOT, "desktop/manifest.json"), join(ROOT, "desktop/README.md"), join(ROOT, "README.md"),
    ];
    for (const f of packaged) {
      expect({ f, old: readFileSync(f, "utf8").match(OLD_READ_TOOL)?.[0] ?? null }).toEqual({ f, old: null });
    }
    const text = (rel: string) => readFileSync(join(ROOT, rel), "utf8");
    for (const rel of ["plugin/skills/ask/SKILL.md", "codex/skills/ctxhub/SKILL.md", "antigravity/rules/AGENTS.md", "antigravity/skills/ctxhub/SKILL.md", "README.md"]) {
      expect({ rel, hub: /`hub`/.test(text(rel)) }).toEqual({ rel, hub: true });
    }
    for (const rel of ["codex/skills/ctxhub/SKILL.md", "antigravity/rules/AGENTS.md", "antigravity/skills/ctxhub/SKILL.md", "README.md"]) {
      expect(text(rel)).toContain("hub_note");
    }
    for (const w of ["hub_submit", "hub_submit_document"]) expect(text("README.md")).toContain(w);
    expect(existsSync(join(ROOT, "desktop/manifest.json"))).toBe(true);
  });
});
