import { describe, expect, test } from "bun:test";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openDb } from "../src/db";
import { createUser, HttpError, type AuthUser } from "../src/auth";
import { enrollRepo, findRepoByOrigin, findRepoByPath, listRepos, normalizeOrigin, type RepoConfig } from "../src/repos";
import { createApp } from "../src/server";

const admin: AuthUser = { id: 1, name: "admin", role: "admin" };
const dev: AuthUser = { id: 2, name: "dev", role: "dev" };
const ba: AuthUser = { id: 3, name: "ba", role: "ba" };

const cfg = (over: Partial<RepoConfig> = {}): RepoConfig => ({
  project: "medviet", repo: "his-server", origin: "git@gitlab.example.com:medviet/his-server.git",
  conventions: "his-server", default_branch: "develop", exclude: ["bin", "obj"], feature_regex: "X(\\d+)", ...over,
});

function hub() {
  const db = openDb(":memory:");
  db.query("INSERT INTO projects(slug, name, default_branch) VALUES ('medviet', 'MedViet', 'main')").run();
  db.query("INSERT INTO projects(slug, name, default_branch) VALUES ('other', 'Other', 'main')").run();
  return db;
}
const err = (f: () => unknown) => { try { f(); } catch (e) { return e as HttpError; } throw new Error("no error"); };

describe("normalizeOrigin", () => {
  test("ssh, https and ssh:// forms agree", () => {
    for (const u of [
      "git@gitlab.example.com:medviet/his-server.git",
      "https://user@GitLab.example.com/medviet/his-server.git/",
      "ssh://git@gitlab.example.com/medviet/his-server",
      "http://gitlab.example.com/medviet/his-server/",
    ]) expect(normalizeOrigin(u)).toBe("gitlab.example.com/medviet/his-server");
  });
  test("keeps port and path case; lower-cases host only", () => {
    expect(normalizeOrigin("https://Host.Example.com:8443/Group/Repo.git")).toBe("host.example.com:8443/Group/Repo");
  });
  test("credentials in the URL never reach the stored origin, even with an @ inside them", () => {
    for (const u of [
      "https://user:made-up-secret@example.test/group/repo.git",
      "https://oauth2:made-up@secret@example.test/group/repo.git",
      "ssh://user:made-up-secret@example.test/group/repo.git",
    ]) expect(normalizeOrigin(u)).toBe("example.test/group/repo");
  });
  test("non-URL input is trimmed with lower-cased host", () => {
    expect(normalizeOrigin("  Local-Dir  ")).toBe("local-dir");
    expect(normalizeOrigin(" Host/Some/Path ")).toBe("host/Some/Path");
  });
});

describe("enrollRepo", () => {
  test("enroll creates then reuses", () => {
    const db = hub();
    const a = enrollRepo(db, dev, cfg());
    const b = enrollRepo(db, dev, cfg());
    expect(a.created).toBe(true);
    expect(b.created).toBe(false);
    expect(b.id).toBe(a.id);
  });
  test("re-enrolling updates the stored config", () => {
    const db = hub();
    enrollRepo(db, dev, cfg());
    const r = enrollRepo(db, dev, cfg({ conventions: "generic", default_branch: "main", exclude: ["dist"], feature_regex: "Y(\\d+)" }));
    expect(r.created).toBe(false);
    expect(findRepoByOrigin(db, "gitlab.example.com/medviet/his-server")).toEqual(
      cfg({ origin: "gitlab.example.com/medviet/his-server", conventions: "generic", default_branch: "main", exclude: ["dist"], feature_regex: "Y(\\d+)" }),
    );
  });
  test("same origin in another project is refused", () => {
    const db = hub();
    enrollRepo(db, dev, cfg());
    const e = err(() => enrollRepo(db, dev, cfg({ project: "other" })));
    expect(e.status).toBe(409);
    expect(e.message).toBe("origin_in_other_project");
  });
  test("admin enrolling into a missing project creates it; dev gets 404", () => {
    const db = hub();
    const e = err(() => enrollRepo(db, dev, cfg({ project: "new" })));
    expect(e.status).toBe(404);
    expect(e.message).toBe("project_not_found");
    enrollRepo(db, admin, cfg({ project: "new" }));
    expect(db.query("SELECT name, default_branch FROM projects WHERE slug = 'new'").get()).toEqual({ name: "new", default_branch: "develop" });
  });
  test("ba may not enrol", () => {
    expect(err(() => enrollRepo(hub(), ba, cfg())).status).toBe(403);
  });
});

