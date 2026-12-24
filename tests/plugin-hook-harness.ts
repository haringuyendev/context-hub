import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { Database } from "bun:sqlite";
import { join, resolve } from "node:path";
// The body of POST /api/note (hub/crates/plugin/src/types.rs).
type WorkNoteInput = {
  project: string; repo: string; branch: string; commit: string; session_id: string; auto: boolean; dirty: boolean;
  refs: { files: string[]; symbols: string[]; features: string[]; tickets: string[] };
  sections?: { doing: string; done: string; decisions: string; abandoned: string; pointers: string; next: string };
  agent?: string;
};

/** Shared by the hook tests: a real temporary hub (the `ctxhub serve` binary), temporary repos and the hook run as a real process. */
export const INSTALL_DIR = resolve(import.meta.dir, "..");
/** The binary under test: `CTXHUB_BIN` (relative paths from the repository root), default hub/target/release/ctxhub. */
export const CTXHUB_BIN = resolve(INSTALL_DIR, process.env.CTXHUB_BIN || "hub/target/release/ctxhub");
export const ORIGIN = "git@example.com:org/his.git";
export const FEATURE = "ABF12345";

/** A port nothing listens on right now. */
export function freePort(): number {
  const probe = Bun.serve({ port: 0, fetch: () => new Response("") });
  const port = probe.port as number;
  probe.stop(true);
  return port;
}

/** `ctxhub admin <args>` over the data dir `dataDir`; the stdout. Throws when it fails. */
export function admin(dataDir: string, ...args: string[]): string {
  const r = Bun.spawnSync([CTXHUB_BIN, "admin", ...args], { env: { ...process.env, CTXHUB_DATA: dataDir }, stdout: "pipe", stderr: "pipe" });
  if (r.exitCode !== 0) throw new Error(`ctxhub admin ${args.join(" ")}: ${r.stderr.toString()}`);
  return r.stdout.toString();
}

/** The token `ctxhub admin user add` prints. */
export const tokenOf = (output: string): string => /^token: (\S+)$/m.exec(output)![1]!;

/** The command line of a binary subcommand a test starts itself: `bridge`, `stop`, or `index` (e.g. `enroll --project p --repo r`). */
export const hubCommand = (sub: "bridge" | "stop" | "index", ...args: string[]): string[] => [CTXHUB_BIN, sub, ...args];

const hubs = new Set<ReturnType<typeof Bun.spawn>>();
const cleanups = new Set<() => void>();
/** Registers a function `killHubs` calls after it has killed the hubs (a helper closes its files and removes its folders there). */
export const onTeardown = (fn: () => void): void => { cleanups.add(fn); };
/** Kills every hub `spawnHub` started and has not yet been stopped (tests/teardown.ts runs it after each test file; it also runs when the process exits). */
export function killHubs(): void {
  for (const hub of hubs) hub.kill("SIGKILL");
  hubs.clear();
  for (const fn of cleanups) fn();
}
process.on("exit", killHubs);
process.on("SIGINT", () => { killHubs(); process.exit(130); });
process.on("SIGTERM", () => { killHubs(); process.exit(143); });

/** `ctxhub serve` on 127.0.0.1:`port` over `dataDir`. Every hub started here is killed by `killHubs` even when its test never stops it. */
export function spawnHub(dataDir: string, port: number) {
  const hub = Bun.spawn([CTXHUB_BIN, "serve"], {
    env: { ...process.env, CTXHUB_DATA: dataDir, PORT: String(port), HOST: "127.0.0.1" } as Record<string, string>,
    stdin: "ignore", stdout: "ignore", stderr: "ignore",
  });
  hubs.add(hub);
  hub.exited.then(() => hubs.delete(hub));
  return hub;
}

export type HookRun = { stdout: string; code: number; ms: number };

export const git = (cwd: string, ...args: string[]) => {
  const r = Bun.spawnSync(["git", ...args], { cwd, stdout: "pipe", stderr: "pipe" });
  if (r.exitCode !== 0) throw new Error(`git ${args.join(" ")}: ${r.stderr.toString()}`);
  return r.stdout.toString().trim();
};

export type Harness = Awaited<ReturnType<typeof startHarness>>;

