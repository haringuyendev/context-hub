// On/off switch for the output sandbox. Pure decision: reads env and a few small JSON files, writes nothing.
import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { rootOfDir } from "./repo";

export const RAW_PREFIX = "CTXHUB_RAW=1 ";

/** True when the command opts out of the sandbox: the prefix counts only at the very start. */
export const isRaw = (command: string): boolean => command.startsWith(RAW_PREFIX);

function readJson(file: string): any {
  try { return JSON.parse(readFileSync(file, "utf8")); } catch { return null; }
}

export function contextModeOn(file: string): boolean {
  const plugins = readJson(file)?.enabledPlugins;
  if (!plugins || typeof plugins !== "object") return false;
  return Object.entries(plugins).some(([key, value]) => key.startsWith("context-mode@") && value === true);
}

/** Order: env 0 -> off; env force -> on; ctxhub.json sandbox:false -> off; context-mode enabled -> off; else on. */
export function sandboxMode(cwd: string, env: Record<string, string | undefined> = process.env, home: string = homedir()): "on" | "off" {
  if (env.CTXHUB_SANDBOX === "0") return "off";
  if (env.CTXHUB_SANDBOX === "force") return "on";
  const root = rootOfDir(cwd);
  if (root && readJson(join(root, "ctxhub.json"))?.sandbox === false) return "off";
  const files = [join(home, ".claude", "settings.json")];
  if (root) files.push(join(root, ".claude", "settings.json"), join(root, ".claude", "settings.local.json"));
  return files.some(contextModeOn) ? "off" : "on";
}
