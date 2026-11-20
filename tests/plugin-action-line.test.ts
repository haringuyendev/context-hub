import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { updateJournal } from "../plugin/core/journal";
import { errorLineOf } from "../plugin/core/events/failure";
import { contextOf, startHarness, type Harness } from "./plugin-hook-harness";

let h: Harness;
beforeEach(async () => { h = await startHarness({ installDir: "/nonexistent" }); });
afterEach(() => h.stop());

type Item = { repo?: string; kind: string; title: string; body: string; status?: string; refs?: { files?: string[] } };
async function putItem(knowledge: Item): Promise<void> {
  const res = await fetch(`${h.url}/mcp`, {
    method: "POST",
    headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${h.token}` },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params: { name: "hub_submit", arguments: { kind: "knowledge", project: "medviet", knowledge } } }),
  });
  const body = (await res.json()) as any;
  if (body.result?.isError) throw new Error(body.result.content[0].text);
}

let n = 0;
type Rec = { kind: "command" | "edit"; text?: string; file?: string; exit_code?: number };
/** One earlier session of this repo, stored on the hub as the plugin of another run would have sent it. */
async function earlier(records: Rec[]): Promise<void> {
  await h.call("POST", "/api/session/records", {
    agent: "claude-code", session: `old-${++n}`, project: "medviet", repo: "his", branch: "main", head: "abc",
    records: records.map((r, i) => ({ seq: i + 1, label: "tool", at: new Date().toISOString(), ...r })),
  });
}

const read = (cwd: string, file: string, sessionId = "sess-a") =>
  ({ session_id: sessionId, cwd, hook_event_name: "PostToolUse", tool_name: "Read", tool_input: { file_path: join(cwd, file) } });
const failed = (cwd: string, command: string, error: string, sessionId = "sess-a", extra = {}) =>
  ({ session_id: sessionId, cwd, hook_event_name: "PostToolUseFailure", tool_name: "Bash", tool_input: { command }, error, ...extra });
const journalOf = (sessionId = "sess-a") => {
  updateJournal({ workdir: h.workdir } as any, sessionId, () => {}); // merges the appended records
  return JSON.parse(readFileSync(join(h.workdir, "sessions", `${sessionId}.json`), "utf8"));
};

describe("file line", () => {
  test("a decision about the folder gives one line under the file hint's cap on the first touch", async () => {
    await putItem({ repo: "his", kind: "decision", title: "Không gọi thẳng DB từ controller", body: "Đi qua handler.", refs: { files: ["src/Billing"] } });
    const root = h.makeRepo();
    const run = await h.runHook(read(root, "src/Billing/Invoice.cs"));
    const text = contextOf(run.stdout)!;
    expect(text.startsWith("<hub-data")).toBe(true);
    expect(text).toContain("quyết định: Không gọi thẳng DB từ controller");
    expect(Buffer.byteLength(text)).toBeLessThanOrEqual(1024);
    expect((await h.runHook(read(root, "src/Billing/Invoice.cs"))).stdout).toBe(""); // first touch only
    expect(journalOf().injected).toContain("action:file:src/Billing/Invoice.cs");
  });

  test("a rejected item about the folder shows as an avoid line", async () => {
    await putItem({ repo: "his", kind: "fact", status: "rejected", title: "Thử cache theo session", body: "Sai số liệu.", refs: { files: ["src/Billing"] } });
    const root = h.makeRepo();
    expect(contextOf((await h.runHook(read(root, "src/Billing/Invoice.cs"))).stdout)).toContain("tránh: Thử cache theo session");
  });

  test("two earlier sessions that edited the file and ran a passing test give that test command", async () => {
    for (let i = 0; i < 2; i++) await earlier([{ kind: "edit", file: "src/A.cs" }, { kind: "command", text: "bun test tests/a.test.ts", exit_code: 0 }]);
    const root = h.makeRepo();
    const text = contextOf((await h.runHook(read(root, "src/A.cs"))).stdout)!;
    expect(text).toContain("bun test tests/a.test.ts");
    expect(text.trimEnd().endsWith("</hub-data>")).toBe(true);
  });

  test("a file with nothing specific gives no line", async () => {
    await earlier([{ kind: "edit", file: "src/A.cs" }, { kind: "command", text: "bun test", exit_code: 0 }]); // one session only
    const root = h.makeRepo();
    expect((await h.runHook(read(root, "src/A.cs"))).stdout).toBe("");
    expect((await h.runHook(read(root, "src/B.cs"))).stdout).toBe("");
  });

  test("the same line is not shown twice in a session", async () => {
    await putItem({ repo: "his", kind: "decision", title: "Giữ nguyên Save", body: "x", refs: { files: ["src/Billing"] } });
    const root = h.makeRepo();
    expect(contextOf((await h.runHook(read(root, "src/Billing/Invoice.cs"))).stdout)).toContain("Giữ nguyên Save");
    // the file hint is asked for again (as if its mark were lost): the injected key still holds the line back
    updateJournal({ workdir: h.workdir } as any, "sess-a", (j) => { j.file_hinted = []; });
    expect((await h.runHook(read(root, "src/Billing/Invoice.cs"))).stdout).toBe("");
  });
});

describe("failing command", () => {
  const start = async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root));
    return root;
  };

  test("errorLineOf drops the exit code, generic lines and stack frames", () => {
    expect(errorLineOf("Exit code 2\nerror CS0246: type not found\nBuild FAILED.")).toBe("error CS0246: type not found");
    expect(errorLineOf("Exit code 1")).toBeNull();
    expect(errorLineOf("Command failed")).toBeNull();
    expect(errorLineOf("Exit code 1\nsome output\nmore output")).toBe("more output");
    expect(errorLineOf("TypeError: x is not a function\n    at Foo.Bar (/src/a.js:3:9)\n    at run (/src/b.js:1:1)")).toBe("TypeError: x is not a function");
    expect(errorLineOf("npm ERR! code ELIFECYCLE\nnpm ERR! errno 1")).toBeNull();
    expect(errorLineOf("   at Foo.Bar() in /src/a.cs:line 12")).toBeNull();
  });

  test("the plugin and the hub pick the error line with one rule", async () => {
    const plugin = readFileSync(join(import.meta.dir, "..", "plugin", "core", "error-line.ts"), "utf8");
    const server = readFileSync(join(import.meta.dir, "..", "src", "error-line.ts"), "utf8");
    expect(server).toBe(plugin); // a byte-identical copy
    const hubSide = await import("../src/error-line");
    for (const out of ["Exit code 2\nerror CS0246: x\nBuild FAILED.", "Exit code 1", "a\nb", "TypeError: q\n  at f (/a.js:1:1)", "npm ERR! code X", "x".repeat(900), "lỗi: không tìm thấy\nExit code 4"]) {
      expect(hubSide.errorLineOf(out)).toBe(errorLineOf(out));
    }
  });

  test("an error stored from one session is offered in another through the real hook path", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root, "sess-a"));
    await h.runHook(failed(root, "bun run build", "Exit code 1\nerror TS2307: Cannot find module 'lodash' or its types\n    at x (/a.ts:1:1)", "sess-a"));
    await h.runHook({ session_id: "sess-a", cwd: root, hook_event_name: "PostToolUse", tool_name: "Bash", tool_input: { command: "bun add lodash" }, tool_response: { exit_code: 0 } });
    await h.runHook({ session_id: "sess-a", cwd: root, hook_event_name: "PostToolUse", tool_name: "Bash", tool_input: { command: "bun run build" }, tool_response: { exit_code: 0 } });
    await h.runHook(h.sessionStart(root, "sess-b")); // the first session's records reach the hub
    const other = await h.runHook(failed(root, "bun run build", "Exit code 1\nerror TS2307: Cannot find module 'react' or its types", "sess-b"));
    expect(other.stdout).toBe(""); // another module: no match
    const same = contextOf((await h.runHook(failed(root, "bun run build", "Exit code 2\nerror TS2307: Cannot find module 'LODASH' or its types", "sess-b"))).stdout)!;
    expect(same).toContain("bun add lodash");
  });

  test("after a failing command the fix command from an earlier session is offered", async () => {
    await earlier([
      { kind: "command", text: "dotnet build\nerror CS0246: The type or namespace name 'Foo' could not be found", exit_code: 1 },
      { kind: "command", text: "dotnet restore", exit_code: 0 },
      { kind: "command", text: "dotnet build", exit_code: 0 },
    ]);
    const root = await start();
    const run = await h.runHook(failed(root, "dotnet build", "Exit code 1\nerror CS0999: The type or namespace name 'Foo' could not be found"));
    const text = contextOf(run.stdout)!;
    expect(text).toContain("dotnet restore");
    expect(text.trimEnd().endsWith("</hub-data>")).toBe(true);
    expect(Buffer.byteLength(text)).toBeLessThanOrEqual(1024);
    expect(JSON.parse(run.stdout).hookSpecificOutput.hookEventName).toBe("PostToolUseFailure");
    // the failing command is still recorded
    expect(journalOf().records.some((r: any) => r.kind === "command" && r.text === "dotnet build\nerror CS0999: The type or namespace name 'Foo' could not be found" && r.exit_code === 1)).toBe(true);
    // shown once: the same signature again (a new error number and file, the same quoted name) adds nothing
    const again = await h.runHook(failed(root, "dotnet build", "Exit code 1\nerror CS0111: The type or namespace name 'Foo' could not be found in /src/Other.cs(9,2)"));
    expect(again.stdout).toBe("");
    expect(journalOf().injected.some((k: string) => k.startsWith("action:error:"))).toBe(true);
  });

  test("a force push, hard reset or recursive delete is never offered", async () => {
    await earlier([{ kind: "command", text: "bun run build\nerror: stale output", exit_code: 1 }, { kind: "command", text: "git push --force-with-lease", exit_code: 0 }]);
    await earlier([{ kind: "command", text: "bun run build\nerror: stale output", exit_code: 1 }, { kind: "command", text: "rm -Rf dist", exit_code: 0 }]);
    await earlier([{ kind: "command", text: "bun run build\nerror: stale output", exit_code: 1 }, { kind: "command", text: "git reset --hard", exit_code: 0 }]);
    const root = await start();
    expect((await h.runHook(failed(root, "bun run build", "error: stale output"))).stdout).toBe("");
  });

  test("a hub that does not know the error, an interrupt and an exit code alone add nothing", async () => {
    const root = await start();
    expect((await h.runHook(failed(root, "make", "error: never seen before"))).stdout).toBe("");
    expect((await h.runHook(failed(root, "sleep 99", "Command interrupted", "sess-a", { is_interrupt: true }))).stdout).toBe("");
    expect((await h.runHook(failed(root, "make", "Exit code 2"))).stdout).toBe("");
    expect(journalOf().records.filter((r: any) => r.kind === "command").length).toBe(3);
  });

  test("a hub slower than 150 ms adds nothing and the hook still returns in time", async () => {
    await earlier([{ kind: "command", text: "make\nerror: tool missing", exit_code: 1 }, { kind: "command", text: "make setup", exit_code: 0 }]);
    const root = await start();
    const slow = Bun.serve({ port: 0, fetch: async () => { await Bun.sleep(1500); return Response.json({ lines: ["make setup"], signature: "error tool missing" }); } });
    try {
      h.writeConfig(`http://localhost:${slow.port}`);
      const run = await h.runHook(failed(root, "make", "error: tool missing"));
      expect(run.stdout).toBe("");
      expect(run.ms).toBeLessThan(1200);
    } finally { slow.stop(true); }
  });
});
