#!/usr/bin/env bun
/**
 * Builds the Context Hub plugin for the Antigravity CLI (`agy`) and installs it with `agy plugin install`, along the
 * route docs/hook-contract.md ("Hợp đồng hook Antigravity CLI", item 8) exercised. `agy plugin install` COPIES the
 * directory, so the package carries its own copy of the hook scripts, the bridge and the core they import (`plugin/`
 * imports nothing outside itself): the commands in `hooks.json` and `mcp_config.json` are relative to the installed
 * plugin directory and no path of this checkout or of the user's home ends up in what `agy` reads. The hub's address and
 * token are read by the hooks and the bridge from the hub's own config directory; no environment variable is set.
 * The copy is a snapshot: after changing `plugin/`, build and install again (installing over an installed plugin replaces it).
 *
 *   bun antigravity/install.ts build <dir>   only writes the plugin directory <dir> (absolute path); never starts agy
 *   bun antigravity/install.ts install      builds into a temporary directory, `agy plugin validate --strict`, `agy plugin install`
 *   bun antigravity/install.ts uninstall    `agy plugin uninstall ctxhub`
 */
import { spawn } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { isAbsolute, join, resolve } from "node:path";

const ROOT = resolve(import.meta.dir, "..");
const PLUGIN_SRC = join(ROOT, "plugin");
export const PLUGIN_NAME = "ctxhub";
const MCP_SERVER = "context-hub";
const DESCRIPTION =
  "Context Hub cho Antigravity: nạp trạng thái repo và ghi chú của các phiên trước vào hội thoại, tra cứu theo prompt, ghi nhật ký file sửa, nhắc viết ghi chú khi dừng lượt, và 13 tool MCP của hub (cầu nối stdio). Im lặng ở repo chưa ghi danh.";

const hookCommand = (script: string) => `bun ./hooks/${script} --agent antigravity`;
/** Timeouts in seconds, as the contract measured them: 5 for the hooks that run on every model call, 30 for Stop. */
const hooksJson = () => ({
  [PLUGIN_NAME]: {
    SessionStart: [{ type: "command", command: hookCommand("hook.ts"), timeout: 5 }],
    PreInvocation: [{ type: "command", command: hookCommand("hook.ts"), timeout: 5 }],
    PreToolUse: [{ matcher: "read_file|run_command", hooks: [{ type: "command", command: hookCommand("hook.ts"), timeout: 5 }] }],
    PostToolUse: [{ matcher: "read_file|edit_file|write_file|run_command", hooks: [{ type: "command", command: hookCommand("hook.ts"), timeout: 5 }] }],
    Stop: [{ type: "command", command: hookCommand("stop.ts"), timeout: 30 }],
  },
});
const mcpJson = () => ({ mcpServers: { [MCP_SERVER]: { command: "bun", args: ["./bin/mcp-bridge.ts"], env: {} } } });

const writeJson = (file: string, value: unknown) => writeFileSync(file, JSON.stringify(value, null, 2) + "\n");

function manifestName(dir: string): string | null {
  try { return JSON.parse(readFileSync(join(dir, "plugin.json"), "utf8")).name ?? null; } catch { return null; }
}

/**
 * Writes the plugin directory `dest` (an absolute path). A directory that already holds this plugin is replaced whole;
 * any other non-empty directory is refused and left alone.
 */
export function buildPlugin(dest: string): void {
  if (!isAbsolute(dest)) throw new Error(`${dest} không phải đường dẫn tuyệt đối`);
  if (existsSync(dest)) {
    if (readdirSync(dest).length > 0 && manifestName(dest) !== PLUGIN_NAME) {
      throw new Error(`${dest} đã có và không phải thư mục plugin của Context Hub; không ghi đè.`);
    }
    rmSync(dest, { recursive: true, force: true });
  }
  mkdirSync(join(dest, "hooks"), { recursive: true });
  mkdirSync(join(dest, "bin"), { recursive: true });
  for (const script of ["hook.ts", "stop.ts"]) cpSync(join(PLUGIN_SRC, "hooks", script), join(dest, "hooks", script));
  cpSync(join(PLUGIN_SRC, "bin", "mcp-bridge.ts"), join(dest, "bin", "mcp-bridge.ts"));
  cpSync(join(PLUGIN_SRC, "core"), join(dest, "core"), { recursive: true });
  cpSync(join(PLUGIN_SRC, "templates"), join(dest, "templates"), { recursive: true });

  const version = JSON.parse(readFileSync(join(PLUGIN_SRC, ".claude-plugin", "plugin.json"), "utf8")).version;
  writeJson(join(dest, "plugin.json"), { name: PLUGIN_NAME, version, description: DESCRIPTION });
  writeJson(join(dest, "hooks.json"), hooksJson());
  writeJson(join(dest, "mcp_config.json"), mcpJson());
  cpSync(join(import.meta.dir, "rules"), join(dest, "rules"), { recursive: true });
  cpSync(join(import.meta.dir, "skills"), join(dest, "skills"), { recursive: true });
}

/** Runs `agy <args>`; a stand-in replaces it in tests, which never start agy. */
export type AgyRunner = (args: string[]) => Promise<{ code: number; out: string }>;

const runAgy: AgyRunner = (args) => new Promise((ok, fail) => {
  const proc = spawn("agy", args, { stdio: ["ignore", "pipe", "pipe"] });
  let out = "";
  proc.stdout.on("data", (c) => { out += c; });
  proc.stderr.on("data", (c) => { out += c; });
  proc.on("error", (e) => fail(new Error(`không chạy được agy: ${e.message}`)));
  proc.on("close", (code) => ok({ code: code ?? 1, out }));
});

async function agy(run: AgyRunner, args: string[]): Promise<string> {
  const { code, out } = await run(args);
  if (code !== 0) throw new Error(`agy ${args.slice(0, 2).join(" ")} thất bại (mã ${code}):\n${out.trim()}`);
  return out.trim();
}

/** Builds into a temporary directory, validates, installs over any earlier install; the temporary directory goes afterwards. */
export async function installAntigravity(run: AgyRunner = runAgy): Promise<string> {
  const tmp = mkdtempSync(join(tmpdir(), "ctxhub-agy-"));
  try {
    const dir = join(tmp, PLUGIN_NAME);
    buildPlugin(dir);
    await agy(run, ["plugin", "validate", dir, "--strict"]);
    return await agy(run, ["plugin", "install", dir]);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
}

export async function uninstallAntigravity(run: AgyRunner = runAgy): Promise<string> {
  return agy(run, ["plugin", "uninstall", PLUGIN_NAME]);
}

async function main(): Promise<number> {
  const [action, dir] = process.argv.slice(2);
  if (action === "build" && dir) {
    buildPlugin(resolve(dir));
    console.log(`Đã dựng plugin Context Hub cho Antigravity vào ${resolve(dir)} (chưa chạy agy).`);
    return 0;
  }
  if (action === "install") { console.log(await installAntigravity()); return 0; }
  if (action === "uninstall") { console.log(await uninstallAntigravity()); return 0; }
  console.error("cách dùng: bun antigravity/install.ts build <thư mục tuyệt đối> | install | uninstall");
  return 2;
}

if (import.meta.main) {
  try {
    process.exit(await main());
  } catch (e) {
    console.error(e instanceof Error ? e.message : String(e));
    process.exit(1);
  }
}