describe("lookup", () => {
  test("findRepoByOrigin returns the stored config and null for unknown", () => {
    const db = hub();
    enrollRepo(db, dev, cfg());
    expect(findRepoByOrigin(db, "https://GitLab.example.com/medviet/his-server.git")).toEqual(
      cfg({ origin: "gitlab.example.com/medviet/his-server" }),
    );
    expect(findRepoByOrigin(db, "git@gitlab.example.com:nobody/else.git")).toBeNull();
  });
  test("listRepos filters by project", () => {
    const db = hub();
    enrollRepo(db, dev, cfg());
    enrollRepo(db, dev, cfg({ project: "other", repo: "x", origin: "git@h:o/x.git" }));
    expect(listRepos(db).length).toBe(2);
    expect(listRepos(db, "other").map((r) => r.repo)).toEqual(["x"]);
  });
});

describe("repo name uniqueness", () => {
  test("new origin with a name already used in the project is refused", () => {
    const db = hub();
    enrollRepo(db, dev, cfg());
    const e = err(() => enrollRepo(db, dev, cfg({ origin: "git@gitlab.example.com:medviet/other.git" })));
    expect(e.status).toBe(409);
    expect(e.message).toBe("repo_name_taken");
    expect(listRepos(db).length).toBe(1);
  });
  test("same name in a different project is allowed", () => {
    const db = hub();
    enrollRepo(db, dev, cfg());
    enrollRepo(db, dev, cfg({ project: "other", origin: "git@h:o/x.git" }));
    expect(listRepos(db).length).toBe(2);
  });
  test("re-enrolling an origin under a different name is refused and changes nothing", () => {
    const db = hub();
    enrollRepo(db, dev, cfg());
    const e = err(() => enrollRepo(db, dev, cfg({ repo: "renamed", default_branch: "zzz" })));
    expect(e.status).toBe(409);
    expect(e.message).toBe("repo_name_mismatch");
    const stored = findRepoByOrigin(db, cfg().origin)!;
    expect(stored.repo).toBe("his-server");
    expect(stored.default_branch).toBe("develop");
  });
  test("a refused enrolment by admin leaves no new project behind", () => {
    const db = hub();
    enrollRepo(db, dev, cfg());
    const count = () => (db.query("SELECT COUNT(*) AS n FROM projects").get() as { n: number }).n;
    const before = count();
    expect(err(() => enrollRepo(db, admin, cfg({ project: "brand-new" }))).message).toBe("origin_in_other_project");
    expect(count()).toBe(before);
  });
});

