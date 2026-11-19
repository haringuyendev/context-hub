// An agent that runs without a person at the keyboard (codex exec) refuses an MCP tool that needs approval; a tool
// marked read-only is let through. The hub's read tools say they are read-only, its three writing tools do not.
import { afterAll, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createUser } from "../src/auth";
import { openDb } from "../src/db";
import { createApp } from "../src/server";

const dirs: string[] = [];
afterAll(() => dirs.forEach((d) => rmSync(d, { recursive: true, force: true })));

type Tool = { name: string; annotations?: { readOnlyHint?: boolean; destructiveHint?: boolean; openWorldHint?: boolean } };

async function tools(): Promise<Tool[]> {
  const dataDir = mkdtempSync(join(tmpdir(), "ctxhub-annot-"));
  dirs.push(dataDir);
  const db = openDb(":memory:");
  const token = createUser(db, "dev1", "dev").token;
  const res = await createApp({ db, dataDir }).fetch(new Request("http://hub/mcp", {
    method: "POST",
    headers: { "content-type": "application/json", accept: "application/json, text/event-stream", authorization: `Bearer ${token}` },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list", params: {} }),
  }));
  return ((await res.json()) as { result: { tools: Tool[] } }).result.tools;
}

const WRITERS = ["hub_note", "hub_submit", "hub_submit_document"];
/** The entry tool `hub` has one mode that writes (note), so it is not marked read-only. */

describe("tool annotations", () => {
  test("every tool that only reads says so, and none reaches outside the hub", async () => {
    const list = await tools();
    expect(list.length).toBe(14);
    const readers = list.filter((t) => !WRITERS.includes(t.name) && t.name !== "hub");
    expect(readers.length).toBe(10);
    for (const t of readers) expect({ name: t.name, readOnly: t.annotations?.readOnlyHint }).toEqual({ name: t.name, readOnly: true });
    for (const t of list) expect({ name: t.name, openWorld: t.annotations?.openWorldHint }).toEqual({ name: t.name, openWorld: false });
  });

  test("the three tools that write are not marked read-only", async () => {
    const writers = (await tools()).filter((t) => WRITERS.includes(t.name));
    expect(writers.map((t) => t.name).sort()).toEqual(WRITERS);
    for (const t of writers) {
      expect(t.annotations?.readOnlyHint).toBe(false);
      expect(t.annotations?.destructiveHint).toBe(false);
    }
  });
});
