import { describe, expect, test } from "bun:test";
import { syntheticHub } from "./hub-synthetic";

/** `Buffer.byteLength(JSON.stringify(result.tools))` of the 13 tools measured at commit d98756f. */
const BASELINE_BYTES = 15722;

const OLD_TOOLS = [
  "hub_projects", "hub_features", "hub_search", "hub_feature", "hub_symbol", "hub_impact", "hub_timeline",
  "hub_file", "hub_state", "hub_get", "hub_submit", "hub_submit_document", "hub_note",
];

async function listTools(hub: ReturnType<typeof syntheticHub>): Promise<{ name: string }[]> {
  const res = await hub.app.fetch(new Request("http://hub/mcp", {
    method: "POST",
    headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${hub.token}` },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list", params: {} }),
  }));
  return ((await res.json()) as { result: { tools: { name: string }[] } }).result.tools;
}

describe("hub_projects", () => {
  test("hub_projects lists each repo name once, without per-branch detail", async () => {
    const hub = syntheticHub({ features: 1, endpointsPerFeature: 1, repos: 2, branchesPerRepo: 3 });
    const r = await hub.call("hub_projects");
    expect(r.isError).toBe(false);
    expect(r.data).toEqual([{ slug: "syn", name: "Synthetic", default_branch: "main", repos: ["synthetic", "synthetic-2"] }]);
  });

  test("a hub with 23 repos on 37 branches answers in under 1500 bytes", async () => {
    const hub = syntheticHub({ features: 1, endpointsPerFeature: 1, repos: 23, branchesPerRepo: 2 });
    // 46 branches built; drop 9 side branches to leave 23 repos on 37 branches.
    hub.db.run(`DELETE FROM repo_state WHERE rowid IN (SELECT rowid FROM repo_state WHERE branch != 'main' LIMIT 9)`);
    const count = hub.db.query("SELECT COUNT(*) AS n FROM repo_state").get() as { n: number };
    expect(count.n).toBe(37);
    const r = await hub.call("hub_projects");
    expect(r.data[0].repos).toHaveLength(23);
    expect(Buffer.byteLength(r.text)).toBeLessThan(1500);
  });

  test("hub_projects with a repo lists its branches without a source object", async () => {
    const hub = syntheticHub({ features: 1, endpointsPerFeature: 1, repos: 2, branchesPerRepo: 2 });
    const r = await hub.call("hub_projects", { repo: "synthetic-2" });
    expect(r.isError).toBe(false);
    expect(r.data.map((b: { branch: string }) => b.branch)).toEqual(["branch-2", "main"]);
    for (const b of r.data) {
      expect(Object.keys(b).sort()).toEqual(["branch", "commit", "divergent", "repo", "submitted_at", "warnings"]);
      expect(b.repo).toBe("synthetic-2");
      expect(b.divergent).toBe(false);
    }
  });

  test("an unknown repo gives an empty answer with a reason", async () => {
    const hub = syntheticHub();
    const r = await hub.call("hub_projects", { repo: "nope" });
    expect(r.isError).toBe(false);
    expect(r.data).toEqual({ items: [], reason: "repo_not_found" });
  });
});

describe("tool declarations", () => {
  test("the 13 old tool names are present", async () => {
    const names = (await listTools(syntheticHub())).map((t) => t.name);
    for (const name of OLD_TOOLS) expect(names).toContain(name);
  });

  test("tool declarations are at least 30% smaller than 15722 bytes", async () => {
    const tools = (await listTools(syntheticHub())).filter((t) => OLD_TOOLS.includes(t.name));
    const bytes = Buffer.byteLength(JSON.stringify(tools));
    expect(bytes).toBeLessThanOrEqual(0.7 * BASELINE_BYTES);
  });
});

describe("empty answers", () => {
  test("an empty answer of each read tool gives a reason", async () => {
    const hub = syntheticHub();
    const calls: [string, Record<string, unknown>][] = [
      ["hub_projects", { repo: "nope" }],
      ["hub_features", { project: "nope" }],
      ["hub_search", { query: "zzzznomatch" }],
      ["hub_feature", { project: "nope", code: "X" }],
      ["hub_symbol", { project: "nope", name: "Nope" }],
      ["hub_impact", { project: "nope", target: "Nope" }],
      ["hub_timeline", { project: "nope" }],
      ["hub_file", { project: "nope", repo: "r", path: "a.cs" }],
      ["hub_state", { project: "nope", repo: "r" }],
    ];
    for (const [name, args] of calls) {
      const r = await hub.call(name, args);
      expect({ name, isError: r.isError, items: r.data?.items, reason: typeof r.data?.reason }).toEqual({ name, isError: false, items: [], reason: "string" });
    }
  });
});