describe("enrollRepo input validation", () => {
  const rows = (db: ReturnType<typeof hub>) => (db.query("SELECT COUNT(*) AS n FROM repos").get() as { n: number }).n;
  const bad = (over: Record<string, unknown>) => cfg(over as Partial<RepoConfig>);

  test("unknown conventions is refused and nothing is written", () => {
    const db = hub();
    const e = err(() => enrollRepo(db, dev, bad({ conventions: "rails" })));
    expect([e.status, e.message]).toEqual([422, "invalid_field:conventions"]);
    expect(rows(db)).toBe(0);
  });
  test("exclude must be an array of strings", () => {
    const db = hub();
    for (const exclude of ["bin", [1], ["bin", null], null]) {
      const e = err(() => enrollRepo(db, dev, bad({ exclude })));
      expect([e.status, e.message]).toEqual([422, "invalid_field:exclude"]);
    }
    expect(rows(db)).toBe(0);
  });
  test("empty project, repo, origin or default_branch is refused", () => {
    const db = hub();
    for (const name of ["project", "repo", "origin", "default_branch"]) {
      const e = err(() => enrollRepo(db, dev, bad({ [name]: "" })));
      expect([e.status, e.message]).toEqual([422, `missing_field:${name}`]);
    }
    expect(rows(db)).toBe(0);
  });
  test("a refused admin enrolment leaves no new project behind", () => {
    const db = hub();
    const count = () => (db.query("SELECT COUNT(*) AS n FROM projects").get() as { n: number }).n;
    const before = count();
    err(() => enrollRepo(db, admin, bad({ project: "brand-new", conventions: "rails" })));
    expect(count()).toBe(before);
  });
});

