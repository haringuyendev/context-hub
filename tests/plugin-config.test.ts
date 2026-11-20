import { afterAll, beforeEach, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { readConfig } from "../plugin/core/config";

const dir = mkdtempSync(join(tmpdir(), "ctxhub-cfg-"));
const prev = process.env.CTXHUB_CONFIG_DIR;
process.env.CTXHUB_CONFIG_DIR = dir;
afterAll(() => {
  if (prev === undefined) delete process.env.CTXHUB_CONFIG_DIR; else process.env.CTXHUB_CONFIG_DIR = prev;
  rmSync(dir, { recursive: true, force: true });
});
const write = (fetch_allow: unknown) => writeFileSync(join(dir, "config.json"), JSON.stringify({ server_url: "http://127.0.0.1:7777", fetch_allow }));
beforeEach(() => rmSync(join(dir, "config.json"), { force: true }));

describe("readConfig fetch_allow", () => {
  test("lower-cases, trims and strips a trailing dot", () => {
    write(["GitLab.Medviet.Local", " wiki.local. ", "host.example.."]);
    expect(readConfig()!.fetch_allow).toEqual(["gitlab.medviet.local", "wiki.local", "host.example"]);
  });

  test("drops entries with a port or a scheme, and non-strings or empties", () => {
    write(["gitlab.local:8080", "http://gitlab.local", "https://x.local/", "[::1]:80", "a/b", 5, null, "", "  ", ".", "ok.local"]);
    expect(readConfig()!.fetch_allow).toEqual(["ok.local"]);
  });

  test("keeps a bare IP and ignores a non-array value", () => {
    write(["127.0.0.1"]);
    expect(readConfig()!.fetch_allow).toEqual(["127.0.0.1"]);
    write("gitlab.local");
    expect(readConfig()!.fetch_allow).toBeUndefined();
  });
});
