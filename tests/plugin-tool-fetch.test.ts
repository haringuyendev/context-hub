import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { openStore, type OutputStore } from "../plugin/core/output-store";
import { LOCAL_TOOLS, type ToolCtx } from "../plugin/core/local-tools";
import { fetchTool, isBlockedAddress } from "../plugin/core/tools/fetch";

const ROOT = resolve(import.meta.dir, "..");
let cfg: string;
let store: OutputStore;
let ctx: ToolCtx;
let prevCfg: string | undefined;

const writeConfig = (extra: object = {}) =>
  writeFileSync(join(cfg, "config.json"), JSON.stringify({ server_url: "http://127.0.0.1:1", mode: "remote", install_dir: ROOT, ...extra }));

beforeEach(() => {
  cfg = mkdtempSync(join(tmpdir(), "ctxhub-fetch-"));
  prevCfg = process.env.CTXHUB_CONFIG_DIR;
  process.env.CTXHUB_CONFIG_DIR = cfg;
  writeConfig();
  store = openStore(join(cfg, "sandbox"));
  ctx = { cwd: cfg, projectDir: cfg, session: "s1", store: () => store };
});
afterEach(() => {
  store.close();
  if (prevCfg === undefined) delete process.env.CTXHUB_CONFIG_DIR; else process.env.CTXHUB_CONFIG_DIR = prevCfg;
  rmSync(cfg, { recursive: true, force: true });
});

type Route = Response | ((url: string) => Response);
/** Fake fetch over a map of exact URLs; records every URL and init asked for. */
function fakeNet(routes: Record<string, Route>, hosts: Record<string, string[]> = {}) {
  const asked: { url: string; init?: RequestInit }[] = [];
  const resolved: string[] = [];
  const fetch = (async (input: any, init?: RequestInit) => {
    const url = typeof input === "string" ? input : input.url ?? String(input);
    asked.push({ url, init });
    const r = routes[url];
    if (!r) return new Response("not found", { status: 404, headers: { "content-type": "text/plain" } });
    return typeof r === "function" ? r(url) : r.clone();
  }) as unknown as typeof globalThis.fetch;
  const resolve = async (host: string) => { resolved.push(host); return hosts[host] ?? ["93.184.216.34"]; };
  return { deps: { fetch, resolve }, asked, resolved };
}
const textResp = (body: string, type = "text/plain", status = 200) => new Response(body, { status, headers: { "content-type": type } });
const redirect = (to: string, status = 302) => new Response(null, { status, headers: { location: to } });
const reply = (r: { content: { text: string }[] }) => JSON.parse(r.content[0]!.text);

describe("isBlockedAddress", () => {
  test("blocked addresses", () => {
    for (const ip of ["127.0.0.1", "127.9.9.9", "10.1.2.3", "192.168.1.1", "172.16.0.1", "172.31.255.255", "169.254.169.254", "0.0.0.0", "100.64.0.1", "224.0.0.1",
      "::1", "::", "fc00::1", "fd12:3456::1", "fe80::1", "febf::1", "::ffff:127.0.0.1", "::ffff:7f00:1", "::ffff:8.8.8.8", "0:0:0:0:0:ffff:a00:1", "ff02::1", "64:ff9b::7f00:1", "not-an-ip", ""]) {
      expect(isBlockedAddress(ip)).toBe(true);
    }
  });
  test("public addresses pass", () => {
    for (const ip of ["93.184.216.34", "8.8.8.8", "172.15.0.1", "172.32.0.1", "2606:2800:220:1:248:1893:25c8:1946", "2001:4860:4860::8888"]) expect(isBlockedAddress(ip)).toBe(false);
  });
});

