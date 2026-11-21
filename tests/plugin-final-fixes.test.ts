import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { openStore } from "../plugin/core/output-store";
import { execTool } from "../plugin/core/tools/exec";
import { findTool } from "../plugin/core/tools/find";

const ROOT = resolve(import.meta.dir, "..");
let cfg: string;
let work: string;
let prev: string | undefined;
let st: ReturnType<typeof openStore>;
let ctx: any;

beforeAll(() => {
  cfg = mkdtempSync(join(tmpdir(), "ctxhub-cfg-"));
  work = realpathSync(mkdtempSync(join(tmpdir(), "ctxhub-work-")));
  prev = process.env.CTXHUB_CONFIG_DIR;
  process.env.CTXHUB_CONFIG_DIR = cfg;
  writeFileSync(join(cfg, "config.json"), JSON.stringify({ server_url: "http://127.0.0.1:1", mode: "remote", install_dir: ROOT }));
  st = openStore(join(cfg, "sandbox"));
  ctx = { cwd: work, projectDir: work, session: "s", store: () => st, callHub: async () => null };
});
afterAll(() => {
  st.close();
  if (prev === undefined) delete process.env.CTXHUB_CONFIG_DIR; else process.env.CTXHUB_CONFIG_DIR = prev;
  rmSync(cfg, { recursive: true, force: true });
  rmSync(work, { recursive: true, force: true });
});

const NEEDLE_SCRIPT = `for i in $(seq 1 2000); do if [ $i = 1400 ]; then echo "ERROR needle-xyz failed at step $i"; else echo "ok row number $i padding padding"; fi; done`;

describe("F1: an over-budget hit keeps the matched term", () => {
  test("hub_find_output cuts a window around the term, with and without id", async () => {
    const r = await execTool({ language: "shell", code: NEEDLE_SCRIPT, intent: "x" }, ctx);
    const id = JSON.parse(r.content[0]!.text).id;
    const raw = st.find("needle-xyz", { id });
    expect(raw.hits[0]!.text.indexOf("needle-xyz")).toBeGreaterThan(2000);
    for (const args of [{ q: "needle-xyz" }, { q: "needle-xyz", id }]) {
      const res = await findTool(args, ctx);
      expect(res.isError).toBeFalsy();
      const f = JSON.parse(res.content[0]!.text);
      expect(f.output.hits.some((h: any) => h.text.includes("needle-xyz"))).toBe(true);
    }
  });

  test("store.find with a small maxBytes keeps the term; falls back to the head", async () => {
    const r = await execTool({ language: "shell", code: NEEDLE_SCRIPT, intent: "x" }, ctx);
    const id = JSON.parse(r.content[0]!.text).id;
    const hit = st.find("needle-xyz", { id, maxBytes: 600 }).hits[0]!;
    expect(hit.text).toContain("needle-xyz");
    expect(JSON.stringify({ hits: [hit] }).length).toBeLessThanOrEqual(600);
    const head = st.find("padding", { id, maxBytes: 600 }).hits[0]!;
    expect(head.text.length).toBeGreaterThan(0);
  });
});

describe("F2: a long script does not become a long label", () => {
  test("5,000-char script: exec, then find with and without id, stay within 4096 bytes", async () => {
    const code = "# " + "x".repeat(5000) + "\nfor i in $(seq 1 3000); do echo line-$i; done";
    const r = await execTool({ language: "shell", code, intent: "line-2999" }, ctx);
    expect(r.isError).toBeFalsy();
    const id = JSON.parse(r.content[0]!.text).id;
    for (const args of [{ q: "line-2999", id }, { q: "line-2999" }]) {
      const f = await findTool(args, ctx);
      expect(f.isError).toBeFalsy();
      expect(Buffer.byteLength(f.content[0]!.text)).toBeLessThanOrEqual(4096);
    }
    const label = (st.find("line-2999", { id }).hits[0] as any).label as string;
    expect(label.length).toBeLessThanOrEqual(160);
    expect(label).toMatch(/^hub_exec shell \[[0-9a-f]{8}\] # x+/);
  });

  test("the label is masked before it is cut: no token characters survive", async () => {
    const token = "eyJhbGciOiJIUzI1NiJ9" + "AbCdEf0123456789".repeat(3) + "Zz";
    const line = `curl -H 'Authorization: Bearer ${token}' https://x`;
    const pad = "echo " + "y".repeat(60) + "; ";
    const first = pad + line; // token straddles char 120
    expect(first.indexOf(token)).toBeLessThan(120);
    expect(first.indexOf(token) + token.length).toBeGreaterThan(120);
    const r = await execTool({ language: "shell", code: first + "\nseq 1 3000", intent: "x" }, ctx);
    const id = JSON.parse(r.content[0]!.text).id;
    const label = (st.find("1", { id }).hits[0] as any).label as string;
    expect(label).not.toMatch(/eyJ|AbCdEf|Zz/);
    expect(label.length).toBeLessThanOrEqual(150);
  });

  test("a CRLF or bare CR first line has no \\r and ends at the break", async () => {
    for (const nl of ["\r\n", "\r"]) {
      const r = await execTool({ language: "shell", code: `echo first-line${nl}seq 1 3000`, intent: "x" }, ctx);
      const id = JSON.parse(r.content[0]!.text).id;
      const label = (st.find("1", { id }).hits[0] as any).label as string;
      expect(label).toMatch(/\] echo first-line$/);
    }
  });

  test("find clips an old long label", async () => {
    await st.put({ session: "s", label: "L".repeat(5000), text: "needle-label ".repeat(900), kind: "exec" });
    const f = await findTool({ q: "needle-label" }, ctx);
    expect(f.isError).toBeFalsy();
    expect(Buffer.byteLength(f.content[0]!.text)).toBeLessThanOrEqual(4096);
  });
});
