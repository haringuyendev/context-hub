import { describe, expect, test } from "bun:test";
import { formatPerf, median, p95, parsePerfArgs, USAGE, type PerfResult } from "../bench/perf";

describe("bench perf mode", () => {
  test("p95 is the nearest rank and median the lower middle", () => {
    const values = Array.from({ length: 30 }, (_, i) => 30 - i); // 30..1, unsorted
    expect(p95(values)).toBe(29);
    expect(median(values)).toBe(15);
    expect(p95([7])).toBe(7);
  });

  test("the arguments: one side, one or more repos, a hub folder; anything else is the usage", () => {
    const ok = parsePerfArgs(["--side", "rust", "--repo", "a", "--repo", "/b", "--hub", "h", "--out", "o.json"]);
    expect(typeof ok).toBe("object");
    if (typeof ok === "string") throw new Error(ok);
    expect(ok.side).toBe("rust");
    expect(ok.repos.length).toBe(2);
    expect(ok.repos[1]).toBe("/b");
    expect(ok.out?.endsWith("o.json")).toBe(true);
    expect(parsePerfArgs(["--side", "java", "--repo", "a", "--hub", "h"])).toBe(USAGE);
    expect(parsePerfArgs(["--side", "bun", "--hub", "h"])).toBe(USAGE);
    expect(parsePerfArgs(["--side", "bun", "--repo", "a"])).toBe(USAGE);
    expect(parsePerfArgs(["--side", "bun", "--repo"])).toBe(USAGE);
  });

  test("the table has one row per figure", () => {
    const r: PerfResult = {
      side: "bun", migrate_ms: null, server_idle_rss_mb: 52.5, bridge_idle_rss_mb: 17.1,
      hooks: { prompt: { p95_ms: 120, median_ms: 90, runs: 30, context: true } },
      index_full: [{ repo: "/x/his-server", wall_ms: 16700, peak_rss_mb: 992 }],
      hub_tool_p95_ms: { find: 12.3, symbol: 4, impact: 8 },
      hub_tool_target: { project: "medviet", repo: "his-server", symbol: "X.Y", reply_bytes: { find: 100, symbol: 50, impact: 70 } },
    };
    const table = formatPerf(r).replace(/ +/g, " ");
    for (const needle of ["server idle RSS (MB) 52.5", "bridge idle RSS (MB) 17.1", "hook p95 prompt (ms) 120 (median 90, with context)", "index --full his-server 16.7 s, peak 992 MB", "hub find p95 (ms) 12.3"]) {
      expect(table).toContain(needle);
    }
    expect(table).not.toContain("migrate");
    expect(formatPerf({ ...r, side: "rust", migrate_ms: 4200 })).toContain("migrate (ms)");
  });
});
