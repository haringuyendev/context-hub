import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { runScript } from "../plugin/core/script-run.ts";
import { openStore } from "../plugin/core/output-store.ts";

let root: string, cfg: string, work: string, tmpDir: string;
let hub: ReturnType<typeof Bun.serve>;
let hubCalls: any[];
let hubReply: (body: any) => Promise<unknown> | unknown;
const saved: Record<string, string | undefined> = {};

const hubText = (payload: unknown) => ({ content: [{ type: "text", text: JSON.stringify(payload) }] });
const writeConfig = (serverUrl: string, extra: object = {}) => {
  writeFileSync(join(cfg, "config.json"), JSON.stringify({ server_url: serverUrl, mode: "remote", install_dir: resolve(import.meta.dir, ".."), ...extra }));
  writeFileSync(join(cfg, "token"), "tok-secret-xyz");
};
const run = (language: "javascript" | "typescript" | "shell", code: string, timeoutMs?: number) => runScript({ language, code, cwd: work, tmpDir, projectDir: work, session: "s1", timeoutMs });

beforeAll(() => {
  root = realpathSync(mkdtempSync(join(tmpdir(), "ctxhub-sdk-")));
  tmpDir = join(root, "tmp");
  mkdirSync(tmpDir, { recursive: true });
  for (const k of ["CTXHUB_CONFIG_DIR", "CTXHUB_TOKEN", "HOME"]) saved[k] = process.env[k];
});
afterAll(() => {
  for (const [k, v] of Object.entries(saved)) { if (v === undefined) delete process.env[k]; else process.env[k] = v; }
  rmSync(root, { recursive: true, force: true });
});
beforeEach(() => {
  cfg = join(root, `cfg-${Math.random().toString(36).slice(2)}`);
  work = join(root, `work-${Math.random().toString(36).slice(2)}`);
  mkdirSync(cfg, { recursive: true });
  mkdirSync(work, { recursive: true });
  process.env.CTXHUB_CONFIG_DIR = cfg;
  process.env.HOME = join(cfg, "home");
  delete process.env.CTXHUB_TOKEN;
  hubCalls = [];
  hubReply = () => hubText({ items: [] });
  hub = Bun.serve({
    port: 0,
    hostname: "127.0.0.1",
    async fetch(req) {
      const body = await req.json().catch(() => ({}));
      hubCalls.push({ auth: req.headers.get("authorization"), body });
      return Response.json({ jsonrpc: "2.0", id: body.id, result: await hubReply(body) });
    },
  });
  writeConfig(`http://127.0.0.1:${hub.port}`);
});
afterEach(() => {
  hub.stop(true);
});

describe("hub in scripts", () => {
  test("hub.find calls the hub tool and returns parsed items", async () => {
    hubReply = () => hubText({ items: [{ name: "a" }, { name: "b" }] });
    const r = await run("javascript", 'console.log((await hub.find("AddPrescription")).items.length)');
    expect(r.output).toBe("2\n");
    expect(r.exit_code).toBe(0);
    expect(hubCalls[0].auth).toBe("Bearer tok-secret-xyz");
    expect(hubCalls[0].body.params).toMatchObject({ name: "hub", arguments: { mode: "find", q: "AddPrescription" } });
  });

  test("hub.symbol and hub.impact use their modes; typescript works too", async () => {
    hubReply = () => hubText({ symbol: { name: "X" } });
    const r = await run("typescript", 'const s: any = await hub.symbol("Foo.Bar"); const i: any = await hub.impact("Foo.Bar"); console.log(s.symbol.name, i.symbol.name)');
    expect(r.output).toBe("X X\n");
    expect(hubCalls.map((c) => c.body.params.arguments.mode)).toEqual(["symbol", "impact"]);
    expect(hubCalls[1].body.params.arguments.q).toBe("Foo.Bar");
  });

  test("hub.search finds an output already stored", async () => {
    const s = openStore();
    await s.put({ session: "s1", label: "build log", text: "error CS1002 in Prescription.cs" });
    s.close();
    const r = await run("javascript", 'const r = hub.search("CS1002"); console.log(r.hits.length, r.hits[0].label, r.hits[0].text.includes("Prescription.cs"))');
    expect(r.output).toBe("1 build log true\n");
    const none = await run("javascript", 'console.log(hub.search("zzznotthere").hits.length)');
    expect(none.output).toBe("0\n");
  });

  test("hub.read reads in the project, by lines, and refuses secrets and outside paths", async () => {
    writeFileSync(join(work, "a.txt"), "l0\nl1\nl2\nl3");
    writeFileSync(join(work, ".env"), "KEY=1");
    writeFileSync(join(root, "x"), "outside");
    const r = await run(
      "javascript",
      `console.log(JSON.stringify(hub.read("a.txt")), JSON.stringify(hub.read("a.txt", { offset: 1, limit: 2 })));
for (const p of [".env", "../x"]) { try { hub.read(p); console.log("no error"); } catch (e) { console.log(e.message); } }`,
    );
    expect(r.output).toBe('"l0\\nl1\\nl2\\nl3" "l1\\nl2"\ntừ chối: file chứa secret\npath phải nằm trong thư mục dự án\n');
  });

  test("hub.fetch refuses internal addresses and reads an allowed host", async () => {
    const refused = await run("javascript", 'try { await hub.fetch("http://127.0.0.1:1/"); console.log("no error"); } catch (e) { console.log(e.message); }');
    expect(refused.output).toContain("địa chỉ nội bộ");
    const page = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: () => new Response("hello page", { headers: { "content-type": "text/plain" } }) });
    try {
      writeConfig(`http://127.0.0.1:${hub.port}`, { fetch_allow: ["127.0.0.1"] });
      const ok = await run("javascript", `const r = await hub.fetch("http://127.0.0.1:${page.port}/"); console.log(r.status, r.text)`);
      expect(ok.output).toBe("200 hello page\n");
    } finally {
      page.stop(true);
    }
  });

  test("hub down: hub.find throws a Vietnamese error within 6 s, without the token", async () => {
    const dead = Bun.serve({ port: 0, hostname: "127.0.0.1", fetch: () => new Response("x") });
    const port = dead.port;
    dead.stop(true);
    writeConfig(`http://127.0.0.1:${port}`);
    const t0 = Date.now();
    const r = await run("javascript", 'try { await hub.find("x"); } catch (e) { console.log(e.message); }');
    expect(Date.now() - t0).toBeLessThan(6000);
    expect(r.output).toContain("hub không phản hồi");
    expect(r.output).not.toContain("tok-secret-xyz");
  });

  test("a hub that hangs is cut at 5 s", async () => {
    hubReply = () => new Promise(() => {});
    const t0 = Date.now();
    const r = await run("javascript", 'try { await hub.find("x"); } catch (e) { console.log(e.message); }');
    expect(Date.now() - t0).toBeLessThan(6500);
    expect(r.output).toContain("hub không phản hồi");
  }, 15_000);

  test("a refusal from the hub becomes an error", async () => {
    hubReply = () => ({ content: [{ type: "text", text: "no access" }], isError: true });
    const r = await run("javascript", 'try { await hub.symbol("Foo"); } catch (e) { console.log(e.message); }');
    expect(r.output).toBe("hub từ chối: no access\n");
  });

  test("shell scripts are unchanged: no hub", async () => {
    const r = await run("shell", 'echo "$CTXHUB_SDK_PROJECT"; echo ok');
    expect(r.output).toBe("\nok\n");
  });
});

