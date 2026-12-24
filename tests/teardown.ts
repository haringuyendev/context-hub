import { afterAll } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { killHubs } from "./plugin-hook-harness";

// project state goes to a folder of this run, never to the real ~/.ctxhub; the binaries the tests start inherit it
if (!process.env.CTXHUB_HOME) {
  const home = mkdtempSync(join(tmpdir(), "ctxhub-home-"));
  process.env.CTXHUB_HOME = home;
  process.on("exit", () => rmSync(home, { recursive: true, force: true }));
}

// a preload hook runs for every test file, so a hub is killed when its file ends even if the file never stopped it
afterAll(killHubs);
