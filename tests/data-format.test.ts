/**
 * "One format for every agent": a note written with agent codex is shown by the Claude Code hook. It needs the real hook process and a real
 * hub, so it stays here and runs against the `ctxhub` binary (CTXHUB_BIN). Every other case of the former tests/data-format.test.ts
 * (docs/data-format.md against the field lists and validators, GET /api/format, the returned shapes) is ported to
 * hub/crates/server/tests/data_format.rs.
 */
import { describe, expect, test } from "bun:test";
import { contextOf, startHarness } from "./plugin-hook-harness";

describe("one format for every agent", () => {
  test("a note written with agent codex is shown in a claude-code session's state block", async () => {
    const h = await startHarness({ installDir: "/nonexistent" });
    try {
      await h.postNote(h.noteInput(1, { agent: "codex" }));
      const run = await h.runHook(h.sessionStart(h.makeRepo()));
      expect(run.code).toBe(0);
      const text = contextOf(run.stdout)!;
      expect(text).toContain("Đang làm dở số 1");
      expect(text).toContain("Bước tiếp theo số 1");
    } finally {
      h.stop();
    }
  });
});