describe("named results in scripts", () => {
  test("script A saves, script B loads; list shows it", async () => {
    const a = await run("javascript", 'const r = await hub.save("endpoints", [1,2,3]); console.log(r.bytes)');
    expect(a.output).toBe("7\n");
    const b = await run("javascript", 'console.log(hub.load ? (await hub.load("endpoints")).length : "no", (await hub.list()).map((x) => x.name).join(","), await hub.load("nope"))');
    expect(b.output).toBe("3 endpoints undefined\n");
  });

  test("big value and bad name throw Vietnamese errors", async () => {
    const r = await run("javascript", `
      for (const f of [() => hub.save("big", "x".repeat(1048576)), () => hub.save("bad name", 1)]) {
        try { await f(); console.log("no throw"); } catch (e) { console.log(e.message); }
      }`);
    expect(r.output).toContain("tối đa 1 MB");
    expect(r.output).toContain("tên phải dài 1-80");
    expect(r.output).not.toContain("no throw");
  });

  test("secrets are masked on load; other project does not see the value", async () => {
    await run("javascript", 'await hub.save("k", { aws: "AKIA" + "ABCDEFGHIJKLMNOP" })');
    const r = await run("javascript", 'console.log(JSON.stringify(await hub.load("k")))');
    expect(r.output).not.toContain("ABCDEFGHIJKLMNOP");
    expect(r.output).toContain("REDACTED");
    const other = join(root, `other-${Math.random().toString(36).slice(2)}`);
    mkdirSync(other, { recursive: true });
    const o = await runScript({ language: "javascript", code: 'console.log(await hub.load("k"), (await hub.list()).length)', cwd: other, tmpDir, projectDir: other, session: "s2" });
    expect(o.output).toBe("undefined 0\n");
  });
});

describe("ask skill example (A2)", () => {
  const skill = () => {
    const md = require("node:fs").readFileSync(join(import.meta.dir, "..", "plugin", "skills", "ask", "SKILL.md"), "utf8") as string;
    const blocks = [...md.matchAll(/```javascript\n([\s\S]*?)```/g)].map((m) => m[1]!);
    const b = blocks.find((x) => x.includes("hub.save"));
    if (!b) throw new Error("no example script with hub.save in SKILL.md");
    return b;
  };
  const realImpact = { target: "OrderService", resolution: "by-name", counts: { symbols: 2 }, levels: [{ depth: 1, symbols: [{ name: "OrdersController" }] }], risk: "low" };

  test("a real impact reply (no items field) is saved", async () => {
    hubReply = (b: any) => hubText(b.params?.arguments?.mode === "impact" ? realImpact : { symbol: { name: "OrderService" } });
    const r = await run("javascript", skill() + '\nconsole.log("loaded", JSON.stringify(await hub.load("impact-orderservice")) !== undefined)');
    expect(r.exit_code).toBe(0);
    expect(r.output).toContain("loaded true");
    const s = openStore(join(cfg, "sandbox"));
    try { expect((s.loadNamed(work, "impact-orderservice") as any).imp.target).toBe("OrderService"); } finally { s.close(); }
  });

  test("an empty reply (items [] + reason) or ambiguous candidates saves nothing", async () => {
    for (const body of [{ items: [], reason: "không có" }, { reason: "mơ hồ", candidates: [{ name: "A" }, { name: "B" }] }]) {
      hubReply = () => hubText(body);
      const r = await run("javascript", skill());
      expect(r.exit_code).toBe(0);
      const s = openStore(join(cfg, "sandbox"));
      try { expect(s.loadNamed(work, "impact-orderservice")).toBeUndefined(); } finally { s.close(); }
    }
  });
});
