import { describe, expect, test } from "bun:test";
import { HttpError } from "../src/auth";
import { resultCount } from "../src/mcp";
import { MAX_REPLY_BYTES, cutText, decodeCursor, encodeCursor, pageItems, pageObject } from "../src/reply";

const bytes = (v: unknown) => Buffer.byteLength(JSON.stringify(v));
const call = (args: Record<string, unknown> = {}) => ({ tool: "hub_features", args: { project: "his", ...args } });
const rows = (n: number, text = "x".repeat(100)) => Array.from({ length: n }, (_, i) => ({ id: i, text }));
type Paged = { items: { id: number; text: string }[]; more?: { tool: string; args: Record<string, unknown> }; truncated?: true };

function expectCursorError(fn: () => unknown) {
  try {
    fn();
  } catch (e) {
    expect(e).toBeInstanceOf(HttpError);
    expect((e as HttpError).status).toBe(422);
    expect((e as HttpError).message).toBe("invalid_field:cursor");
    return;
  }
  throw new Error("expected HttpError");
}

describe("reply cap and paging", () => {
  test("a list that fits is returned as the plain list", () => {
    const list = rows(5);
    expect(pageItems(list, call())).toEqual(list);
  });

  test("a reply never exceeds 4096 bytes of JSON", () => {
    for (const n of [50, 500, 5000]) {
      const r = pageItems(rows(n), call()) as Paged;
      expect(Array.isArray(r)).toBe(false);
      expect(bytes(r)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
      expect(r.more).toBeDefined();
    }
  });

  test("no item is cut", () => {
    const list = rows(100);
    const r = pageItems(list, call()) as Paged;
    expect(r.truncated).toBeUndefined();
    expect(r.items).toEqual(list.slice(0, r.items.length));
  });

  test("more holds the same tool and arguments plus a cursor", () => {
    const r = pageItems(rows(100), call({ q: "a" })) as Paged;
    expect(r.more!.tool).toBe("hub_features");
    expect(r.more!.args).toMatchObject({ project: "his", q: "a" });
    expect(typeof r.more!.args.cursor).toBe("string");
  });

  test("two pages in a row neither repeat nor skip an item", () => {
    const list = rows(100);
    const seen: number[] = [];
    let start = 0;
    let pages = 0;
    for (;;) {
      const r = pageItems(list, call(), start) as Paged | typeof list;
      pages++;
      const items = Array.isArray(r) ? r : r.items;
      seen.push(...items.map((i) => i.id));
      const more = Array.isArray(r) ? undefined : r.more;
      if (!more) break;
      start = decodeCursor("hub_features", more.args.cursor as string);
    }
    expect(pages).toBeGreaterThan(2);
    expect(seen).toEqual(list.map((i) => i.id));
  });

  test("a cursor made for another tool is refused naming the field", () => {
    expectCursorError(() => decodeCursor("hub_search", encodeCursor("hub_features", 3)));
  });

  test("a cursor that was tampered with is refused naming the field", () => {
    const good = encodeCursor("hub_features", 3);
    expect(decodeCursor("hub_features", good)).toBe(3);
    const json = JSON.parse(Buffer.from(good, "base64url").toString());
    const edited = Buffer.from(JSON.stringify({ ...json, s: 9 })).toString("base64url");
    expectCursorError(() => decodeCursor("hub_features", edited));
    expectCursorError(() => decodeCursor("hub_features", "not-a-cursor"));
    expectCursorError(() => decodeCursor("hub_features", ""));
  });

  test("Vietnamese text is counted in bytes, not characters", () => {
    const vn = rows(60, "Kê đơn thuốc nội trú ".repeat(5));
    const r = pageItems(vn, call()) as Paged;
    expect(bytes(r)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
    expect(JSON.stringify(r).length).toBeLessThan(bytes(r));
    expect(r.items.length).toBeLessThan(60);
  });

  test("one item larger than the cap comes alone, cut on a character boundary, marked truncated", () => {
    const big = { id: 1, text: "Ệ".repeat(5000) };
    const r = pageItems([big, { id: 2, text: "next" }], call()) as Paged;
    expect(r.items).toHaveLength(1);
    expect(r.truncated).toBe(true);
    expect(r.more).toBeDefined();
    expect(bytes(r)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
    expect(r.items[0].text.length).toBeGreaterThan(0);
    expect(/^Ệ+$/.test(r.items[0].text)).toBe(true);
    expect(decodeCursor("hub_features", r.more!.args.cursor as string)).toBe(1);
  });

  test("cutText cuts by character and never splits one", () => {
    expect(cutText("abc", 10)).toBe("abc");
    expect(cutText("Ệ".repeat(10), 7)).toBe("ỆỆ");
    expect(cutText("😀😀", 5)).toBe("😀");
  });

  test("an object that fits gains no key", () => {
    const base = { code: "A01F00001", name: "x", endpoints: [{ a: 1 }], entities: [] as unknown[] };
    const r = pageObject(base, { endpoints: base.endpoints, entities: base.entities }, call());
    expect(r).toEqual(base);
    expect(Object.keys(r)).toEqual(Object.keys(base));
  });

  test("an object that does not fit gains more and stays within the cap", () => {
    const eps = rows(100);
    const base = { code: "A01F00001", endpoints: eps, entities: rows(3) };
    const r = pageObject(base, { endpoints: eps, entities: base.entities }, call()) as typeof base & { more?: { args: Record<string, unknown> } };
    expect(bytes(r)).toBeLessThanOrEqual(MAX_REPLY_BYTES);
    expect(r.code).toBe("A01F00001");
    expect(r.more).toBeDefined();
    const next = pageObject(base, { endpoints: eps, entities: base.entities }, call(), decodeCursor("hub_features", r.more!.args.cursor as string));
    expect((next as typeof base).endpoints[0]).toEqual(eps[(r as typeof base).endpoints.length]);
  });
});

describe("resultCount", () => {
  test("resultCount counts the items of a paged reply", () => {
    expect(resultCount({ items: [1, 2, 3], more: { tool: "t", args: {} } })).toBe(3);
    expect(resultCount([1, 2])).toBe(2);
    expect(resultCount({ items: [], reason: "none" })).toBe(0);
    expect(resultCount({ a: 1 })).toBe(1);
  });
});

describe("syntheticHub", () => {
  test("serves a built hub through the MCP tools", async () => {
    const { syntheticHub } = await import("./hub-synthetic");
    const hub = syntheticHub({ features: 4, endpointsPerFeature: 2, repos: 2, branchesPerRepo: 2 });
    const r = await hub.call("hub_projects");
    expect(r.isError).toBe(false);
    expect(r.text.length).toBeGreaterThan(2);
  });
});
