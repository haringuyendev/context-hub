import { describe, expect, test } from "bun:test";
import { openDb } from "../src/db";
import { HttpError, type AuthUser } from "../src/auth";
import { enrollRepo, findRepoByOrigin, listRepos, normalizeOrigin, type RepoConfig } from "../src/repos";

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