describe("repos without a remote, identified by path", () => {
  const A = "/Users/dev/work/billing";
  const B = "/Users/dev/other/billing";
  const pathCfg = (over: Partial<RepoConfig> = {}) => cfg({ repo: "billing", origin: "", local_path: A, ...over });

  function app() {
    const db = hub();
    const token = createUser(db, "dev", "dev").token;
    const server = createApp({ db, dataDir: mkdtempSync(join(tmpdir(), "ctxhub-data-")) });
    const call = (method: string, path: string, body?: unknown) =>
      server.fetch(new Request(`http://hub${path}`, {
        method,
        headers: { authorization: `Bearer ${token}`, ...(body === undefined ? {} : { "content-type": "application/json" }) },
        body: body === undefined ? undefined : JSON.stringify(body),
      }));
    return { db, call };
  }
  const q = (path: string) => `/api/repo?path=${encodeURIComponent(path)}`;

  test("a repo without an origin enrols by its path and is found by that path", () => {
    const db = hub();
    expect(enrollRepo(db, dev, pathCfg()).created).toBe(true);
    expect(enrollRepo(db, dev, pathCfg({ conventions: "generic" })).created).toBe(false);
    expect(findRepoByPath(db, A)).toEqual(pathCfg({ conventions: "generic" }));
    expect(findRepoByPath(db, A + "/")).not.toBeNull(); // a trailing slash is the same folder
    expect(findRepoByPath(db, B)).toBeNull();
    expect(findRepoByPath(db, "relative/path")).toBeNull();
    expect(listRepos(db).map((r) => [r.origin, r.local_path])).toEqual([["", A]]);
  });

  test("a second folder with a taken name is refused; --move rebinds a path repo and keeps its notes", async () => {
    const { call } = app();
    const body = { project: "medviet", repo: "billing", origin: "", local_path: A, conventions: "generic", default_branch: "main", exclude: [], feature_regex: "" };
    expect((await call("POST", "/api/repos", body)).status).toBe(200);
    const note = {
      project: "medviet", repo: "billing", branch: "main", commit: "c1", session_id: "s1", auto: false, dirty: false,
      refs: { files: ["a.cs"], symbols: [], features: [], tickets: [] },
      sections: { doing: "dang lam do", done: "", decisions: "", abandoned: "", pointers: "", next: "buoc tiep theo" },
    };
    expect((await call("POST", "/api/note", note)).status).toBe(200);

    const taken = await call("POST", "/api/repos", { ...body, local_path: B });
    expect([taken.status, await taken.json()]).toEqual([409, { error: 409, reason: "repo_name_taken" }]);

    const moved = await call("POST", "/api/repos", { ...body, local_path: B, move: true });
    expect([moved.status, (await moved.json() as { created: boolean }).created]).toEqual([200, false]);
    expect(((await (await call("GET", q(B))).json()) as RepoConfig).repo).toBe("billing");
    expect((await call("GET", q(A))).status).toBe(404);
    const state = await (await call("GET", "/api/state?project=medviet&repo=billing&branch=main")).json() as { notes: { sections: { doing: string } }[] };
    expect(state.notes.map((n) => n.sections.doing)).toEqual(["dang lam do"]);
  });

  test("move to a path another repo already holds is refused", () => {
    const db = hub();
    enrollRepo(db, dev, pathCfg());
    enrollRepo(db, dev, pathCfg({ repo: "payroll", local_path: B }));
    const e = err(() => enrollRepo(db, dev, pathCfg({ local_path: B }), { move: true }));
    expect([e.status, e.message]).toEqual([409, "repo_name_mismatch"]);
    expect(findRepoByPath(db, A)?.repo).toBe("billing");
  });

  test("move rebinds a repo that has an origin to a path; a known identity under the same name is a plain update", () => {
    const db = hub();
    enrollRepo(db, dev, cfg({ repo: "billing" }));
    expect(enrollRepo(db, dev, cfg({ repo: "billing" }), { move: true }).created).toBe(false);
    expect(enrollRepo(db, dev, pathCfg(), { move: true }).created).toBe(false);
    expect(listRepos(db).map((r) => [r.repo, r.origin, r.local_path])).toEqual([["billing", "", A]]);
  });

  test("move rebinds path to origin, origin to path and origin to another origin, one row throughout", () => {
    const db = hub();
    const first = enrollRepo(db, dev, pathCfg()).id;
    const taken = err(() => enrollRepo(db, dev, cfg({ repo: "billing" })));
    expect([taken.status, taken.message]).toEqual([409, "repo_name_taken"]); // without --move nothing changes
    expect(enrollRepo(db, dev, cfg({ repo: "billing" }), { move: true })).toEqual({ id: first, created: false });
    expect(findRepoByOrigin(db, "gitlab.example.com/medviet/his-server")?.repo).toBe("billing");
    expect(findRepoByPath(db, A)).toBeNull();
    expect(enrollRepo(db, dev, cfg({ repo: "billing", origin: "https://git.new.example/team/billing.git" }), { move: true }).id).toBe(first);
    expect(findRepoByOrigin(db, "gitlab.example.com/medviet/his-server")).toBeNull();
    expect(findRepoByOrigin(db, "git.new.example/team/billing")?.repo).toBe("billing");
    expect(enrollRepo(db, dev, pathCfg({ local_path: B }), { move: true }).id).toBe(first);
    expect(listRepos(db).map((r) => [r.repo, r.origin, r.local_path])).toEqual([["billing", "", B]]);
  });

  test("move to an identity another repo holds is refused, in this project or another", () => {
    const db = hub();
    enrollRepo(db, dev, pathCfg());
    enrollRepo(db, dev, cfg({ repo: "his-server" }));
    enrollRepo(db, admin, cfg({ project: "other", repo: "x", origin: "git@gitlab.example.com:other/x.git" }));
    const same = err(() => enrollRepo(db, dev, cfg({ repo: "billing" }), { move: true }));
    expect([same.status, same.message]).toEqual([409, "repo_name_mismatch"]);
    const other = err(() => enrollRepo(db, dev, cfg({ repo: "billing", origin: "git@gitlab.example.com:other/x.git" }), { move: true }));
    expect([other.status, other.message]).toEqual([409, "origin_in_other_project"]);
    const known = err(() => enrollRepo(db, dev, cfg({ repo: "billing" })));
    expect([known.status, known.message]).toEqual([409, "repo_name_mismatch"]);
    expect(findRepoByPath(db, A)?.repo).toBe("billing");
  });

  test("a note submitted before a move is in the state after it: path to origin, then origin to path", async () => {
    const { call } = app();
    const body = { project: "medviet", repo: "billing", origin: "", local_path: A, conventions: "generic", default_branch: "main", exclude: [], feature_regex: "" };
    expect((await call("POST", "/api/repos", body)).status).toBe(200);
    const note = (session_id: string, doing: string) => ({
      project: "medviet", repo: "billing", branch: "main", commit: "c1", session_id, auto: false, dirty: false,
      refs: { files: ["a.cs"], symbols: [], features: [], tickets: [] },
      sections: { doing, done: "", decisions: "", abandoned: "", pointers: "", next: "" },
    });
    const doings = async () => ((await (await call("GET", "/api/state?project=medviet&repo=billing&branch=main")).json()) as
      { notes: { sections: { doing: string } }[] }).notes.map((n) => n.sections.doing);
    expect((await call("POST", "/api/note", note("s1", "truoc khi co remote"))).status).toBe(200);

    const toOrigin = await call("POST", "/api/repos", { ...body, origin: "git@gitlab.example.com:medviet/billing.git", local_path: undefined, move: true });
    expect(toOrigin.status).toBe(200);
    expect((await call("GET", `/api/repo?origin=${encodeURIComponent("gitlab.example.com/medviet/billing")}`)).status).toBe(200);
    expect((await call("GET", q(A))).status).toBe(404);
    expect(await doings()).toEqual(["truoc khi co remote"]);

    expect((await call("POST", "/api/note", note("s2", "sau khi co remote"))).status).toBe(200);
    const toPath = await call("POST", "/api/repos", { ...body, local_path: B, move: true });
    expect(toPath.status).toBe(200);
    expect(((await (await call("GET", q(B))).json()) as RepoConfig).repo).toBe("billing");
    expect(await doings()).toEqual(["sau khi co remote", "truoc khi co remote"]);
  });

  test("local_path is required without an origin, refused with one, and must be absolute", () => {
    const db = hub();
    expect(err(() => enrollRepo(db, dev, cfg({ origin: "" }))).message).toBe("missing_field:origin");
    expect(err(() => enrollRepo(db, dev, cfg({ local_path: A }))).message).toBe("invalid_field:local_path");
    expect(err(() => enrollRepo(db, dev, pathCfg({ local_path: "rel/dir" }))).message).toBe("invalid_field:local_path");
    expect(listRepos(db)).toHaveLength(0);
  });

  test("an origin that starts with local: is refused and never matches a path repo", async () => {
    const { db, call } = app();
    enrollRepo(db, dev, pathCfg());
    for (const origin of [`local:${A}`, ` LOCAL:${A} `, "https://local:/Users/dev/work/billing"]) {
      const e = err(() => enrollRepo(db, dev, cfg({ repo: "x", origin })));
      expect([e.status, e.message]).toEqual([422, "invalid_field:origin"]);
      const res = await call("GET", `/api/repo?origin=${encodeURIComponent(origin)}`);
      expect([res.status, await res.json()]).toEqual([422, { error: 422, reason: "invalid_field:origin" }]);
    }
    expect(listRepos(db)).toHaveLength(1);
  });

  test("GET /api/repo needs exactly one of origin and path", async () => {
    const { call } = app();
    expect((await call("GET", "/api/repo")).status).toBe(422);
    expect((await call("GET", `/api/repo?origin=x&path=${encodeURIComponent(A)}`)).status).toBe(422);
    expect((await call("GET", q(A))).status).toBe(404);
  });

  test("an origin repo answers with no local_path and a path repo with an empty origin", async () => {
    const { call } = app();
    const base = { project: "medviet", conventions: "generic", default_branch: "main", exclude: [], feature_regex: "" };
    await call("POST", "/api/repos", { ...base, repo: "his", origin: "https://example.com/org/his.git" });
    await call("POST", "/api/repos", { ...base, repo: "billing", local_path: A });
    const byOrigin = await (await call("GET", "/api/repo?origin=" + encodeURIComponent("https://example.com/org/his.git"))).json() as Record<string, unknown>;
    expect("local_path" in byOrigin).toBe(false);
    expect(byOrigin.origin).toBe("example.com/org/his");
    expect(await (await call("GET", q(A))).json()).toMatchObject({ repo: "billing", origin: "", local_path: A });
  });
});
