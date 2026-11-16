import { test, expect, beforeAll } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { loadConfig } from "../engine/config.ts";
import { initParser, parseCSharp } from "../engine/csharp.ts";
import { chunkMarkdown, featureNamesFromCatalog, firstSummaryComment } from "../engine/docs.ts";

const FIXTURE = join(import.meta.dir, "fixtures", "mini-his");
const cfg = loadConfig(FIXTURE);
const read = (rel: string) => readFileSync(join(FIXTURE, rel), "utf8");
const CONTROLLER = "HIS.API/Controllers/M02/M02F00720Controller.cs";
const words = (n: number, from = 0) => Array.from({ length: n }, (_, i) => `w${from + i}`).join(" ");

beforeAll(async () => {
  await initParser();
});

test("catalog fixture gives the Vietnamese name; header and separator rows are skipped", () => {
  const names = featureNamesFromCatalog(read("docs/wiki/02-function-and-code-reference-catalog.md"), cfg);
  expect(names).toEqual({ M02F00720: "Chỉ định thuốc, dịch truyền, y lệnh" });
});

test("catalog: emphasis and backticks removed, first occurrence wins, non-code rows ignored", () => {
  const md = [
    "| Mã | Tên |", "|---|---|",
    "| **M02F00000** | **Tiếp nhận** `Nội trú` / Vào khoa | [`M02F00000Controller`](x) |",
    "| **M02F00000** | Trùng |",
    "| M02F00001 | không in đậm |",
    "| **abc** | không phải mã |",
    "| **M02F00002** |  | rỗng |",
    "text | **M02F00003** | không bắt đầu bằng cột",
  ].join("\n");
  expect(featureNamesFromCatalog(md, cfg)).toEqual({ M02F00000: "Tiếp nhận Nội trú / Vào khoa" });
});

test("chunkMarkdown on the spec fixture: heading chunks, features, 1-based loc", () => {
  const file = "docs/specs/M02F00720-spec.md";
  const chunks = chunkMarkdown(file, read(file), cfg);
  expect(chunks.length).toBeGreaterThanOrEqual(2);
  expect(chunks.map((c) => c.heading)).toEqual(["Tổng quan", "Quy tắc nghiệp vụ"]);
  expect(chunks[0].features).toContain("M02F00720");
  expect(chunks[0].loc).toEqual({ file, line: 5, end_line: 5 });
  expect(chunks[1].text).toBe("Tần suất dùng thuốc (Frequency) là tuỳ chọn.");
  expect(chunks[1].features).toEqual([]);
});

test("text before any heading has heading '' and empty-body chunks are dropped", () => {
  const chunks = chunkMarkdown("a.md", "intro\n\n# Rỗng\n\n## B\nbody", cfg);
  expect(chunks.map((c) => [c.heading, c.text])).toEqual([["", "intro"], ["B", "body"]]);
});

test("no headings, 2000 words: pieces of at most 800 words split at paragraphs", () => {
  const text = [words(700, 0), words(700, 700), words(600, 1400)].join("\n\n");
  const chunks = chunkMarkdown("a.md", text, cfg);
  expect(chunks.length).toBeGreaterThanOrEqual(3);
  for (const c of chunks) {
    expect(c.heading).toBe("");
    expect(c.text.split(/\s+/).length).toBeLessThanOrEqual(800);
  }
  expect(chunks[1].loc).toEqual({ file: "a.md", line: 3, end_line: 3 });
});

test("a single 2000-word paragraph is split at the 800th word", () => {
  const chunks = chunkMarkdown("a.md", words(2000), cfg);
  expect(chunks.map((c) => c.text.split(/\s+/).length)).toEqual([800, 800, 400]);
  expect(chunks[1].text.startsWith("w800 ")).toBe(true);
});

test("headings inside fenced code blocks are ignored", () => {
  const md = "# Real\n```sh\n# not a heading\n```\n~~~\n## nor this\n~~~\nM02F00720 tail";
  const chunks = chunkMarkdown("a.md", md, cfg);
  expect(chunks).toHaveLength(1);
  expect(chunks[0].heading).toBe("Real");
  expect(chunks[0].text).toContain("# not a heading");
  expect(chunks[0].features).toEqual(["M02F00720"]);
  expect(chunks[0].loc).toEqual({ file: "a.md", line: 2, end_line: 8 });
});

test("firstSummaryComment reads the summary above the controller class, skipping attributes", () => {
  const source = read(CONTROLLER);
  const { symbols } = parseCSharp(CONTROLLER, source);
  expect(firstSummaryComment(source, symbols)).toBe("Chỉ định thuốc");
});

test("firstSummaryComment: multi-line, tags stripped, blank line ends search, missing -> undefined", () => {
  const multi = '/// <summary>\n/// Chỉ <c>định</c>\n///   thuốc\n/// </summary>\n[Route("x")]\npublic class A {}';
  const sym = (line: number) => [{ kind: "class", name: "A", loc: { file: "a.cs", line } }] as never;
  expect(firstSummaryComment(multi, sym(6))).toBe("Chỉ định thuốc");
  expect(firstSummaryComment("/// <summary>X</summary>\n\npublic class A {}", sym(3))).toBeUndefined();
  expect(firstSummaryComment("public class A {}", sym(1))).toBeUndefined();
  expect(firstSummaryComment("public class A {}", [])).toBeUndefined();
});
