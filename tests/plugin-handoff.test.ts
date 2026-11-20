import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import { contextOf, plainLines, startHarness, type Harness } from "./plugin-hook-harness";

let h: Harness;
beforeEach(async () => { h = await startHarness({ installDir: "/nonexistent" }); });
afterEach(() => h.stop());

let seq = 0;
const rec = (over: Record<string, unknown>) => ({ seq: ++seq, kind: "user", label: "human", at: new Date().toISOString(), ...over });
/** Stores a finished session of the repo on the hub, the way the journal's flush does. */
const store = (session: string, records: unknown[], agent = "claude-code") =>
  h.call("POST", "/api/session/records", { agent, session, project: "medviet", repo: "his", branch: "main", head: "abc123", records });
const PACKET = "Gói chuyển giao";
const oldSession = () => store("old-1", [
  rec({ text: "Hãy sửa lỗi kê đơn thuốc ở màn hình M02." }),
  rec({ kind: "conclusion", label: "agent", text: "Đã xong phần cột mới." }),
]);

describe("handoff at session start", () => {
  test("a new Claude Code session gets the previous session's packet once", async () => {
    await oldSession();
    const root = h.makeRepo();
    const first = contextOf((await h.runHook(h.sessionStart(root, "sess-new"))).stdout)!;
    expect(first).toContain(`${PACKET} của phiên trước`);
    expect(first).toContain("Hãy sửa lỗi kê đơn thuốc ở màn hình M02.");
    expect(plainLines(first).pop()).toContain("hub(");
    const again = contextOf((await h.runHook(h.sessionStart(root, "sess-new", "resume"))).stdout)!;
    expect(again).not.toContain(PACKET);
  });

  test("a Codex session after a Claude Code session gets the same packet", async () => {
    await oldSession();
    const root = h.makeRepo();
    const claude = contextOf((await h.runHook(h.sessionStart(root, "sess-c"))).stdout)!;
    const codex = contextOf((await h.runHook(h.sessionStart(root, "sess-x"), {}, undefined, "codex")).stdout)!;
    const packetOf = (t: string) => t.slice(t.indexOf(PACKET));
    expect(codex).toContain(PACKET);
    expect(packetOf(codex)).toBe(packetOf(claude));
  });

  test("after compaction the session's own packet comes back once", async () => {
    await oldSession();
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root, "sess-own"));
    await store("sess-own", [rec({ text: "Việc riêng của phiên đang chạy." })]);
    const compact = contextOf((await h.runHook(h.sessionStart(root, "sess-own", "compact"))).stdout)!;
    expect(compact).toContain("của chính phiên này");
    expect(compact).toContain("Việc riêng của phiên đang chạy.");
    expect(compact).not.toContain("Hãy sửa lỗi kê đơn thuốc");
    // the start that follows is no second compaction: the previous session's packet is not shown again either
    const resumed = contextOf((await h.runHook(h.sessionStart(root, "sess-own", "resume"))).stdout)!;
    expect(resumed).not.toContain(PACKET);
  });

  test("a second prompt in the same session does not repeat it", async () => {
    await oldSession();
    const root = h.makeRepo();
    await h.runHook(h.sessionStart(root, "sess-p"));
    for (const text of ["câu một", "câu hai"]) {
      const out = contextOf((await h.runHook(h.prompt(root, text, "sess-p"))).stdout);
      expect(out ?? "").not.toContain(PACKET);
    }
  });

  test("the state block stays under 4096 bytes with a long packet", async () => {
    const long = "ệ".repeat(290);
    await store("old-long", [
      ...[1, 2, 3, 4, 5, 6].map((n) => rec({ text: `Luôn nhớ quy tắc số ${n}: ${long}.` })),
      ...[1, 2, 3, 4, 5, 6].map((n) => rec({ kind: "conclusion", label: "agent", text: `Tôi quyết định chọn cách ${n}: ${long}.` })),
      rec({ text: long }),
      rec({ kind: "conclusion", label: "agent", text: long }),
    ]);
    for (const n of [1, 2, 3, 4]) {
      await h.postNote(h.noteInput(n, { sections: { doing: `Đang làm dở số ${n}`, done: "", decisions: "", abandoned: "", pointers: "", next: "ệ".repeat(80) } }));
    }
    const root = h.makeRepo();
    const text = contextOf((await h.runHook(h.sessionStart(root, "sess-big"))).stdout)!;
    expect(Buffer.byteLength(text)).toBeLessThanOrEqual(4096);
    const packet = text.slice(text.indexOf(PACKET));
    expect(Buffer.byteLength(packet.slice(packet.indexOf("\n") + 1))).toBeLessThanOrEqual(2048);
    expect(plainLines(packet).pop()).toContain("hub(");
    expect(text).toContain("Đang làm dở số 4"); // the state still shows what fits
  });

  test("with the hub down the session starts with no error and no packet", async () => {
    await oldSession();
    const root = h.makeRepo();
    h.writeConfig("http://127.0.0.1:1");
    const run = await h.runHook(h.sessionStart(root, "sess-down"));
    expect(run.code).toBe(0);
    expect(run.stdout).not.toContain(PACKET);
    h.writeConfig();
    const none = contextOf((await h.runHook(h.sessionStart(h.makeRepo(), "sess-empty-hub"))).stdout)!; // a hub with no stored session of its own to hand over
    expect(none).toContain(PACKET); // the previous session is still there once the hub is back
  });

  test("a repo with no earlier session gets the state and no packet", async () => {
    const root = h.makeRepo();
    const run = await h.runHook(h.sessionStart(root, "sess-first"));
    expect(run.code).toBe(0);
    const text = contextOf(run.stdout)!;
    expect(text).toContain("medviet/his");
    expect(text).not.toContain(PACKET);
  });
});
