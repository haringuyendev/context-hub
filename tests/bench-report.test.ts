import { describe, expect, test } from "bun:test";
import { renderTable, summarize, type RunStats } from "../bench/report";

const run = (over: Partial<RunStats> = {}): RunStats => ({
  wallSeconds: 10, rounds: 3, inputTokens: 1000, cachedTokens: 500, outputTokens: 200,
  cost: 0.5, costKind: "usd", toolCalls: {}, gitDenied: 0, broken: false, answer: "", ...over,
});

describe("summarize", () => {
  test("median with min and max of an even and an odd count", () => {
    expect(summarize([3, 1, 2])).toEqual({ median: 2, min: 1, max: 3 });
    expect(summarize([4, 1, 3, 2])).toEqual({ median: 2.5, min: 1, max: 4 });
  });
});

describe("renderTable", () => {
  test('the table prints "chưa chấm" for an unscored question', () => {
    const out = renderTable([{ agent: "claude", config: "hub", question: "Q1", runs: [run()], scores: [null] }]);
    expect(out).toContain("chưa chấm");
    expect(out).toContain("Q1");
  });

  test("the table flags a broken run", () => {
    const out = renderTable([{ agent: "claude", config: "hub", question: "Q2", runs: [run(), run({ broken: true })], scores: [1, 0] }]);
    expect(out).toContain("broken");
  });
});
