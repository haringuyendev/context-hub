import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { throwIfSecrets } from "../engine/assemble.ts";
import { buildIndex } from "../engine/build.ts";
import { SecretFoundError } from "../engine/secrets.ts";

const FIXTURE = join(import.meta.dir, "fixtures", "mini-his");
const CONTROLLER = "HIS.API/Controllers/M02/M02F00720Controller.cs";
const dirs: string[] = [];
/** Copy the fixture without local engine state (a `.ctxhub` left by a manual index run). */
const copyFixture = (dest: string) =>
  cpSync(FIXTURE, dest, { recursive: true, filter: (src) => basename(src) !== ".ctxhub" });

async function git(cwd: string, ...args: string[]): Promise<string> {
  const p = Bun.spawn(["git", ...args], { cwd, stdout: "pipe", stderr: "pipe" });
  const [out, err, code] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text(), p.exited]);
  if (code !== 0) throw new Error(`git ${args.join(" ")}: ${err}`);
  return out.trim();
}

function tempDir(): string {
  const dir = mkdtempSync(join(tmpdir(), "ctxhub-build-"));
  dirs.push(dir);
  return dir;
}

async function commitAll(dir: string, message: string): Promise<void> {
  await git(dir, "add", "-A");
  await git(dir, "commit", "-q", "-m", message);
}

/** Fixture copy in a fresh git repo with two commits. */
async function fixtureRepo(): Promise<string> {
  const dir = tempDir();
  copyFixture(dir);
  await git(dir, "init", "-q", "-b", "main");
  await git(dir, "config", "user.name", "Tester");
  await git(dir, "config", "user.email", "t@example.com");
  await git(dir, "config", "commit.gpgsign", "false");
  await commitAll(dir, "chore: import");
  writeFileSync(join(dir, "docs", "notes.md"), "# Notes\n\nM02F00720 ghi chú.\n");
  await commitAll(dir, "docs(M02F00720): notes");
  return dir;
}

const SECRET_CONTROLLER = `namespace HIS.API.Controllers.M02
{
    public class M02F00999Controller : ControllerBase
    {
        public void Connect()
        {
            var password = "supersecret123";
        }
    }
}
`;

beforeEach(() => {
  delete process.env.CTXHUB_WORKDIR;
});

