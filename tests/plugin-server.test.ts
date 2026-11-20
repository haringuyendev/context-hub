import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { openDb } from "../src/db";
import { initLocal } from "../src/local";
import { createApp } from "../src/server";
import { ensureServer } from "../plugin/core/server";
import { readConfig } from "../plugin/core/config";
import { contextOf, FEATURE, git, ORIGIN } from "./plugin-hook-harness";

const INSTALL_DIR = resolve(import.meta.dir, "..");
const HOOK = join(INSTALL_DIR, "plugin", "hooks", "hook.ts");

let dirs: string[] = [];
let ports: number[] = [];
const savedEnv = process.env.CTXHUB_CONFIG_DIR;

const tmp = (prefix: string) => {
  const d = mkdtempSync(join(tmpdir(), `ctxhub-${prefix}-`));
  dirs.push(d);
  return d;
};

function freePort(): number {
  const s = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: () => new Response("") });
  const port = s.port as number;
  s.stop(true);
  ports.push(port);
  return port;
}

const healthy = async (port: number) => {
  try {
    return (await fetch(`http://127.0.0.1:${port}/health`, { signal: AbortSignal.timeout(500) })).ok;
  } catch {
    return false;
  }
};

/** Pids listening on `port`, from lsof. */
function listeners(port: number): { pids: number[]; text: string } {
  const r = Bun.spawnSync(["lsof", "-nP", `-iTCP:${port}`, "-sTCP:LISTEN"], { stdout: "pipe", stderr: "ignore" });
  const text = r.stdout.toString();
  const pids = Bun.spawnSync(["lsof", "-t", `-iTCP:${port}`, "-sTCP:LISTEN"], { stdout: "pipe", stderr: "ignore" })
    .stdout.toString().split("\n").filter(Boolean).map(Number);
  return { pids, text };
}

beforeEach(() => {
  dirs = [];
  ports = [];
});

afterEach(() => {
  for (const port of ports) for (const pid of listeners(port).pids) try { process.kill(pid); } catch { /* gone already */ }
  if (savedEnv === undefined) delete process.env.CTXHUB_CONFIG_DIR;
  else process.env.CTXHUB_CONFIG_DIR = savedEnv;
  for (const d of dirs) rmSync(d, { recursive: true, force: true });
});

/** A hub that `init` has set up in temporary dirs, with its server not running. */
function localHub() {
  const configDir = tmp("cfg");
  const dataDir = tmp("data");
  process.env.CTXHUB_CONFIG_DIR = configDir;
  const port = freePort();
  const { token } = initLocal({ dataDir, owner: "hai", port, installDir: INSTALL_DIR });
  return { configDir, dataDir, port, token, cfg: readConfig()! };
}

describe("ensureServer", () => {
  test("ensureServer starts a local server bound to 127.0.0.1", async () => {
    const { port, cfg } = localHub();
    expect(await healthy(port)).toBe(false);
    expect(await ensureServer(cfg)).toBe(true);
    expect(await healthy(port)).toBe(true);
    const { text } = listeners(port);
    expect(text).toContain(`127.0.0.1:${port}`);
    expect(text).not.toContain(`*:${port}`);
    // already up: answers true without starting a second one
    expect(await ensureServer(cfg)).toBe(true);
    expect(listeners(port).pids.length).toBe(1);
  });

  test("ensureServer never starts a server in remote mode", async () => {
    const { port, cfg } = localHub();
    expect(await ensureServer({ ...cfg, mode: "remote" }, 400)).toBe(false);
    await Bun.sleep(300);
    expect(await healthy(port)).toBe(false);
    expect(listeners(port).pids.length).toBe(0);
  });

  test("ensureServer does not start anything when the address is not this machine or there is no data dir", async () => {
    const { port, cfg } = localHub();
    expect(await ensureServer({ ...cfg, server_url: `http://192.0.2.1:${port}` }, 300)).toBe(false);
    const { data_dir: _unused, ...withoutData } = cfg;
    expect(await ensureServer(withoutData, 300)).toBe(false);
    await Bun.sleep(200);
    expect(await healthy(port)).toBe(false);
  });

  test("ensureServer gives up when the port is held by something that is not the hub", async () => {
    const { port, cfg } = localHub();
    const stranger = Bun.serve({ port, hostname: "127.0.0.1", fetch: () => new Response("nope", { status: 404 }) });
    try {
      expect(await ensureServer(cfg, 600)).toBe(false);
    } finally {
      stranger.stop(true);
    }
  });

  test("two ensureServer calls at once leave one server", async () => {
    const { port, cfg } = localHub();
    const both = await Promise.all([ensureServer(cfg), ensureServer(cfg)]);
    expect(both).toEqual([true, true]);
    expect(listeners(port).pids.length).toBe(1);
  });
});

