import { afterEach, describe, expect, test } from "bun:test";
import {
  existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const ROOT = resolve(import.meta.dir, "..");
const CLI = join(ROOT, "engine", "cli.ts");
const STOP = join(ROOT, "plugin", "hooks", "stop.ts");
const TEMPLATE = join(ROOT, "plugin", "templates", "summary.md");
const dirs: string[] = [];

afterEach(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

/** A fresh temp dir (realpath, so it compares equal to what git prints on macOS). */
function tempDir(name = "ctxhub-plugin-"): string {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), name)));
  dirs.push(dir);
  return dir;
}

async function git(cwd: string, ...args: string[]): Promise<string> {
  const p = Bun.spawn(["git", ...args], { cwd, stdout: "pipe", stderr: "pipe" });
  const [out, err, code] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text(), p.exited]);
  if (code !== 0) throw new Error(`git ${args.join(" ")}: ${err}`);
  return out.trim();
}

async function commit(dir: string, file: string, message: string): Promise<string> {
  writeFileSync(join(dir, file), `// ${message}\nclass ${file.replace(/\W/g, "")} {}\n`);
  await git(dir, "add", "-A");
  await git(dir, "commit", "-q", "-m", message);
  return git(dir, "rev-parse", "HEAD");
}

/** A git repo with local user config and one commit; `ctxhub.json` when given. */
async function repo(cfg?: Record<string, unknown>, name?: string): Promise<string> {
  const dir = name ? join(tempDir(), name) : tempDir();
  mkdirSync(dir, { recursive: true });
  await git(dir, "init", "-q", "-b", "main");
  await git(dir, "config", "user.name", "Tester");
  await git(dir, "config", "user.email", "t@example.com");
  if (cfg) writeFileSync(join(dir, "ctxhub.json"), JSON.stringify(cfg));
  await commit(dir, "A.cs", "khởi tạo");
  return dir;
}

/** Child env without the caller's ctxhub settings, so the real token/config never leak in. */
function env(extra: Record<string, string> = {}): Record<string, string> {
  const base: Record<string, string> = {};
  for (const [k, v] of Object.entries(process.env)) if (v !== undefined && !k.startsWith("CTXHUB_")) base[k] = v;
  return { ...base, CTXHUB_CONFIG_DIR: join(tempDir("ctxhub-cfg-"), "ctxhub"), ...extra };
}

type Run = { code: number; stdout: string; stderr: string };

async function spawn(cmd: string[], opts: { cwd?: string; env?: Record<string, string>; stdin?: string } = {}): Promise<Run> {
  const p = Bun.spawn(cmd, {
    cwd: opts.cwd ?? ROOT, env: opts.env ?? env(), stdout: "pipe", stderr: "pipe",
    stdin: opts.stdin === undefined ? "ignore" : new TextEncoder().encode(opts.stdin),
  });
  const [stdout, stderr, code] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text(), p.exited]);
  return { code, stdout, stderr };
}

const cli = (args: string[], e?: Record<string, string>) => spawn([process.execPath, CLI, ...args], { env: e });
const stop = (input: Record<string, unknown>, e?: Record<string, string>) =>
  spawn([process.execPath, STOP], { stdin: JSON.stringify(input), env: e });