afterEach(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

describe("buildIndex", () => {
  test("fixture repo: features, endpoints, commits, ancestors, no warnings", async () => {
    const dir = await fixtureRepo();
    const { index, stats } = await buildIndex(dir, {});
    const pkg = JSON.parse(readFileSync(join(import.meta.dir, "..", "package.json"), "utf8"));

    expect(index.engine_version).toBe(pkg.version);
    expect(index.branch).toBe("main");
    expect(index.commit).toBe(await git(dir, "rev-parse", "HEAD"));
    expect(index.ancestors).toEqual([await git(dir, "rev-parse", "HEAD~1")]);
    expect(index.commits.length).toBe(2);
    expect(index.warnings).toEqual([]);

    const m02 = index.features.find((f) => f.code === "M02F00720")!;
    expect(m02).toMatchObject({ module: "M02", name: "Chỉ định thuốc, dịch truyền, y lệnh" });
    expect(m02.files).toContain(CONTROLLER);
    expect(m02.files).toContain("docs/specs/M02F00720-spec.md");
    expect(index.features.find((f) => f.code === "IAMF40030")?.name).toBe("Quản lý người dùng");

    expect(index.endpoints.length).toBeGreaterThanOrEqual(1);
    expect(index.handlers.length).toBeGreaterThanOrEqual(1);
    expect(index.services.length).toBeGreaterThanOrEqual(1);
    expect(index.entities.length).toBeGreaterThanOrEqual(1);
    expect(index.migrations.length).toBe(1);
    expect(index.reports.map((r) => r.code)).toEqual(["R04R90001"]);
    expect(index.tests.length).toBe(1);
    expect(index.calls.length).toBeGreaterThanOrEqual(1);
    expect(index.docs.every((d) => d.file.startsWith("docs/"))).toBe(true);

    // body kept only under Controllers/, Features/Command|Query/, Service/
    const withBody = index.symbols.filter((s) => s.body !== undefined).map((s) => s.loc.file);
    expect(withBody).toContain(CONTROLLER);
    expect(withBody.some((f) => f.startsWith("HIS.Tests/"))).toBe(false);
    expect(index.symbols.find((s) => s.id === `${CONTROLLER}#M02F00720Controller.CUPrescription`)?.feature).toBe("M02F00720");

    expect(stats.files).toBe(11);
    expect(stats.parsed).toBe(6);
    expect(stats.cached).toBe(0);
    expect(existsSync(join(dir, ".ctxhub", "cache"))).toBe(true);
  });

  test("second run hits the cache; an edited file and --full are parsed again", async () => {
    const dir = await fixtureRepo();
    process.env.CTXHUB_WORKDIR = join(tempDir(), "work");
    const first = await buildIndex(dir, {});
    const second = await buildIndex(dir, {});
    expect(second.stats.cached).toBe(first.stats.parsed);
    expect(second.stats.parsed).toBe(0);
    expect({ ...second.index, indexed_at: "" }).toEqual({ ...first.index, indexed_at: "" });
    expect(existsSync(join(dir, ".ctxhub"))).toBe(false);

    writeFileSync(join(dir, CONTROLLER), readFileSync(join(dir, CONTROLLER), "utf8") + "\n// edited\n");
    const third = await buildIndex(dir, {});
    expect(third.stats).toMatchObject({ parsed: 1, cached: first.stats.parsed - 1 });

    const full = await buildIndex(dir, { full: true });
    expect(full.stats).toMatchObject({ parsed: first.stats.parsed, cached: 0 });
  });

  test("untracked files are not indexed", async () => {
    const dir = await fixtureRepo();
    mkdirSync(join(dir, ".worktrees", "x"), { recursive: true });
    writeFileSync(join(dir, ".worktrees", "x", "Skill.md"), "# M02F00720\n");
    const { index, stats } = await buildIndex(dir, {});
    expect(stats.files).toBe(11);
    expect(index.docs.some((d) => d.file.includes(".worktrees"))).toBe(false);
  });

  test("a secret in a method body or a doc is redacted line by line and reported as a warning", async () => {
    const dir = await fixtureRepo();
    const file = "HIS.API/Controllers/M02/M02F00999Controller.cs";
    writeFileSync(join(dir, file), SECRET_CONTROLLER);
    writeFileSync(join(dir, "docs", "creds.md"), "# Creds\n\nintro\ntoken: abcdefgh12345\nend\n");
    await commitAll(dir, "feat: connect");
    const { index } = await buildIndex(dir, {});

    expect(JSON.stringify(index)).not.toContain("supersecret123");
    expect(JSON.stringify(index)).not.toContain("abcdefgh12345");
    const body = index.symbols.find((s) => s.id === `${file}#M02F00999Controller.Connect`)!.body!;
    expect(body.split("\n")).toEqual(["{", "/* [ctxhub: redacted password_assign] */", "        }"]);
    expect(index.docs.find((d) => d.file === "docs/creds.md")!.text).toBe("intro\n[ctxhub: redacted password_assign]\nend");
    expect(index.warnings).toEqual([
      { file, reason: "redacted:password_assign:7" },
      { file: "docs/creds.md", reason: "redacted:password_assign:4" },
    ]);
  });

  test("secrets in a signature default, an attribute, a doc heading and a commit message are redacted", async () => {
    const dir = await fixtureRepo();
    const file = "HIS.API/Controllers/M02/M02F00998Controller.cs";
    writeFileSync(
      join(dir, file),
      [
        "namespace HIS.API.Controllers.M02",
        "{",
        '    [Route("api/x?token=abcdefgh12345")]',
        "    public class M02F00998Controller : ControllerBase",
        "    {",
        '        public void Connect(string password = "supersecret123") { }',
        "    }",
        "}",
        "",
      ].join("\n"),
    );
    writeFileSync(join(dir, "docs", "probe.md"), "# Probe\n\n## token: headingsecret99\n\nbody text\n");
    await commitAll(dir, "feat: password=commitsecret77");
    const { index } = await buildIndex(dir, {});
    const head = await git(dir, "rev-parse", "HEAD");

    const json = JSON.stringify(index);
    for (const s of ["abcdefgh12345", "supersecret123", "headingsecret99", "commitsecret77"]) expect(json).not.toContain(s);
    expect(index.warnings.filter((w) => w.reason.startsWith("redacted:"))).toEqual([
      { file, reason: "redacted:password_assign:3" },
      { file, reason: "redacted:password_assign:6" },
      { file: "docs/probe.md", reason: "redacted:password_assign:5" },
      { file: `git:${head}`, reason: "redacted:password_assign:1" },
    ]);
    const cls = index.symbols.find((s) => s.id === `${file}#M02F00998Controller`)!;
    expect(cls.attr_args).toEqual({ Route: "[ctxhub: redacted password_assign]" });
    expect(index.commits[0]!.message).toBe("[ctxhub: redacted password_assign]");
  });

  test("throwIfSecrets throws SecretFoundError when a hit survives redaction", async () => {
    const { index } = await buildIndex(await fixtureRepo(), {});
    expect(() => throwIfSecrets(index, new Map())).not.toThrow();
    const doc = index.docs[0]!;
    doc.text = `a\npassword = "supersecret123"`;
    let err: unknown;
    try {
      throwIfSecrets(index, new Map());
    } catch (e) {
      err = e;
    }
    expect(err).toBeInstanceOf(SecretFoundError);
    expect((err as SecretFoundError).hits).toEqual([{ file: doc.file, line: doc.loc.line + 1, rule: "password_assign" }]);
    expect((err as Error).message).not.toContain("supersecret123");

    // any string leaf is checked, not only bodies and texts
    doc.text = "clean";
    index.endpoints[0]!.route = "api/x?token=abcdefgh12345";
    expect(() => throwIfSecrets(index, new Map())).toThrow(SecretFoundError);
  });

  test("a parse error becomes a warning, not a failure", async () => {
    const dir = tempDir();
    mkdirSync(join(dir, "src"));
    writeFileSync(join(dir, "src", "Broken.cs"), "public class Broken { void X( { }");
    const { index } = await buildIndex(dir, {});
    expect(index.warnings).toEqual([{ file: "src/Broken.cs", reason: "parse_error" }]);
  });

  test("the index is named after the enrolled repo, not the folder or the origin; git names it only without a configured name", async () => {
    const cached = await fixtureRepo(); // remoteless, folder basename is random: enrolled with --name billing
    mkdirSync(join(cached, ".ctxhub"), { recursive: true });
    writeFileSync(join(cached, ".ctxhub", "repo.json"), JSON.stringify({ project: "medviet", repo: "billing", conventions: "his-server" }));
    expect((await buildIndex(cached, {})).index.repo).toBe("billing");

    const own = await fixtureRepo(); // an origin whose last segment differs from the configured name
    await git(own, "remote", "add", "origin", "git@gitlab.example.com:medviet/his-server.git");
    writeFileSync(join(own, "ctxhub.json"), JSON.stringify({ project: "medviet", repo: "his-main" }));
    expect((await buildIndex(own, {})).index.repo).toBe("his-main");

    const bare = await fixtureRepo(); // no configured name: the origin's last segment, as before
    await git(bare, "remote", "add", "origin", "git@gitlab.example.com:medviet/his-server.git");
    expect((await buildIndex(bare, {})).index.repo).toBe("his-server");
  });

  test("non-git directory: walk output as is, empty git metadata", async () => {
    const dir = tempDir();
    copyFixture(dir);
    const { index, stats } = await buildIndex(dir, {});
    expect(stats.files).toBe(10);
    expect(index).toMatchObject({ branch: "", commit: "", ancestors: [], commits: [] });
    expect(index.features.some((f) => f.code === "M02F00720")).toBe(true);
  });

  test("empty repo gives an empty index", async () => {
    const dir = tempDir();
    await git(dir, "init", "-q", "-b", "main");
    const { index, stats } = await buildIndex(dir, {});
    expect(stats).toMatchObject({ files: 0, parsed: 0, cached: 0 });
    expect(index).toMatchObject({ commit: "", features: [], symbols: [], docs: [], warnings: [] });
  });
});