describe("plugin wiring", () => {
  test("hooks.json wires eight events to the right scripts", () => {
    const { hooks } = JSON.parse(readFileSync(join(INSTALL_DIR, "plugin", "hooks", "hooks.json"), "utf8"));
    expect(Object.keys(hooks).sort()).toEqual(["PostToolUse", "PostToolUseFailure", "PreCompact", "PreToolUse", "SessionEnd", "SessionStart", "Stop", "UserPromptSubmit"]);
    const entry = (event: string) => {
      expect(hooks[event].length).toBe(1);
      expect(hooks[event][0].hooks.length).toBe(1);
      return { matcher: hooks[event][0].matcher as string | undefined, ...hooks[event][0].hooks[0] };
    };
    const viaHook = 'bun "${CLAUDE_PLUGIN_ROOT}/hooks/hook.ts" --agent claude-code';
    for (const event of ["SessionStart", "UserPromptSubmit", "SessionEnd"]) {
      expect(entry(event)).toMatchObject({ type: "command", command: viaHook });
    }
    expect(entry("PostToolUse")).toMatchObject({ matcher: "Read|Edit|Write|NotebookEdit|Bash|Grep|Glob|mcp__.*", type: "command", command: viaHook });
    expect(entry("PreToolUse")).toMatchObject({ matcher: "Bash|Read|WebFetch", type: "command", command: viaHook });
    expect(entry("SessionEnd").timeout).toBe(5);
    expect(entry("Stop")).toMatchObject({ type: "command", command: 'bun "${CLAUDE_PLUGIN_ROOT}/hooks/stop.ts"', timeout: 30 });
    for (const event of ["SessionStart", "UserPromptSubmit", "PostToolUse"]) expect(entry(event).timeout).toBeLessThanOrEqual(5);
    expect(JSON.parse(readFileSync(join(INSTALL_DIR, "plugin", ".mcp.json"), "utf8"))).toEqual({
      mcpServers: { "context-hub": { command: "bun", args: ["${CLAUDE_PLUGIN_ROOT}/bin/mcp-bridge.ts"] } },
    });
  });
});

describe("session start with the hub down (R20)", () => {
  test("session start with the server down starts it, and the next prompt gets context", async () => {
    const { configDir, dataDir, port, token, cfg } = localHub();
    // data the hub holds, written while the server is not running
    const db = openDb(join(dataDir, "hub.sqlite"));
    db.run("INSERT INTO projects(slug, name, default_branch) VALUES ('medviet', 'M', 'main')");
    const app = createApp({ db, dataDir });
    const post = (path: string, body: unknown) => app.fetch(new Request(`http://hub${path}`, {
      method: "POST", headers: { authorization: `Bearer ${token}`, "content-type": "application/json" }, body: JSON.stringify(body),
    }));
    expect((await post("/api/repos", {
      project: "medviet", repo: "his", origin: ORIGIN, conventions: "his-server", default_branch: "main", exclude: [], feature_regex: "",
    })).status).toBe(200);
    expect((await post("/api/note", {
      project: "medviet", repo: "his", branch: "main", commit: "c1", session_id: "old-1", auto: false, dirty: false,
      refs: { files: ["F1.cs"], symbols: [], features: [FEATURE], tickets: [] },
      sections: { doing: `Làm xong ${FEATURE} từ trước`, done: "", decisions: "", abandoned: "", pointers: "", next: "" },
    })).status).toBe(200);
    db.close();

    const root = tmp("repo");
    git(root, "init", "-q", "-b", "main");
    git(root, "config", "user.email", "t@example.com");
    git(root, "config", "user.name", "T");
    writeFileSync(join(root, "a.txt"), "init");
    git(root, "add", "--", "a.txt");
    git(root, "commit", "-q", "-m", "init");
    git(root, "remote", "add", "origin", ORIGIN);

    const workdir = tmp("work");
    const run = async (input: unknown) => {
      const env: Record<string, string | undefined> = { ...process.env, CTXHUB_CONFIG_DIR: configDir, CTXHUB_WORKDIR: workdir };
      delete env.CTXHUB_TOKEN;
      const proc = Bun.spawn(["bun", HOOK, "--agent", "claude-code"], {
        env: env as Record<string, string>, stdin: new TextEncoder().encode(JSON.stringify(input)), stdout: "pipe", stderr: "pipe",
      });
      const [stdout, code] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
      return { stdout, code };
    };

    expect(await healthy(port)).toBe(false);
    const first = await run({ session_id: "s1", cwd: root, hook_event_name: "SessionStart", source: "startup" });
    expect(first.code).toBe(0);
    expect(await healthy(port)).toBe(true); // the hook started it
    expect(cfg.mode).toBe("local");

    const next = await run({ session_id: "s1", cwd: root, hook_event_name: "UserPromptSubmit", prompt: `Sửa tiếp ${FEATURE} giúp tôi` });
    expect(next.code).toBe(0);
    expect(contextOf(next.stdout)).toContain(`Làm xong ${FEATURE} từ trước`);

    // let the index job that session start began finish before the dirs go
    for (let i = 0; i < 200 && !existsSync(join(workdir, "last-index.json")); i++) await Bun.sleep(100);
  }, 60_000);
});
