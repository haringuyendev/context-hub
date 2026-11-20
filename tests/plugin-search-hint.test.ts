import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { cpSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { updateJournal } from "../plugin/core/journal";
import { buildIndex } from "../engine/build";
import { initParser } from "../engine/csharp";
import { initTypeScript } from "../engine/typescript";
import type { IndexJson } from "../engine/types";
import { contextOf, startHarness, type Harness } from "./plugin-hook-harness";

let h: Harness;
let index: IndexJson;
const dirs: string[] = [];
let savedWorkdir: string | undefined;

beforeAll(async () => {
  savedWorkdir = process.env.CTXHUB_WORKDIR;
  const w = mkdtempSync(join(tmpdir(), "ctxhub-swork-"));
  dirs.push(w);
  process.env.CTXHUB_WORKDIR = w;
  await initParser();
  await initTypeScript();
  const root = mkdtempSync(join(tmpdir(), "ctxhub-sfix-"));
  dirs.push(root);
  cpSync(join(import.meta.dir, "fixtures", "mini-his"), root, { recursive: true, filter: (p) => basename(p) !== ".ctxhub" });
  index = (await buildIndex(root, {})).index;
  index.repo = "his";
  index.branch = "main";
  index.commit = "0123456789abcdef0123456789abcdef01234567";
  index.ancestors = [];
  if (savedWorkdir === undefined) delete process.env.CTXHUB_WORKDIR;
  else process.env.CTXHUB_WORKDIR = savedWorkdir;
});
afterAll(() => { for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true }); });
beforeEach(async () => { h = await startHarness({ installDir: "/nonexistent" }); });
afterEach(() => h.stop());

async function submitIndex() {
  const form = new FormData();
  form.set("kind", "code-index");
  form.set("project", "medviet");
  form.set("summary", "init");
  form.set("index", new Blob([Bun.gzipSync(new TextEncoder().encode(JSON.stringify(index)))]), "index.json.gz");
  const res = await fetch(`${h.url}/api/submit`, { method: "POST", headers: { authorization: `Bearer ${h.token}` }, body: form });
  if (res.status !== 200) throw new Error(await res.text());
}
const bash = (cwd: string, command: string, sessionId = "sess-s") =>
  ({ session_id: sessionId, cwd, hook_event_name: "PostToolUse", tool_name: "Bash", tool_input: { command }, tool_response: { exit_code: 0 } });
const journalOf = (sessionId = "sess-s") => {
  updateJournal({ workdir: h.workdir } as any, sessionId, () => {}); // merges the appended records, as the next locked update would
  return JSON.parse(readFileSync(join(h.workdir, "sessions", `${sessionId}.json`), "utf8"));
};
async function started() {
  await submitIndex();
  const root = h.makeRepo();
  await h.runHook(h.sessionStart(root, "sess-s"));
  return root;
}

describe("search hint hook", () => {
  test("a Grep for CUPrescription adds a framed block under 1024 bytes", async () => {
    const root = await started();
    const run = await h.runHook({ session_id: "sess-s", cwd: root, hook_event_name: "PostToolUse", tool_name: "Grep", tool_input: { pattern: "CUPrescription" } });
    expect(run.code).toBe(0);
    const text = contextOf(run.stdout)!;
    expect(text.startsWith("<hub-data")).toBe(true);
    expect(text.trimEnd().endsWith("</hub-data>")).toBe(true);
    expect(Buffer.byteLength(text)).toBeLessThanOrEqual(1024);
    expect(text).toContain("CUPrescriptionHandler.Handle");
    expect(text).toContain("M02F00720Controller.cs:");
    // the same name is not hinted twice; a shell grep for it too
    expect((await h.runHook({ session_id: "sess-s", cwd: root, hook_event_name: "PostToolUse", tool_name: "Grep", tool_input: { pattern: "CUPrescription" } })).stdout).toBe("");
    expect((await h.runHook(bash(root, "rg CUPrescription"))).stdout).toBe("");
  });

  test("a shell grep adds the block and the command is still recorded", async () => {
    const root = await started();
    const run = await h.runHook(bash(root, "grep -rn 'Save' src"));
    expect(contextOf(run.stdout)).toContain("CUPrescriptionHandler.Handle");
    expect(journalOf().records.some((r: any) => r.kind === "command")).toBe(true);
    expect(JSON.parse(run.stdout).hookSpecificOutput.hookEventName).toBe("PostToolUse");
  });

  test("a search for a name not in the index adds nothing", async () => {
    const root = await started();
    const run = await h.runHook(bash(root, "grep -rn NoSuchSymbolAnywhere ."));
    expect(run.code).toBe(0);
    expect(run.stdout).toBe("");
    expect(journalOf().records.some((r: any) => r.kind === "command")).toBe(true);
  });

  test("a hub slower than 150 ms adds nothing and the hook still returns in time", async () => {
    const root = await started();
    const slow = Bun.serve({ port: 0, fetch: async () => { await Bun.sleep(1500); return Response.json({ name: "x", callers: ["a (f:1)"], callees: [], flows: [] }); } });
    try {
      h.writeConfig(`http://localhost:${slow.port}`);
      const run = await h.runHook(bash(root, "grep -rn CUPrescription ."));
      expect(run.stdout).toBe("");
      expect(run.ms).toBeLessThan(1200);
      expect(journalOf().records.some((r: any) => r.kind === "command")).toBe(true);
    } finally { slow.stop(true); }
  });

  test("the hook never changes or blocks the agent's command", async () => {
    const root = await started();
    for (const command of ["grep -rn CUPrescription .", "find . -name '*Prescription*.cs'", "cat x | grep Handler"]) {
      const run = await h.runHook(bash(root, command));
      expect(run.code).toBe(0);
      if (run.stdout) {
        const out = JSON.parse(run.stdout);
        expect(Object.keys(out)).toEqual(["hookSpecificOutput"]);
        expect(Object.keys(out.hookSpecificOutput).sort()).toEqual(["additionalContext", "hookEventName"]);
      }
    }
    // no cached repo (folder outside any enrolled repo): silent
    const outside = h.tmp("outside");
    expect((await h.runHook(bash(outside, "grep -rn CUPrescription ."))).stdout).toBe("");
  });

  test("codex shell search gets the block, antigravity gets nothing", async () => {
    const root = await started();
    const codex = await h.runHook({ session_id: "sess-s", cwd: root, hook_event_name: "PostToolUse", tool_name: "Bash", tool_input: { command: "rg CUPrescription" }, tool_response: "Exit code: 0" }, {}, undefined, "codex");
    expect(codex.code).toBe(0);
    expect(contextOf(codex.stdout)).toContain("CUPrescriptionHandler.Handle");
    const agy = await h.runHook({ conversationId: "sess-s", cwd: root, hookEventName: "PostToolUse", toolCall: { name: "run_command", args: { CommandLine: "rg CUPrescription" } }, error: "" }, {}, undefined, "antigravity");
    expect(agy.code).toBe(0);
    expect(agy.stdout).toBe("");
  });
});
