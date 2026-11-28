import { afterAll } from "bun:test";
import { killHubs } from "./plugin-hook-harness";

// a preload hook runs for every test file, so a hub is killed when its file ends even if the file never stopped it
afterAll(killHubs);
