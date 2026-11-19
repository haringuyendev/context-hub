import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, readdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { contextOf, startHarness, type Harness } from "./plugin-hook-harness";

const STOP = join(resolve(import.meta.dir, ".."), "plugin", "hooks", "stop.ts");

let h: Harness;
let proxy: ReturnType<typeof Bun.serve>;
let seen: string[];
beforeEach(async () => {
  h = await startHarness();
  seen = [];
  // counts every request the hooks make, then forwards it to the real test hub
  proxy = Bun.serve({
    port: 0,
    fetch: async (req) => {
      const u = new URL(req.url);
      seen.push(`${req.method} ${u.pathname}`);
      return fetch(h.url + u.pathname + u.search, { method: req.method, headers: req.headers, body: req.method === "GET" ? undefined : await req.text() });
    },
  });
  h.writeConfig(`http://localhost:${proxy.port}`);
});
afterEach(() => { proxy.stop(true); h.stop(); });

const stop = async (cwd: string, env: Record<string, string>) => {
  const e: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: h.configDir, CTXHUB_WORKDIR: h.workdir, ...env };
  delete e.CTXHUB_TOKEN;
  const p = Bun.spawn([process.execPath, STOP, "--agent", "claude-code"], {
    env: e as Record<string, string>, stdout: "pipe", stderr: "pipe",
    stdin: new TextEncoder().encode(JSON.stringify({ session_id: "sess-a", cwd, hook_event_name: "Stop", stop_hook_active: true, last_assistant_message: "Một.\n\nXong rồi." })),
  });
  await Promise.all([new Response(p.stdout).text(), p.exited]);
};
const bash = (cwd: string) => ({ session_id: "sess-a", cwd, hook_event_name: "PostToolUse", tool_name: "Bash", tool_input: { command: "bun test" }, tool_response: { stdout: "" } });
const recFiles = () => {
  const dir = join(h.workdir, "sessions");
  return existsSync(dir) ? readdirSync(dir).filter((n) => n.includes(".rec.") || n.includes("queue")) : [];
};
const sequence = async (root: string, env: Record<string, string>) => {
  await h.runHook(h.sessionStart(root), env);
  await h.runHook(h.prompt(root, "Hãy sửa lỗi kê đơn thuốc ở màn hình M02."), env);
  await h.runHook(bash(root), env);
  await stop(root, env);
  await h.runHook(h.sessionStart(root, "sess-b"), env); // the next run: its start flushes what the first one queued
};

describe("CTXHUB_SESSION_LOG=0", () => {
  test("control: with the session log on, the same sequence writes records and posts them", async () => {
    await sequence(h.makeRepo(), {});
    expect(seen).toContain("POST /api/session/records");
    expect(seen.some((s) => s.startsWith("GET /api/handoff"))).toBe(true);
  });

  test("a prompt, Bash and Stop sequence writes no record files and posts no records", async () => {
    await sequence(h.makeRepo(), { CTXHUB_SESSION_LOG: "0" });
    expect(recFiles()).toEqual([]);
    expect(seen).not.toContain("POST /api/session/records");
  });

  test("SessionStart asks for no handoff and injects no packet, on startup and on compact", async () => {
    await h.call("POST", "/api/session/records", {
      agent: "claude-code", session: "old-1", project: "medviet", repo: "his", branch: "main", head: "abc123",
      records: [{ seq: 1, kind: "user", label: "human", at: new Date().toISOString(), text: "Hãy sửa lỗi kê đơn thuốc ở màn hình M02." }],
    });
    const root = h.makeRepo();
    const env = { CTXHUB_SESSION_LOG: "0" };
    const first = contextOf((await h.runHook(h.sessionStart(root, "sess-new"), env)).stdout) ?? "";
    const compact = contextOf((await h.runHook(h.sessionStart(root, "sess-new", "compact"), env)).stdout) ?? "";
    expect(seen.some((s) => s.includes("/api/handoff"))).toBe(false);
    for (const out of [first, compact]) {
      expect(out).not.toContain("Gói chuyển giao");
      expect(out).not.toContain("kê đơn thuốc");
    }
    expect(first).toContain("# Context Hub: medviet/his"); // the state block itself is unchanged
  });
});
