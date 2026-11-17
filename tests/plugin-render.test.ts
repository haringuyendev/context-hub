import { afterEach, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { RepoContext } from "../plugin/core/repo";
import { capItems, localStale, renderFileHint, renderState } from "../plugin/core/render";
import type { FileView, NoteRefs, NoteSections, NoteView, RepoStateView, Source } from "../plugin/core/types";

const dirs: string[] = [];
afterEach(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

const git = (cwd: string, ...args: string[]) => {
  const r = Bun.spawnSync(["git", ...args], { cwd, stdout: "pipe", stderr: "pipe" });
  if (r.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr.toString()}`);
  return r.stdout.toString().trim();
};
const commitFile = (root: string, rel: string, text: string) => {
  writeFileSync(join(root, rel), text);
  git(root, "add", "--", rel);
  git(root, "commit", "-q", "-m", `edit ${rel} ${text}`);
  return git(root, "rev-parse", "HEAD");
};

function makeRepo(): { ctx: RepoContext; first: string } {
  const root = mkdtempSync(join(tmpdir(), "ctxhub-render-"));
  dirs.push(root);
  git(root, "init", "-q", "-b", "main");
  git(root, "config", "user.email", "t@example.com");
  git(root, "config", "user.name", "T");
  const first = commitFile(root, "a.cs", "0");
  const ctx: RepoContext = {
    root, workdir: join(root, ".ctxhub"), branch: "main", head: first,
    cfg: { project: "p", repo: "r", origin: "", conventions: "his-server", default_branch: "main", exclude: [], feature_regex: "" },
  };
  return { ctx, first };
}

const source = (id: number): Source => ({ submission_id: id, file: "a.cs", kind: "note", commit: "abc" });
const SECTIONS: NoteSections = {
  doing: "Đang sửa bộ lọc", done: "", decisions: "", abandoned: "", pointers: "", next: "Viết test cho bộ lọc",
};
function note(id: number, commit: string, over: Partial<NoteView> = {}): NoteView {
  const refs: NoteRefs = { files: ["a.cs"], symbols: [], features: [], tickets: [] };
  return {
    id, session_id: `session-${id}`, created_at: "2026-11-16T10:00:00.000Z", branch: "main", commit, auto: false, dirty: false,
    refs, sections: SECTIONS, later_files: [], stale: { unknown: true }, source: source(id), ...over,
  };
}
const state = (over: Partial<RepoStateView> = {}): RepoStateView => ({
  project: "p", repo: "r", branch: "main", index: { commit: "1234567890abcdef", submitted_at: "2026-11-16T09:00:00.000Z" },
  notes: [], unwritten: [], ...over,
});

describe("capItems", () => {
  test("capItems never exceeds the cap and never cuts an item", () => {
    const unit = "Đang làm dở bộ lọc bệnh nhân. ";
    let item = "";
    while (Buffer.byteLength(item + unit) <= 1500) item += unit;
    const items = [1, 2, 3, 4, 5].map((n) => `${n}:${item}`.slice(0, 1400));
    const more = "… còn 3 mục";
    const out = capItems("# Đầu", items, 4096, more);
    expect(Buffer.byteLength(out)).toBeLessThanOrEqual(4096);
    expect(out).toContain(items[0]);
    expect(out).toContain(items[1]);
    expect(out).not.toContain(items[2]);
    expect(out.endsWith(more)).toBe(true);
    expect(Buffer.from(out).toString()).toBe(out);
  });

  test("capItems cuts a multi-byte header instead of overflowing", () => {
    const out = capItems("Đ".repeat(100), ["x"], 51, "…");
    expect(Buffer.byteLength(out)).toBeLessThanOrEqual(51);
    expect(Buffer.from(out).toString()).toBe(out);
  });

  test("capItems adds no more line when everything fits", () => {
    expect(capItems("h", ["a", "b"], 100, "more")).toBe("h\na\nb");
  });
});

describe("render", () => {
  test("state block lists three notes with sources", async () => {
    const { ctx, first } = makeRepo();
    const s = state({ notes: [note(1, first), note(2, first), note(3, first)] });
    const out = await renderState(ctx, s, null);
    expect(out.match(/Đang làm dở/g)).toHaveLength(3);
    expect(out.match(/Bước tiếp theo/g)).toHaveLength(3);
    for (const n of s.notes) expect(out).toContain(`source: ${JSON.stringify(n.source)}`);
    expect(Buffer.byteLength(out)).toBeLessThanOrEqual(4096);
  });

  test("state block names the indexed commit and the indexing line", async () => {
    const { ctx } = makeRepo();
    const out = await renderState(ctx, state(), "đang index lại, kết quả có thể chưa đủ");
    expect(out).toContain("1234567890abcdef");
    expect(out).toContain("đang index lại, kết quả có thể chưa đủ");
  });

  test("unwritten session renders as one line with 'chưa có phần lời'", async () => {
    const { ctx } = makeRepo();
    const unwritten = [{ session_id: "abcdef123456", created_at: "2026-11-16T10:00:00.000Z", files: ["a.cs", "b.cs"], source: source(9) }];
    const out = await renderState(ctx, state({ unwritten }), null);
    const lines = out.split("\n").filter((l) => l.includes("chưa có phần lời"));
    expect(lines).toHaveLength(1);
    expect(lines[0]).toContain("source:");
  });

  test("file hint for an auto note says 'phiên này đã sửa file, không có phần lời'", async () => {
    const { ctx, first } = makeRepo();
    const f: FileView = {
      path: "a.cs", notes: [note(1, first, { auto: true, sections: undefined })], commits: [], features: [], symbols: [],
    };
    const out = await renderFileHint(ctx, f);
    expect(out).toContain("phiên này đã sửa file, không có phần lời");
    expect(Buffer.byteLength(out)).toBeLessThanOrEqual(1024);
  });
});

describe("file hint decisions", () => {
  test("file hint shows date, decisions, staleness and source, and drops commits that do not fit", async () => {
    const { ctx, first } = makeRepo();
    const decisions = "Chọn khoá ngoại thay vì bảng trung gian vì truy vấn đơn giản hơn";
    const commits = Array.from({ length: 10 }, (_, i) => ({
      hash: `deadbeef${i}`, date: "2026-11-15T00:00:00Z", author: "T", message: "m".repeat(80), source: source(50 + i),
    }));
    const f: FileView = {
      path: "a.cs", notes: [note(1, first, { sections: { ...SECTIONS, decisions } })], commits, features: [], symbols: [],
    };
    const out = await renderFileHint(ctx, f);
    expect(out).toContain("Quyết định và lý do: " + decisions);
    expect(out).toContain("2026-11-16");
    expect(out).toContain("chưa có commit nào đổi các file này từ khi ghi chú");
    expect(out).toContain(`source: ${JSON.stringify(f.notes[0].source)}`);
    expect(out).not.toContain("Bước tiếp theo");
    expect(Buffer.byteLength(out)).toBeLessThanOrEqual(1024);
  });
});

describe("localStale", () => {
  test("localStale counts commits touching the note files", async () => {
    const { ctx, first } = makeRepo();
    expect(await localStale(ctx, note(1, first))).toBe("chưa có commit nào đổi các file này từ khi ghi chú");
    commitFile(ctx.root, "b.cs", "1"); // another file: not counted
    commitFile(ctx.root, "a.cs", "1");
    commitFile(ctx.root, "a.cs", "2");
    expect(await localStale(ctx, note(1, first))).toBe("2 commit đã đổi file này từ khi ghi chú");
    expect(await localStale(ctx, note(2, "0123456789abcdef0123456789abcdef01234567"))).toBe("không kiểm được ghi chú còn đúng không");
  });
});