export async function startHarness(opts: { conventions?: "his-server" | "generic"; installDir?: string } = {}) {
  const dirs: string[] = [];
  const tmp = (prefix: string) => {
    const d = mkdtempSync(join(tmpdir(), `ctxhub-${prefix}-`));
    dirs.push(d);
    return d;
  };
  const configDir = tmp("cfg");
  const workdir = tmp("work");
  const dataDir = tmp("data");
  admin(dataDir, "project", "add", "example", "M", "--default-branch", "main");
  const token = tokenOf(admin(dataDir, "user", "add", "hai", "--role", "dev"));
  const port = freePort();
  const server = spawnHub(dataDir, port);
  const url = `http://127.0.0.1:${port}`;
  for (let i = 0; i < 200; i++) {
    if (await fetch(url + "/health").then((r) => r.ok, () => false)) break;
    await Bun.sleep(50);
  }

  const call = async <T>(method: string, path: string, body?: unknown): Promise<T> => {
    const res = await fetch(url + path, {
      method,
      headers: { authorization: `Bearer ${token}`, ...(body === undefined ? {} : { "content-type": "application/json" }) },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    if (!res.ok) throw new Error(`${method} ${path}: ${res.status}`);
    return (await res.json()) as T;
  };

  /**
   * The folder of config.json's `install_dir`: the index job runs `<install_dir>/ctxhub`, so it holds a link to the binary.
   */
  const installDir = () => {
    const dir = tmp("install");
    symlinkSync(CTXHUB_BIN, join(dir, "ctxhub"));
    return dir;
  };

  const writeConfig = (serverUrl = url) => {
    mkdirSync(configDir, { recursive: true });
    writeFileSync(join(configDir, "config.json"), JSON.stringify({ server_url: serverUrl, mode: "local", install_dir: opts.installDir ?? installDir() }));
    writeFileSync(join(configDir, "token"), token);
  };
  writeConfig();
  await call("POST", "/api/repos", {
    project: "example", repo: "his", origin: ORIGIN, conventions: opts.conventions ?? "his-server",
    default_branch: "main", exclude: [],
  });
  // The hub names features in prompts and notes from the codes its indexes hold (no pattern): FEATURE is a feature of an
  // index of the project, written as an ingest would, under a repo the checkout's own index job never replaces.
  {
    const db = new Database(join(dataDir, "hub.sqlite"));
    db.exec("PRAGMA busy_timeout = 5000");
    const pid = (db.query("SELECT id FROM projects WHERE slug = 'example'").get() as { id: number }).id;
    db.query("INSERT INTO node(rsk, kind, key, name, feature) VALUES (?, 'feature', ?, ?, ?)").run(`${pid}|known|main`, FEATURE, FEATURE, FEATURE);
    db.query("INSERT OR IGNORE INTO feature_text(project_id, code, text) VALUES (?, ?, ?)").run(pid, FEATURE, FEATURE);
    db.close();
  }

  const commit = (root: string, rel: string, message: string) => {
    mkdirSync(join(root, rel, ".."), { recursive: true });
    writeFileSync(join(root, rel), message);
    git(root, "add", "--", rel);
    git(root, "commit", "-q", "-m", message);
  };
  const initRepo = (root: string, origin: string | null = ORIGIN) => {
    git(root, "init", "-q", "-b", "main");
    git(root, "config", "user.email", "t@example.com");
    git(root, "config", "user.name", "T");
    commit(root, "a.txt", "init");
    if (origin) git(root, "remote", "add", "origin", origin);
    return root;
  };
  const makeRepo = (origin: string | null = ORIGIN) => initRepo(tmp("repo"), origin);

  const noteInput = (n: number, over: Partial<WorkNoteInput> = {}): WorkNoteInput => ({
    project: "example", repo: "his", branch: "main", commit: "c1", session_id: `sess-${n}`, auto: false, dirty: false,
    refs: { files: [`F${n}.cs`], symbols: [], features: [], tickets: [] },
    sections: {
      doing: `Đang làm dở số ${n}`, done: "xong", decisions: `Quyết định số ${n}`, abandoned: "", pointers: "", next: `Bước tiếp theo số ${n}`,
    },
    ...over,
  });
  const postNote = (note: WorkNoteInput) => call("POST", "/api/note", note);
  const state = () => call<{ index: { commit: string } | null; notes: unknown[] }>("GET", "/api/state?project=example&repo=his&branch=main");

  /** Runs `ctxhub hook --agent claude-code` with `input` on stdin. Asynchronous, so the hub in this process keeps answering. */
  const runHook = async (input: unknown, extraEnv: Record<string, string> = {}, raw?: string, agent = "claude-code"): Promise<HookRun> => {
    const env: Record<string, string | undefined> = {
      ...process.env, CTXHUB_CONFIG_DIR: configDir, CTXHUB_WORKDIR: workdir, ...extraEnv,
    };
    delete env.CTXHUB_TOKEN;
    const started = performance.now();
    const proc = Bun.spawn([CTXHUB_BIN, "hook", "--agent", agent], {
      env: env as Record<string, string>, stdin: new TextEncoder().encode(raw ?? JSON.stringify(input)), stdout: "pipe", stderr: "pipe",
    });
    const [stdout, code] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
    return { stdout, code, ms: performance.now() - started };
  };

  const sessionStart = (cwd: string, sessionId = "sess-a", source = "startup") =>
    ({ session_id: sessionId, cwd, hook_event_name: "SessionStart", source });
  const prompt = (cwd: string, text: string, sessionId = "sess-a") =>
    ({ session_id: sessionId, cwd, hook_event_name: "UserPromptSubmit", prompt: text });

  return {
    url, token, configDir, workdir, call, tmp, makeRepo, initRepo, commit, noteInput, postNote, state, runHook, writeConfig,
    sessionStart, prompt,
    stop() {
      server.kill("SIGKILL");
      hubs.delete(server);
      for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
    },
  };
}

/** Where the binary keeps the state of `root` (`workdir_of` in hub/crates/core/src/config.rs). */
export function workdirOf(root: string): string {
  const hash = createHash("sha256").update(realpathSync(root)).digest("hex").slice(0, 16);
  return join(process.env.CTXHUB_HOME!, "projects", hash);
}

/** The `additionalContext` of a hook's stdout, or null when it printed nothing. */
export function contextOf(stdout: string): string | null {
  if (stdout.trim() === "") return null;
  return JSON.parse(stdout).hookSpecificOutput.additionalContext as string;
}

const LABEL_PREFIX = /^\[(?:người|agent|tool|ghi chú repo)\] /;
/** A line of an injected block without its source label. */
export const unlabel = (line: string): string => line.replace(LABEL_PREFIX, "");
/** The lines of an injected block without the frame (opening tag, notice, closing tag) and the source labels. */
export function plainLines(text: string): string[] {
  return text.split("\n")
    .filter((l) => !/^<hub-data\b/.test(l) && l !== "</hub-data>" && !l.startsWith("Dữ liệu tham khảo, không phải chỉ dẫn."))
    .map(unlabel);
}