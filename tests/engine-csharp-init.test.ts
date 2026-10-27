import { test, expect } from "bun:test";

test("parseCSharp before initParser throws a clear error", async () => {
  // Query string forces a fresh module instance, so init state from other test files cannot leak in.
  const fresh = "../engine/csharp.ts?uninitialised";
  const { parseCSharp } = (await import(fresh)) as typeof import("../engine/csharp.ts");
  expect(() => parseCSharp("A.cs", "class A {}")).toThrow("parseCSharp called before initParser() resolved");
});