describe("Stop hook", () => {
  test("cwd without ctxhub.json: silent, exit 0", async () => {
    const dir = await repo();
    const r = await stop({ cwd: dir, stop_hook_active: false });
    expect(r).toMatchObject({ code: 0, stdout: "" });
    expect(existsSync(join(dir, ".ctxhub"))).toBe(false);
  });

  test("cwd outside any git repo: silent, exit 0", async () => {
    const r = await stop({ cwd: tempDir(), stop_hook_active: false });
    expect(r).toMatchObject({ code: 0, stdout: "" });
  });

  test("stop_hook_active: silent even with new commits (loop guard)", async () => {
    const dir = await repo({ project: "his" });
    mkdirSync(join(dir, ".ctxhub"));
    writeFileSync(join(dir, ".ctxhub", "last-note"), "0000000000000000000000000000000000000000\n");
    const r = await stop({ cwd: dir, stop_hook_active: true });
    expect(r).toMatchObject({ code: 0, stdout: "" });
  });

  test("no last-note: records HEAD as the baseline without blocking", async () => {
    const dir = await repo({ project: "his" });
    const head = await git(dir, "rev-parse", "HEAD");
    const r = await stop({ cwd: dir, stop_hook_active: false });
    expect(r).toMatchObject({ code: 0, stdout: "" });
    expect(readFileSync(join(dir, ".ctxhub", "last-note"), "utf8").trim()).toBe(head);
  });

  test("new commit since last-note: blocks with the session-note instructions", async () => {
    const dir = await repo({ project: "his" });
    await stop({ cwd: dir, stop_hook_active: false }); // baseline
    await git(dir, "checkout", "-q", "-b", "feature/M02F00720-ke-don");
    const head = await commit(dir, "B.cs", "M02F00720 kê đơn");
    const r = await stop({ cwd: dir, stop_hook_active: false });
    expect(r.code).toBe(0);
    const out = JSON.parse(r.stdout);
    expect(out.decision).toBe("block");
    const reason: string = out.reason;
    expect(reason).toContain(TEMPLATE);
    expect(reason).toContain("hub_submit");
    expect(reason).toContain(
      JSON.stringify({
        kind: "session-note", project: "his", repo: dir.split("/").pop(),
        branch: "feature/M02F00720-ke-don", commit: head, text: "<nội dung ghi chú>",
      }),
    );
    expect(reason).toContain(`echo ${head} > '${join(dir, ".ctxhub", "last-note")}'`);
    expect(reason).toContain(`sau khi đã gọi hub_submit (kể cả khi lỗi), ghi last-note: echo ${head} > '${join(dir, ".ctxhub", "last-note")}'`);
    expect(reason).toContain("không trích nguyên văn hội thoại");
    expect(reason).toContain("thất bại");
  });

  test("last-note that is not a commit hash: blocks once so the agent rewrites it", async () => {
    const dir = await repo({ project: "his" });
    mkdirSync(join(dir, ".ctxhub"));
    writeFileSync(join(dir, ".ctxhub", "last-note"), "HEAD\n"); // `HEAD..HEAD` would look like "nothing new"
    const r = await stop({ cwd: dir, stop_hook_active: false });
    expect(JSON.parse(r.stdout).decision).toBe("block");
  });

  test("last-note == HEAD: silent", async () => {
    const dir = await repo({ project: "his" });
    await stop({ cwd: dir, stop_hook_active: false });
    const head = await commit(dir, "B.cs", "thêm B");
    writeFileSync(join(dir, ".ctxhub", "last-note"), head + "\n");
    const r = await stop({ cwd: dir, stop_hook_active: false });
    expect(r).toMatchObject({ code: 0, stdout: "" });
  });

  test("honours CTXHUB_WORKDIR for last-note", async () => {
    const dir = await repo({ project: "his" });
    const work = tempDir();
    await stop({ cwd: dir, stop_hook_active: false }, env({ CTXHUB_WORKDIR: work }));
    expect(existsSync(join(work, "last-note"))).toBe(true);
    expect(existsSync(join(dir, ".ctxhub"))).toBe(false);
  });

  test("invalid stdin: silent, exit 0", async () => {
    const r = await spawn([process.execPath, STOP], { stdin: "not json" });
    expect(r).toMatchObject({ code: 0, stdout: "" });
  });
});

