import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { contextOf, FEATURE, startHarness, type Harness } from "./plugin-hook-harness";

let h: Harness;
beforeEach(async () => { h = await startHarness({ installDir: "/nonexistent" }); });
afterEach(() => h.stop());

const featureNote = (n: number, text = `Làm xong ${FEATURE} số ${n}`) =>
  h.noteInput(n, { refs: { files: [`F${n}.cs`], symbols: [], features: [FEATURE], tickets: [] }, sections: { doing: text, done: "", decisions: "", abandoned: "", pointers: "", next: "" } });

describe("prompt hook", () => {
  test("prompt with a feature code injects the matching item", async () => {
    await h.postNote(featureNote(1));
    const root = h.makeRepo();
    const run = await h.runHook(h.prompt(root, `Sửa tiếp ${FEATURE} giúp tôi`));
    expect(run.code).toBe(0);
    expect(JSON.parse(run.stdout).hookSpecificOutput.hookEventName).toBe("UserPromptSubmit");
    const text = contextOf(run.stdout)!;
    expect(text).toContain(`Làm xong ${FEATURE} số 1`);
    expect(text).toContain("source:");
  });

  test("prompt 'chào em' prints nothing", async () => {
    await h.postNote(featureNote(1));
    const root = h.makeRepo();
    const run = await h.runHook(h.prompt(root, "chào em"));
    expect(run.code).toBe(0);
    expect(run.stdout).toBe("");
  });

  test("the same prompt twice injects once", async () => {
    await h.postNote(featureNote(1));
    const root = h.makeRepo();
    const ask = h.prompt(root, `Sửa tiếp ${FEATURE} giúp tôi`);
    expect(contextOf((await h.runHook(ask)).stdout)).not.toBeNull();
    const journal = JSON.parse(readFileSync(join(h.workdir, "sessions", "sess-a.json"), "utf8"));
    expect(journal.injected.length).toBe(1);
    expect(journal.injected[0]).toMatch(/^note:/);
    expect((await h.runHook(ask)).stdout).toBe("");
    // another session has its own journal and gets the item again
    expect(contextOf((await h.runHook(h.prompt(root, `Sửa tiếp ${FEATURE} giúp tôi`, "sess-b"))).stdout)).not.toBeNull();
  });

  test("prompt hook output is at most 2048 bytes", async () => {
    for (const n of [1, 2, 3]) await h.postNote(featureNote(n, `${FEATURE} ${"ệệệệệệệệ ".repeat(60)}`));
    const root = h.makeRepo();
    const run = await h.runHook(h.prompt(root, `Xem lại ${FEATURE}`));
    const text = contextOf(run.stdout)!;
    expect(Buffer.byteLength(text)).toBeLessThanOrEqual(2048);
    expect(text).toContain("còn nữa");
  });

  test("hub down: prompt exits 0 with empty stdout in under 2 s", async () => {
    const root = h.makeRepo();
    h.writeConfig("http://127.0.0.1:1");
    const run = await h.runHook(h.prompt(root, `Sửa ${FEATURE}`));
    expect(run.code).toBe(0);
    expect(run.stdout).toBe("");
    expect(run.ms).toBeLessThan(2000);
  });

  test("a hub that never answers cannot hold the prompt hook past 2 s", async () => {
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root)); // fills the repo cache while the hub still answers
    const silent = Bun.serve({ port: 0, fetch: () => new Promise<Response>(() => {}) });
    try {
      h.writeConfig(`http://127.0.0.1:${silent.port}`);
      const run = await h.runHook(h.prompt(root, `Sửa ${FEATURE}`));
      expect(run.code).toBe(0);
      expect(run.stdout).toBe("");
      expect(run.ms).toBeLessThan(2000);
    } finally {
      silent.stop(true);
    }
  });

  test("an unknown repo and an empty prompt print nothing", async () => {
    await h.postNote(featureNote(1));
    expect((await h.runHook(h.prompt(h.makeRepo("git@example.com:org/unknown.git"), `Sửa ${FEATURE}`))).stdout).toBe("");
    expect((await h.runHook(h.prompt(h.makeRepo(), "   "))).stdout).toBe("");
  });
});