describe("hub_fetch", () => {
  test("has no readOnlyHint", () => {
    expect((LOCAL_TOOLS.find((t) => t.name === "hub_fetch")!.annotations as any)?.readOnlyHint).toBeUndefined();
  });

  test("fetches text, stores it under the URL as label, and it is findable", async () => {
    const net = fakeNet({ "https://ok.example/doc": textResp("hello zebra-token-9 world\n") });
    const r = await fetchTool({ url: "https://ok.example/doc" }, ctx, net.deps);
    expect(r.isError).toBeFalsy();
    const j = reply(r);
    expect(j).toMatchObject({ label: "https://ok.example/doc", status: 200, bytes: 26 });
    expect(j.chunks).toBeGreaterThan(0);
    expect(store.find("zebra-token-9", { id: j.id }).hits.length).toBe(1);
    expect(net.asked[0]!.init?.redirect).toBe("manual");
  });

  test("a custom label is used, and refetching the same label replaces", async () => {
    const net = fakeNet({ "https://ok.example/a": textResp("first-body-aaa"), "https://ok.example/b": textResp("second-body-bbb") });
    await fetchTool({ url: "https://ok.example/a", label: "page" }, ctx, net.deps);
    const j = reply(await fetchTool({ url: "https://ok.example/b", label: "page" }, ctx, net.deps));
    expect(j.label).toBe("page");
    expect(store.find("first-body-aaa").hits).toEqual([]);
    expect(store.find("second-body-bbb").hits.length).toBe(1);
  });

  test("only http and https", async () => {
    const net = fakeNet({});
    for (const url of ["file:///etc/passwd", "ftp://ok.example/x", "javascript:alert(1)", "not a url", "https://user:pw@ok.example/"]) {
      expect((await fetchTool({ url }, ctx, net.deps)).isError).toBe(true);
    }
    expect(net.asked).toEqual([]);
  });

  test("an internal host is refused before any request; IP literals too", async () => {
    const net = fakeNet({}, { "intranet.example": ["10.0.0.5"], "mixed.example": ["93.184.216.34", "127.0.0.1"] });
    for (const url of ["https://intranet.example/", "https://mixed.example/", "http://127.0.0.1/", "http://[::1]/", "http://2130706433/", "http://169.254.169.254/latest"]) {
      expect((await fetchTool({ url }, ctx, net.deps)).isError).toBe(true);
    }
    expect(net.asked).toEqual([]);
  });

  test("redirect to a blocked address is refused at the redirect", async () => {
    const net = fakeNet({ "https://ok.example/": redirect("http://127.0.0.1/"), "http://127.0.0.1/": textResp("secret") });
    const r = await fetchTool({ url: "https://ok.example/" }, ctx, net.deps);
    expect(r.isError).toBe(true);
    expect(net.asked.map((a) => a.url)).toEqual(["https://ok.example/"]);
  });

  test("redirect to a host that resolves internal is refused; a good redirect (relative) is followed", async () => {
    const net = fakeNet(
      { "https://ok.example/": redirect("https://evil.example/x"), "https://ok.example/rel": redirect("/final"), "https://ok.example/final": textResp("arrived") },
      { "evil.example": ["192.168.0.9"] },
    );
    expect((await fetchTool({ url: "https://ok.example/" }, ctx, net.deps)).isError).toBe(true);
    const good = await fetchTool({ url: "https://ok.example/rel" }, ctx, net.deps);
    expect(good.isError).toBeFalsy();
    expect(store.find("arrived").hits.length).toBe(1);
  });

  test("more than 5 redirects is refused, exactly 5 is fine", async () => {
    const routes: Record<string, Route> = {};
    for (let i = 0; i < 8; i++) routes[`https://ok.example/${i}`] = redirect(`https://ok.example/${i + 1}`);
    routes["https://ok.example/5"] = textResp("end");
    const net = fakeNet(routes);
    expect((await fetchTool({ url: "https://ok.example/0" }, ctx, net.deps)).isError).toBeFalsy();
    routes["https://ok.example/5"] = redirect("https://ok.example/6");
    expect((await fetchTool({ url: "https://ok.example/0" }, ctx, net.deps)).isError).toBe(true);
  });

  test("fetch_allow lets an internal host through, case-insensitive, exact host only", async () => {
    writeConfig({ fetch_allow: ["GitLab.Medviet.Local"] });
    const net = fakeNet({ "https://gitlab.medviet.local/x": textResp("internal page") }, { "gitlab.medviet.local": ["10.0.0.5"], "evil.gitlab.medviet.local": ["10.0.0.6"] });
    expect((await fetchTool({ url: "https://gitlab.medviet.local/x" }, ctx, net.deps)).isError).toBeFalsy();
    expect((await fetchTool({ url: "https://GITLAB.medviet.local/x" }, ctx, net.deps)).isError).toBeFalsy();
    expect((await fetchTool({ url: "https://evil.gitlab.medviet.local/x" }, ctx, net.deps)).isError).toBe(true);
  });

  test("an allowed host does not whitelist the redirect target", async () => {
    writeConfig({ fetch_allow: ["gitlab.medviet.local"] });
    const net = fakeNet({ "https://gitlab.medviet.local/": redirect("http://169.254.169.254/") }, { "gitlab.medviet.local": ["10.0.0.5"] });
    expect((await fetchTool({ url: "https://gitlab.medviet.local/" }, ctx, net.deps)).isError).toBe(true);
  });

  test("non-text content is refused; text-like types are accepted", async () => {
    const net = fakeNet({
      "https://ok.example/img": textResp("PNG", "image/png"),
      "https://ok.example/bin": textResp("x", "application/octet-stream"),
      "https://ok.example/none": new Response("x"),
      "https://ok.example/json": textResp('{"k":"jsonval"}', "application/json; charset=utf-8"),
      "https://ok.example/ld": textResp('{"k":"ldval"}', "application/ld+json"),
      "https://ok.example/xml": textResp("<a>xmlval</a>", "application/xml"),
      "https://ok.example/atom": textResp("<a>atomval</a>", "application/atom+xml"),
    });
    for (const p of ["img", "bin", "none"]) expect((await fetchTool({ url: `https://ok.example/${p}` }, ctx, net.deps)).isError).toBe(true);
    for (const p of ["json", "ld", "xml", "atom"]) expect((await fetchTool({ url: `https://ok.example/${p}` }, ctx, net.deps)).isError).toBeFalsy();
  });

  test("over 5 MB is refused, by content-length and by streamed size", async () => {
    const big = "a".repeat(5 * 1024 * 1024 + 1);
    const net = fakeNet({
      "https://ok.example/cl": new Response("tiny", { headers: { "content-type": "text/plain", "content-length": String(big.length) } }),
      "https://ok.example/stream": textResp(big),
      "https://ok.example/edge": textResp("b".repeat(5 * 1024 * 1024)),
    });
    expect((await fetchTool({ url: "https://ok.example/cl" }, ctx, net.deps)).isError).toBe(true);
    expect((await fetchTool({ url: "https://ok.example/stream" }, ctx, net.deps)).isError).toBe(true);
    expect((await fetchTool({ url: "https://ok.example/edge" }, ctx, net.deps)).isError).toBeFalsy();
  });

  test("HTML loses script, style, comments and tags", async () => {
    const html = "<html><head><style>.x{color:red}</style><script>var leaked=1;</script></head><body><!-- hidden-comment --><h1>Title&amp;Co</h1><p>Body <b>text</b>&nbsp;here</p></body></html>";
    const net = fakeNet({ "https://ok.example/h": textResp(html, "text/html; charset=utf-8") });
    const j = reply(await fetchTool({ url: "https://ok.example/h" }, ctx, net.deps));
    const stored = store.find("Title", { id: j.id }).hits.map((h) => h.text).join("\n");
    expect(stored).toContain("Title&Co");
    expect(stored).toContain("Body text");
    for (const bad of ["leaked", "color:red", "hidden-comment", "<h1>", "<p>"]) expect(stored).not.toContain(bad);
  });

  test("HTTP errors and network errors are errors", async () => {
    const net = fakeNet({ "https://ok.example/500": textResp("oops", "text/plain", 500) });
    expect((await fetchTool({ url: "https://ok.example/500" }, ctx, net.deps)).isError).toBe(true);
    expect((await fetchTool({ url: "https://ok.example/404" }, ctx, net.deps)).isError).toBe(true);
    const boom = { fetch: (async () => { throw new Error("boom"); }) as unknown as typeof fetch, resolve: async () => ["93.184.216.34"] };
    expect((await fetchTool({ url: "https://ok.example/" }, ctx, boom)).isError).toBe(true);
    const noDns = { fetch: net.deps.fetch, resolve: async () => { throw new Error("ENOTFOUND"); } };
    expect((await fetchTool({ url: "https://ok.example/" }, ctx, noDns)).isError).toBe(true);
  });

  test("a request that never answers is aborted", async () => {
    const hang = { fetch: ((_u: any, init?: RequestInit) => new Promise((_res, rej) => init?.signal?.addEventListener("abort", () => rej(new Error("aborted"))))) as unknown as typeof fetch, resolve: async () => ["93.184.216.34"] };
    const t0 = Date.now();
    const r = await fetchTool({ url: "https://slow.example/" }, ctx, { ...hang, timeoutMs: 100 } as any);
    expect(r.isError).toBe(true);
    expect(Date.now() - t0).toBeLessThan(2000);
  });

  test("secrets in the page are masked in the store", async () => {
    const net = fakeNet({ "https://ok.example/s": textResp("api_key = abcdef1234567890abcdef\nmarker-line\n") });
    const j = reply(await fetchTool({ url: "https://ok.example/s" }, ctx, net.deps));
    const stored = store.find("marker-line", { id: j.id }).hits.map((h) => h.text).join("\n");
    expect(stored).not.toContain("abcdef1234567890abcdef");
  });

  test("records local usage and the reply fits the limit with a long URL", async () => {
    const long = "https://ok.example/" + "p".repeat(3000);
    const net = fakeNet({ [long]: textResp("body") });
    const r = await fetchTool({ url: long }, ctx, net.deps);
    expect(Buffer.byteLength(r.content[0]!.text)).toBeLessThanOrEqual(4096);
    expect(store.usageSince(0, "s1").find((u) => u.tool === "hub_fetch")?.calls).toBe(1);
  });
});