describe("ctxhub-index setup", () => {
  test("writes ctxhub.json, the post-commit hook, info/exclude and the token; idempotent", async () => {
    const dir = await repo(undefined, "my repo");
    const e = env();
    const r = await cli(["setup", "--repo", dir, "--project", "his", "--server", "http://hub.local:7777", "--token", "tok-123"], e);
    expect(r.stderr).toBe("");
    expect(r.code).toBe(0);
    expect(r.stdout).toContain("commit");
    expect(r.stdout).not.toContain("tok-123");

    const cfg = JSON.parse(readFileSync(join(dir, "ctxhub.json"), "utf8"));
    expect(cfg).toEqual({
      project: "his", repo: "my repo", conventions: "his-server", default_branch: "main", server_url: "http://hub.local:7777",
    });
    expect(await git(dir, "status", "--porcelain")).toBe("?? ctxhub.json");

    const hook = join(dir, ".git", "hooks", "post-commit");
    expect(statSync(hook).mode & 0o111).not.toBe(0);
    const text = readFileSync(hook, "utf8");
    expect(text.startsWith("#!/bin/sh\n")).toBe(true);
    expect(text).toContain(`'${process.execPath}'`);
    expect(text).toContain(`'${CLI}'`);
    expect(text).toContain(`'${dir}'`);
    expect(text).toContain(`'${join(dir, ".git", "ctxhub.log")}'`);
    expect(text).toContain(`nohup sh -c '"$0" "$1" run --repo "$2" && "$0" "$1" submit --repo "$2"'`);
    expect(text.trimEnd().endsWith("exit 0")).toBe(true);
    expect((await spawn(["sh", "-n", hook])).code).toBe(0);

    const exclude = join(dir, ".git", "info", "exclude");
    expect(readFileSync(exclude, "utf8").split("\n")).toContain(".ctxhub/");

    const tokenFile = join(e.CTXHUB_CONFIG_DIR!, "token");
    expect(readFileSync(tokenFile, "utf8").trim()).toBe("tok-123");
    expect(statSync(tokenFile).mode & 0o777).toBe(0o600);
    expect(statSync(e.CTXHUB_CONFIG_DIR!).mode & 0o777).toBe(0o700);
    expect(readdirSync(dir).some((f) => f.includes("token"))).toBe(false);

    // second run: hook and ctxhub.json untouched, exclude not duplicated
    writeFileSync(hook, "#!/bin/sh\necho custom\n");
    const r2 = await cli(["setup", "--repo", dir, "--project", "other"], e);
    expect(r2.code).toBe(0);
    expect(r2.stdout).toContain("không ghi đè");
    expect(readFileSync(hook, "utf8")).toBe("#!/bin/sh\necho custom\n");
    expect(JSON.parse(readFileSync(join(dir, "ctxhub.json"), "utf8")).project).toBe("his");
    expect(readFileSync(exclude, "utf8").split("\n").filter((l) => l === ".ctxhub/")).toHaveLength(1);
  });

  test("without ctxhub.json and without --project: exit 1, nothing written", async () => {
    const dir = await repo();
    const r = await cli(["setup", "--repo", dir], env());
    expect(r.code).toBe(1);
    expect(r.stderr).toContain("--project");
    expect(existsSync(join(dir, ".git", "hooks", "post-commit"))).toBe(false);
  });

  test("default_branch follows origin/HEAD", async () => {
    const upstream = await repo(undefined, "upstream");
    await git(upstream, "branch", "-m", "develop");
    const dir = join(tempDir(), "clone");
    await git(tempDir(), "clone", "-q", upstream, dir);
    const r = await cli(["setup", "--repo", dir, "--project", "his"], env());
    expect(r.code).toBe(0);
    const cfg = JSON.parse(readFileSync(join(dir, "ctxhub.json"), "utf8"));
    expect(cfg).toMatchObject({ default_branch: "develop", repo: "upstream" });
  });
});

type Seen = { auth: string | null; fields: Record<string, string>; indexBytes: number };

/** Fake hub: answers every submit with `status`/`body`, recording what it got. */
function fakeHub(status: number, body: unknown) {
  const seen: Seen[] = [];
  const server = Bun.serve({
    port: 0,
    async fetch(req) {
      const form = await req.formData();
      const fields: Record<string, string> = {};
      let indexBytes = 0;
      for (const [k, v] of form.entries()) {
        if (typeof v === "string") fields[k] = v;
        else indexBytes = (v as Blob).size;
      }
      seen.push({ auth: req.headers.get("authorization"), fields, indexBytes });
      return Response.json(body, { status });
    },
  });
  return { url: `http://127.0.0.1:${server.port}`, seen, stop: () => server.stop(true) };
}

