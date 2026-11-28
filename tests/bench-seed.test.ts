import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { loadQuestions, runBench, type Spawn } from "../bench/run";
import { seedSession, type SeedSpec } from "../bench/seed-session";
import { scoreAnswer } from "../bench/score";
import { Database } from "bun:sqlite";
import { admin, freePort, spawnHub, tokenOf } from "./plugin-hook-harness";

let dir: string;
let server: ReturnType<typeof Bun.serve> | undefined;
beforeEach(() => { dir = mkdtempSync(join(tmpdir(), "bench-seed-")); });
afterEach(() => { server?.stop(true); server = undefined; rmSync(dir, { recursive: true, force: true }); });

const spec: SeedSpec = {
  project: "p", repo: "r", branch: "main", head: "h1",
  records: [
    { kind: "user", label: "human", text: "làm cái này", at: "2026-11-10T09:00:00Z" },
    { kind: "command", label: "tool", text: "bun test", exit_code: 0, at: "2026-11-10T09:01:00Z" },
  ],
};

type Hit = { auth: string | null; url: string; body: any };
function fakeHub(reply: () => Response, hits: Hit[], events: string[] = []): string {
  server = Bun.serve({
    port: 0,
    async fetch(req) {
      hits.push({ auth: req.headers.get("authorization"), url: new URL(req.url).pathname, body: await req.json() });
      events.push("seed");
      return reply();
    },
  });
  return `http://localhost:${server.port}`;
}
const ok = () => Response.json({ stored: 2, duplicates: 0, rejected: 0 });

const claudeStream = (answer: string) => [
  JSON.stringify({ type: "result", is_error: false, result: answer, num_turns: 1, duration_ms: 1, total_cost_usd: 0, usage: { input_tokens: 1, output_tokens: 1 } }),
].join("\n");

function questionsFile(): string {
  writeFileSync(join(dir, "seed.json"), JSON.stringify(spec));
  const file = join(dir, "q.json");
  writeFileSync(file, JSON.stringify([
    { key: "plain", text: "plain?" },
    { key: "cont", text: "continue?", seed: "seed.json" },
  ]));
  return file;
}

describe("bench seed", () => {
  test("seeding posts the records to the hub before the question runs", async () => {
    const hits: Hit[] = [];
    const url = fakeHub(ok, hits);
    await seedSession(url, "tok", spec);
    expect(hits).toHaveLength(1);
    expect(hits[0]!.url).toBe("/api/session/records");
    expect(hits[0]!.auth).toBe("Bearer tok");
    const b = hits[0]!.body;
    expect([b.project, b.repo, b.branch, b.head]).toEqual(["p", "r", "main", "h1"]);
    expect(b.agent).toBeTruthy();
    expect(b.session).toBeTruthy();
    expect(b.records.map((r: any) => r.seq)).toEqual([1, 2]);
    expect(b.records.every((r: any) => typeof r.epoch === "string" && r.epoch !== "")).toBe(true);
    expect(b.records[1].exit_code).toBe(0);
  });

  test("seeding fails loudly on a non-2xx reply or a rejected record", async () => {
    const url = fakeHub(() => new Response("nope", { status: 403 }), []);
    await expect(seedSession(url, "tok", spec)).rejects.toThrow(/403/);
    server!.stop(true);
    const url2 = fakeHub(() => Response.json({ stored: 1, duplicates: 0, rejected: 1 }), []);
    await expect(seedSession(url2, "tok", spec)).rejects.toThrow(/rejected 1/);
  });

  test("a question with seed runs only after seeding succeeds", async () => {
    const events: string[] = [];
    const hits: Hit[] = [];
    const url = fakeHub(ok, hits, events);
    const spawn: Spawn = async (cmd) => { events.push(`run:${cmd.join(" ").includes("continue?") ? "cont" : "plain"}`); return { stdout: claudeStream("a"), code: 0, seconds: 1 }; };
    const base = { outDir: join(dir, "out"), cwd: dir, runs: 1, agents: ["claude" as const], configs: ["none" as const], spawn, hubUrl: url, hubToken: "tok" };
    await runBench({ ...base, questionsFile: questionsFile() });
    expect(events.indexOf("seed")).toBeGreaterThanOrEqual(0);
    expect(events.indexOf("seed")).toBeLessThan(events.indexOf("run:cont"));
    expect(events.filter((e) => e === "seed")).toHaveLength(1);

    // seeding fails: that question is not run, marked broken with the reason, the rest continues
    events.length = 0;
    server!.stop(true);
    fakeHub(() => new Response("boom", { status: 500 }), [], events);
    const failing = { ...base, hubUrl: `http://localhost:${server!.port}`, outDir: join(dir, "out2") };
    const table = await runBench({ ...failing, questionsFile: questionsFile() });
    expect(events).toContain("run:plain");
    expect(events).not.toContain("run:cont");
    expect(table).toContain("plain");
    expect(table).toContain("cont");
    expect(table).toContain("broken 1/1");
    expect(readFileSync(join(dir, "out2", "raw", "claude-none-cont-run1.txt"), "utf8")).toContain("seed failed");
  });

  test("a seeded question without a hub is marked failed and the run continues", async () => {
    const calls: string[] = [];
    const spawn: Spawn = async (cmd) => { calls.push(cmd.join(" ")); return { stdout: claudeStream("a"), code: 0, seconds: 1 }; };
    const table = await runBench({ questionsFile: questionsFile(), outDir: join(dir, "o"), cwd: dir, runs: 1, warmup: 0, agents: ["claude"], configs: ["none"], spawn });
    expect(calls).toHaveLength(1);
    expect(table).toContain("broken 1/1");
  });

  test('the sample "continue" question has an answer key naming the file, the dropped approach and the test command', () => {
    const q = loadQuestions(join(import.meta.dir, "..", "bench", "sample-continue-questions.json")).find((x) => x.seed);
    expect(q).toBeTruthy();
    const key = q!.expected!.join(" | ");
    expect(key).toContain("M02F00720Service.cs");
    expect(key).toContain("static Dictionary");
    expect(key).toContain("dotnet test");
    const seedFile = q!.seed!;
    const seed = JSON.parse(readFileSync(seedFile, "utf8")) as SeedSpec;
    const history = seed.records.map((r) => `${r.text ?? ""} ${r.file ?? ""}`).join("\n");
    expect(scoreAnswer(history, q!.expected).score).toBe(1);
  });
});