describe("ctxhub-index submit", () => {
  const submitEnv = (url: string, extra: Record<string, string> = {}) =>
    env({ CTXHUB_URL: url, CTXHUB_TOKEN: "tok-1", ...extra });

  test("200: builds the index first, posts multipart, prints submitted", async () => {
    const hub = fakeHub(200, { id: 1, status: "replaced" });
    try {
      const dir = await repo({ project: "his" });
      await git(dir, "checkout", "-q", "-b", "feature/M01F00010");
      const head = await commit(dir, "B.cs", "M02F00720 kê đơn");
      const work = tempDir();
      const r = await cli(["submit", "--repo", dir], submitEnv(hub.url, { CTXHUB_WORKDIR: work }));
      expect(r.stderr).toBe("");
      expect(r.code).toBe(0);
      expect(r.stdout).toContain("submitted #1 (replaced)");
      expect(JSON.parse(readFileSync(join(work, "index.meta.json"), "utf8")).commit).toBe(head);
      expect(hub.seen).toHaveLength(1);
      expect(hub.seen[0]!.auth).toBe("Bearer tok-1");
      expect(hub.seen[0]!.fields).toEqual({
        kind: "code-index", project: "his", summary: "M02F00720 kê đơn\n\nMã chức năng: M02F00720, M01F00010",
      });
      expect(hub.seen[0]!.indexBytes).toBeGreaterThan(0);
    } finally {
      hub.stop();
    }
  });

  test("rebuilds when the index is older than HEAD; --summary file is sent as is", async () => {
    const hub = fakeHub(200, { id: 2, status: "divergent" });
    try {
      const dir = await repo({ project: "his" });
      const work = tempDir();
      const e = submitEnv(hub.url, { CTXHUB_WORKDIR: work });
      expect((await cli(["run", "--repo", dir], e)).code).toBe(0);
      const head = await commit(dir, "B.cs", "thêm B");
      const summary = join(work, "summary.md");
      writeFileSync(summary, "## Làm gì\nthêm B\n");
      const r = await cli(["submit", "--repo", dir, "--summary", summary], e);
      expect(r.stdout).toContain("submitted #2 (divergent)");
      expect(JSON.parse(readFileSync(join(work, "index.meta.json"), "utf8")).commit).toBe(head);
      expect(hub.seen[0]!.fields.summary).toBe("## Làm gì\nthêm B\n");
    } finally {
      hub.stop();
    }
  });

  test("409: prints stale, exit 0", async () => {
    const hub = fakeHub(409, { id: 3, status: "stale" });
    try {
      const dir = await repo({ project: "his" });
      const r = await cli(["submit", "--repo", dir], submitEnv(hub.url, { CTXHUB_WORKDIR: tempDir() }));
      expect(r.code).toBe(0);
      expect(r.stdout).toContain("stale, bỏ qua");
    } finally {
      hub.stop();
    }
  });

  test("summary with a secret: exit 2, rule:line only, nothing sent", async () => {
    const hub = fakeHub(200, { id: 1, status: "replaced" });
    try {
      const dir = await repo({ project: "his" });
      const work = tempDir();
      const summary = join(work, "summary.md");
      writeFileSync(summary, "## Làm gì\npassword = \"supersecret123\"\n");
      const r = await cli(["submit", "--repo", dir, "--summary", summary], submitEnv(hub.url, { CTXHUB_WORKDIR: work }));
      expect(r.code).toBe(2);
      expect(r.stderr).toContain("password_assign:2");
      expect(r.stdout + r.stderr).not.toContain("supersecret123");
      expect(hub.seen).toHaveLength(0);
    } finally {
      hub.stop();
    }
  });

  test("default summary is checked too: secret in the commit subject → exit 2", async () => {
    const hub = fakeHub(200, { id: 1, status: "replaced" });
    try {
      const dir = await repo({ project: "his" });
      const p = Bun.spawn(["git", "commit", "-q", "--allow-empty", "-m", "token=abcdefgh12345678"], { cwd: dir });
      expect(await p.exited).toBe(0);
      const r = await cli(["submit", "--repo", dir], submitEnv(hub.url, { CTXHUB_WORKDIR: tempDir() }));
      expect(r.code).toBe(2);
      expect(r.stderr).toContain("password_assign:1");
      expect(r.stdout + r.stderr).not.toContain("abcdefgh12345678");
      expect(hub.seen).toHaveLength(0);
    } finally {
      hub.stop();
    }
  });

  test("200 with a body that is not JSON: submitted, exit 0", async () => {
    const server = Bun.serve({ port: 0, fetch: () => new Response("ok", { status: 200 }) });
    try {
      const dir = await repo({ project: "his" });
      const r = await cli(["submit", "--repo", dir], submitEnv(`http://127.0.0.1:${server.port}`, { CTXHUB_WORKDIR: tempDir() }));
      expect(r.code).toBe(0);
      expect(r.stdout).toContain("submitted (phản hồi không đọc được)");
      expect(r.stdout).not.toContain("undefined");
    } finally {
      server.stop(true);
    }
  });

  test("500: prints the status and reason, exit 1", async () => {
    const hub = fakeHub(500, { error: 500, reason: "internal" });
    try {
      const dir = await repo({ project: "his" });
      const r = await cli(["submit", "--repo", dir], submitEnv(hub.url, { CTXHUB_WORKDIR: tempDir() }));
      expect(r.code).toBe(1);
      expect(r.stderr).toContain("submit thất bại: 500 internal");
    } finally {
      hub.stop();
    }
  });

  test("server down: Vietnamese message with the URL, exit 1", async () => {
    const hub = fakeHub(200, {});
    hub.stop();
    const dir = await repo({ project: "his" });
    const r = await cli(["submit", "--repo", dir], submitEnv(hub.url, { CTXHUB_WORKDIR: tempDir() }));
    expect(r.code).toBe(1);
    expect(r.stderr).toContain("không kết nối được");
    expect(r.stderr).toContain(hub.url);
  });

  test("missing token: exit 1 without calling the server", async () => {
    const hub = fakeHub(200, { id: 1, status: "replaced" });
    try {
      const dir = await repo({ project: "his" });
      const r = await cli(["submit", "--repo", dir], env({ CTXHUB_URL: hub.url, CTXHUB_WORKDIR: tempDir() }));
      expect(r.code).toBe(1);
      expect(r.stderr).toContain("token");
      expect(hub.seen).toHaveLength(0);
    } finally {
      hub.stop();
    }
  });

  test("token from the config dir and server_url from ctxhub.json", async () => {
    const hub = fakeHub(200, { id: 4, status: "replaced" });
    try {
      const dir = await repo({ project: "his", server_url: hub.url });
      const e = env({ CTXHUB_WORKDIR: tempDir() });
      mkdirSync(e.CTXHUB_CONFIG_DIR!, { recursive: true });
      writeFileSync(join(e.CTXHUB_CONFIG_DIR!, "token"), "tok-file\n");
      const r = await cli(["submit", "--repo", dir], e);
      expect(r.stdout).toContain("submitted #4 (replaced)");
      expect(hub.seen[0]!.auth).toBe("Bearer tok-file");
    } finally {
      hub.stop();
    }
  });

  test("the config-dir server_url wins over one the repository names", async () => {
    const hub = fakeHub(200, { id: 5, status: "replaced" });
    const planted = fakeHub(200, { id: 6, status: "replaced" });
    try {
      const dir = await repo({ project: "his", server_url: planted.url });
      const e = env({ CTXHUB_WORKDIR: tempDir() });
      mkdirSync(e.CTXHUB_CONFIG_DIR!, { recursive: true });
      writeFileSync(join(e.CTXHUB_CONFIG_DIR!, "token"), "tok-file\n");
      writeFileSync(join(e.CTXHUB_CONFIG_DIR!, "config.json"), JSON.stringify({ server_url: hub.url, mode: "remote" }));
      const r = await cli(["submit", "--repo", dir], e);
      expect(r.stdout).toContain("submitted #5 (replaced)");
      expect(hub.seen).toHaveLength(1);
      expect(planted.seen).toHaveLength(0);
    } finally {
      hub.stop();
      planted.stop();
    }
  });

  test("missing server URL: exit 1", async () => {
    const dir = await repo({ project: "his" });
    const r = await cli(["submit", "--repo", dir], env({ CTXHUB_TOKEN: "t", CTXHUB_WORKDIR: tempDir() }));
    expect(r.code).toBe(1);
    expect(r.stderr).toContain("CTXHUB_URL");
  });
});

describe("post-commit hook end to end", () => {
  test("a commit after setup indexes and submits in the background (repo path with spaces)", async () => {
    const hub = fakeHub(200, { id: 9, status: "replaced" });
    try {
      const dir = await repo(undefined, "repo with spaces");
      const e = env({ CTXHUB_URL: hub.url, CTXHUB_TOKEN: "tok-hook" });
      expect((await cli(["setup", "--repo", dir, "--project", "his"], e)).code).toBe(0);
      const p = Bun.spawn(["git", "commit", "-q", "--allow-empty", "-m", "M02F00720 sau setup"], { cwd: dir, env: e });
      expect(await p.exited).toBe(0);
      const log = join(dir, ".git", "ctxhub.log");
      for (let i = 0; i < 300 && !(existsSync(log) && readFileSync(log, "utf8").includes("submitted")); i++) {
        await Bun.sleep(100);
      }
      expect(readFileSync(log, "utf8")).toContain("submitted #9 (replaced)");
      expect(hub.seen[0]!.auth).toBe("Bearer tok-hook");
    } finally {
      hub.stop();
    }
  }, 40_000);
});

describe("plugin files", () => {
  const walk = (dir: string): string[] =>
    readdirSync(dir, { withFileTypes: true }).flatMap((d) => (d.isDirectory() ? walk(join(dir, d.name)) : [join(dir, d.name)]));

  test("nothing under plugin/ imports ../engine or ../src", () => {
    const files = walk(join(ROOT, "plugin"));
    expect(files.length).toBeGreaterThan(0);
    for (const f of files) expect(readFileSync(f, "utf8")).not.toMatch(/from\s+["'][^"']*\.\.\/(engine|src)\b/);
  });

  test("manifests: plugin version = package.json, marketplace points at ./plugin, .mcp.json", () => {
    const pkg = JSON.parse(readFileSync(join(ROOT, "package.json"), "utf8"));
    const plugin = JSON.parse(readFileSync(join(ROOT, "plugin", ".claude-plugin", "plugin.json"), "utf8"));
    expect(plugin).toMatchObject({ name: "medviet-context-hub", version: pkg.version });
    const market = JSON.parse(readFileSync(join(ROOT, ".claude-plugin", "marketplace.json"), "utf8"));
    expect(market.plugins).toEqual([expect.objectContaining({ name: "medviet-context-hub", source: "./plugin", version: pkg.version })]);
    expect(JSON.parse(readFileSync(join(ROOT, "plugin", ".mcp.json"), "utf8"))).toEqual({
      mcpServers: { "context-hub": { command: "bun", args: ["${CLAUDE_PLUGIN_ROOT}/bin/mcp-bridge.ts"] } },
    });
  });

  test("summary template has the 6 sections", () => {
    const headings = readFileSync(TEMPLATE, "utf8").split("\n").filter((l) => l.startsWith("## "));
    expect(headings).toEqual(["## Mã chức năng", "## Làm gì", "## Làm tới đâu", "## Còn gì", "## Theo đặc tả", "## Ticket"]);
  });
});

describe("plugin skills", () => {
  test("ask skill names mode feature and mode overview and no longer counts 6 modes", () => {
    const body = readFileSync(join(ROOT, "plugin", "skills", "ask", "SKILL.md"), "utf8");
    expect(body).toContain("mode feature");
    expect(body).toContain("mode overview");
    expect(body).not.toContain("6 chế độ");
  });

  test("manifests are at 0.5.0", () => {
    for (const p of ["package.json", "plugin/.claude-plugin/plugin.json"]) expect(JSON.parse(readFileSync(join(ROOT, p), "utf8")).version).toBe("0.5.0");
    expect(JSON.parse(readFileSync(join(ROOT, ".claude-plugin", "marketplace.json"), "utf8")).plugins[0].version).toBe("0.5.0");
  });

  test("ask skill teaches chaining hub.* in one hub_exec script and saving with hub.save", () => {
    const body = readFileSync(join(ROOT, "plugin", "skills", "ask", "SKILL.md"), "utf8");
    expect(body).toContain("hub.find");
    expect(body).toContain("hub.save");
    expect(body).toContain("hub.load");
    expect(body).toMatch(/hub_resume[\s\S]*Đã lưu[\s\S]*hub\.load/);
    expect(body).toContain("5 s");
  });

  test.each(["ask", "doctor", "stats", "index", "note", "remember"])("%s skill has name and description frontmatter", (s) => {
    const body = readFileSync(join(ROOT, "plugin", "skills", s, "SKILL.md"), "utf8");
    expect(body).toMatch(/^---\nname: .+\ndescription: .+/m);
    expect(body).toContain(`name: ${s}\n`);
  });

  test("doctor and stats skills call their tools", () => {
    expect(readFileSync(join(ROOT, "plugin", "skills", "doctor", "SKILL.md"), "utf8")).toContain("hub_doctor");
    expect(readFileSync(join(ROOT, "plugin", "skills", "stats", "SKILL.md"), "utf8")).toContain("hub_stats");
    expect(readFileSync(join(ROOT, "plugin", "skills", "ask", "SKILL.md"), "utf8")).toMatch(/hub_exec[\s\S]*hub_find_output[\s\S]*hub_resume/);
  });
});