describe("bench seed every run (R40)", () => {
  test("two consecutive runs of the seeded question each see the seed as the latest handoff", async () => {
    // a real hub (the `ctxhub serve` binary) in a temporary data folder; the seed is posted to a proxy that forwards it, so the test sees every post
    const dataDir = join(dir, "hub-data");
    admin(dataDir, "project", "add", "p", "P", "--default-branch", "main");
    const token = tokenOf(admin(dataDir, "user", "add", "dev", "--role", "dev"));
    const hubUrl = `http://127.0.0.1:${freePort()}`;
    spawnHub(dataDir, Number(new URL(hubUrl).port)); // killed after the test file by the harness
    for (let i = 0; i < 400 && !(await fetch(hubUrl + "/health").then((r) => r.ok, () => false)); i++) await Bun.sleep(25);
    const db = new Database(join(dataDir, "hub.sqlite"));
    const ingestRecords = async (body: unknown) => {
      const res = await fetch(hubUrl + "/api/session/records", { method: "POST", headers: { authorization: `Bearer ${token}`, "content-type": "application/json" }, body: JSON.stringify(body) });
      return res.json();
    };
    const latestHandoff = async (q: { project: string; repo: string; branch: string }) => {
      const res = await fetch(`${hubUrl}/api/handoff?${new URLSearchParams(q)}`, { headers: { authorization: `Bearer ${token}` } });
      return res.status === 404 ? null : ((await res.json()) as { session: string });
    };
    const posts: any[] = [];
    server = Bun.serve({
      port: 0,
      async fetch(req) {
        const body = await req.json();
        posts.push(body);
        return Response.json(await ingestRecords(body)); // the hub's own dedupe (session_id, epoch, seq) decides
      },
    });
    const url = `http://localhost:${server.port}`;
    const seen: (string | null)[] = [];
    let pluginSession = 0;
    const spawn: Spawn = async (cmd) => {
      if (cmd.join(" ").includes("continue?")) {
        seen.push((await latestHandoff({ project: "p", repo: "r", branch: "main" }))?.session ?? null);
        // the plugin records the bench run itself: it becomes newer than the seed
        await ingestRecords({ agent: "claude-code", session: `run-${++pluginSession}`, project: "p", repo: "r", branch: "main", head: "h1",
          records: [{ seq: 1, epoch: "e", kind: "user", label: "human", text: "continue?", at: new Date().toISOString() }] } as any);
        await Bun.sleep(5); // the next seed is posted strictly later than this recording
      }
      return { stdout: claudeStream("a"), code: 0, seconds: 1 };
    };
    await runBench({ questionsFile: questionsFile(), outDir: join(dir, "o"), cwd: dir, runs: 2, agents: ["claude"], configs: ["none"], spawn, hubUrl: url, hubToken: "tok" });
    const seeds = posts.filter((p) => p.agent === "bench");
    expect(seeds).toHaveLength(2);
    expect(new Set(seeds.map((p) => p.session)).size).toBe(2);
    expect(new Set(seeds.map((p) => p.records[0].epoch)).size).toBe(2);
    expect(seen).toHaveLength(2);
    const idOf = (session: string) => String((db.query("SELECT id FROM session WHERE agent = 'bench' AND agent_session = ?").get(session) as { id: number }).id);
    expect(seen).toEqual(seeds.map((p) => idOf(p.session)));
    expect(pluginSession).toBe(2);
  });

  test("the spawned env keeps the session log off for a plain question and on for a seeded one", async () => {
    const url = fakeHub(ok, []);
    const envs: Record<string, string>[] = [];
    const spawn: Spawn = async (cmd, env) => { envs.push(env); return { stdout: claudeStream("a"), code: 0, seconds: 1 }; };
    await runBench({ questionsFile: questionsFile(), outDir: join(dir, "o-env"), cwd: dir, runs: 1, agents: ["claude"], configs: ["none"], spawn, hubUrl: url, hubToken: "tok" });
    expect(envs.length).toBeGreaterThanOrEqual(2);
    expect(envs.filter((e) => e.CTXHUB_SESSION_LOG === "0").length).toBeGreaterThanOrEqual(1);
    expect(envs.filter((e) => e.CTXHUB_SESSION_LOG === undefined).length).toBe(1);
  });
});
