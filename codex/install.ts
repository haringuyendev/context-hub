#!/usr/bin/env bun
/**
 * Installs the Context Hub hooks, MCP server and skill into a Codex home, along the route docs/hook-contract.md
 * ("Codex CLI", item 8) exercised: user-level `<home>/hooks.json`, trust granted through `codex app-server`
 * `config/batchWrite`, and `[mcp_servers.ctxhub]` in `config.toml`. Nothing is copied from plugin/: the hooks and the
 * bridge run from this checkout. The user's own entries are kept; installing twice changes nothing; uninstall removes
 * only what install added. No token goes into Codex's config: the bridge reads it from the hub's config directory.
 *
 *   bun codex/install.ts install   --codex-home <dir>     (or CODEX_HOME=<dir>)
 *   bun codex/install.ts uninstall --codex-home <dir>
 */
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, rmdirSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const ROOT = resolve(import.meta.dir, "..");
const HOOK = join(ROOT, "plugin", "hooks", "hook.ts");
const STOP = join(ROOT, "plugin", "hooks", "stop.ts");
const BRIDGE = join(ROOT, "plugin", "bin", "mcp-bridge.ts");
const SKILL_SOURCE = join(import.meta.dir, "skills", "ctxhub", "SKILL.md");
export const MCP_NAME = "ctxhub";
/** The line that marks the skill file as this installer's. */
const SKILL_MARK = "<!-- ctxhub: cài bởi codex/install.ts -->";

export type HookInfo = { key: string; command: string; currentHash: string; sourcePath: string; trustStatus: string };
export type ConfigEdit = { keyPath: string; mergeStrategy: "replace" | "upsert"; value: unknown };
/** The three `codex app-server` requests the installer needs; a stand-in replaces it in tests. */
export type AppServer = {
  hooksList(): Promise<HookInfo[]>;
  readConfig(): Promise<Record<string, any>>;
  batchWrite(edits: ConfigEdit[]): Promise<void>;
};

const sq = (s: string): string => `'${s.replaceAll("'", `'\\''`)}'`;
const command = (script: string): string => `bun ${sq(script)} --agent codex`;
const OURS = /^bun '.+\/plugin\/hooks\/(hook|stop)\.ts' --agent codex$/;

type HookEntry = { type: "command"; command: string; timeout: number };
type HookGroup = { matcher?: string; hooks: HookEntry[] };
/** Timeouts in seconds; SessionEnd is clamped to 3 by Codex and its work runs detached anyway. */
const REGISTRATION: [event: string, group: HookGroup][] = [
  ["SessionStart", { hooks: [{ type: "command", command: command(HOOK), timeout: 5 }] }],
  ["UserPromptSubmit", { hooks: [{ type: "command", command: command(HOOK), timeout: 5 }] }],
  ["PreToolUse", { matcher: "^Bash$", hooks: [{ type: "command", command: command(HOOK), timeout: 5 }] }],
  ["PostToolUse", { matcher: "apply_patch|^Bash$", hooks: [{ type: "command", command: command(HOOK), timeout: 5 }] }],
  ["Stop", { hooks: [{ type: "command", command: command(STOP), timeout: 30 }] }],
  ["SessionEnd", { hooks: [{ type: "command", command: command(HOOK), timeout: 3 }] }],
];
const MCP_ENTRY = { command: "bun", args: [BRIDGE], env_vars: ["CTXHUB_CONFIG_DIR"] };

const real = (p: string): string => { try { return realpathSync(p); } catch { return resolve(p); } };
const isOurBridge = (e: any): boolean =>
  e?.command === "bun" && Array.isArray(e.args) && typeof e.args[0] === "string" && e.args[0].endsWith("/plugin/bin/mcp-bridge.ts");
const ourHooks = (home: string, list: HookInfo[]): HookInfo[] =>
  list.filter((h) => OURS.test(h.command) && real(h.sourcePath) === real(join(home, "hooks.json")));

/** Old key → new key of the user's hooks in `<home>/hooks.json` whose position changed; paired by hash, in order. */
function movedKeys(home: string, before: HookInfo[], after: HookInfo[], ourKeys: Set<string>): Map<string, string> {
  const inFile = (h: HookInfo) => real(h.sourcePath) === real(join(home, "hooks.json"));
  const theirs = before.filter((h) => inFile(h) && !ourKeys.has(h.key));
  const now = after.filter(inFile);
  const moved = new Map<string, string>();
  const used = new Set<string>();
  for (const h of theirs) {
    const match = now.find((n) => n.currentHash === h.currentHash && !used.has(n.key));
    if (!match) continue;
    used.add(match.key);
    if (match.key !== h.key) moved.set(h.key, match.key);
  }
  return moved;
}

type HooksFile = { hooks?: Record<string, HookGroup[]>; [k: string]: unknown };
const readHooks = (file: string): HooksFile | null => (existsSync(file) ? JSON.parse(readFileSync(file, "utf8")) : null);

/** `file` without this installer's hooks; groups and events left empty go too. */
function withoutOurs(file: HooksFile): HooksFile {
  const hooks: Record<string, HookGroup[]> = {};
  for (const [event, groups] of Object.entries(file.hooks ?? {})) {
    const kept = groups
      .map((g) => ({ ...g, hooks: g.hooks.filter((h) => !OURS.test(h.command)) }))
      .filter((g) => g.hooks.length > 0);
    if (kept.length) hooks[event] = kept;
  }
  return { ...file, hooks };
}

const writeJson = (file: string, value: unknown) => writeFileSync(file, JSON.stringify(value, null, 2) + "\n");
const skillFile = (home: string) => join(home, "skills", "ctxhub", "SKILL.md");
const skillIsOurs = (file: string) => readFileSync(file, "utf8").includes(SKILL_MARK);

export async function installCodex(home: string, app: AppServer): Promise<void> {
  const config = await app.readConfig();
  const existing = config.mcp_servers?.[MCP_NAME];
  if (existing && !isOurBridge(existing)) {
    throw new Error(`config.toml đã có [mcp_servers.${MCP_NAME}] không phải của Context Hub; không ghi đè. Gỡ hoặc đổi tên mục đó rồi cài lại.`);
  }
  const skill = skillFile(home);
  if (existsSync(skill) && !skillIsOurs(skill)) {
    throw new Error(`${skill} đã có và không phải của Context Hub; không ghi đè.`);
  }

  // trust keys are positional (`<file>:<event>:<group>:<hook>`): a group of ours already there is replaced where it
  // stands, a new one goes after the user's groups, so no hook of the user's changes its key
  const hooksPath = join(home, "hooks.json");
  const file = readHooks(hooksPath) ?? { hooks: {} };
  const hooks: Record<string, HookGroup[]> = (file.hooks ??= {});
  for (const [event, group] of REGISTRATION) {
    const groups: HookGroup[] = (hooks[event] ??= []);
    const at = groups.findIndex((g) => g.hooks.some((h) => OURS.test(h.command)));
    if (at >= 0 && groups[at]!.hooks.every((h) => OURS.test(h.command))) groups[at] = group;
    else {
      if (at >= 0) groups[at]!.hooks = groups[at]!.hooks.filter((h) => !OURS.test(h.command)); // a hand-edited mixed group
      groups.push(group);
    }
  }
  writeJson(hooksPath, file);

  mkdirSync(join(home, "skills", "ctxhub"), { recursive: true });
  writeFileSync(skill, readFileSync(SKILL_SOURCE, "utf8"));

  await app.batchWrite([{ keyPath: `mcp_servers.${MCP_NAME}`, mergeStrategy: "replace", value: MCP_ENTRY }]);
  const grants = Object.fromEntries(ourHooks(home, await app.hooksList()).map((h) => [h.key, { trusted_hash: h.currentHash }]));
  await app.batchWrite([{ keyPath: "hooks.state", mergeStrategy: "upsert", value: grants }]);
}

export async function uninstallCodex(home: string, app: AppServer): Promise<void> {
  const before = await app.hooksList();
  const ourKeys = new Set(ourHooks(home, before).map((h) => h.key));

  const hooksPath = join(home, "hooks.json");
  const file = readHooks(hooksPath);
  let after: HookInfo[] = [];
  if (file) {
    const rest = withoutOurs(file);
    const empty = Object.keys(rest.hooks!).length === 0 && Object.keys(rest).length === 1;
    if (empty) rmSync(hooksPath);
    else if (JSON.stringify(rest) !== JSON.stringify(file)) writeJson(hooksPath, rest);
    if (!empty && ourKeys.size) after = await app.hooksList();
  }

  const config = await app.readConfig();
  const edits: ConfigEdit[] = [];
  const state: Record<string, unknown> = config.hooks?.state ?? {};
  const moved = movedKeys(home, before, after, ourKeys);
  if (Object.keys(state).some((k) => ourKeys.has(k) || moved.has(k))) {
    // a dotted key path cannot name one entry (the keys hold a path), so the table is written back without ours, and
    // a grant of the user's whose hook moved up when ours left goes with it to the new key
    const rest: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(state)) if (!ourKeys.has(k) && !moved.has(k)) rest[k] = v;
    for (const [from, to] of moved) if (state[from] !== undefined) rest[to] = state[from];
    edits.push({ keyPath: "hooks.state", mergeStrategy: "replace", value: Object.keys(rest).length ? rest : null });
  }
  if (isOurBridge(config.mcp_servers?.[MCP_NAME])) edits.push({ keyPath: `mcp_servers.${MCP_NAME}`, mergeStrategy: "replace", value: null });
  if (edits.length) await app.batchWrite(edits);

  const skill = skillFile(home);
  if (existsSync(skill) && skillIsOurs(skill)) {
    rmSync(skill);
    if (readdirSync(join(home, "skills", "ctxhub")).length === 0) rmdirSync(join(home, "skills", "ctxhub"));
  }
}

/** `codex app-server` over stdio for one Codex home; refuses to write anywhere but `home`. */
export async function codexAppServer(home: string): Promise<AppServer & { close(): void }> {
  const proc = spawn("codex", ["app-server", "--listen", "stdio://"], {
    cwd: home, env: { ...process.env, CODEX_HOME: home }, stdio: ["pipe", "pipe", "ignore"],
  });
  const pending = new Map<number, (m: any) => void>();
  let buf = "";
  let next = 0;
  proc.stdout!.setEncoding("utf8");
  proc.stdout!.on("data", (chunk: string) => {
    buf += chunk;
    for (let i = buf.indexOf("\n"); i >= 0; i = buf.indexOf("\n")) {
      const line = buf.slice(0, i);
      buf = buf.slice(i + 1);
      try {
        const m = JSON.parse(line);
        if (typeof m.id === "number") pending.get(m.id)?.(m);
      } catch { /* not a response line */ }
    }
  });
  const close = () => { proc.kill(); };
  const request = (method: string, params: unknown): Promise<any> => new Promise((ok, fail) => {
    const id = ++next;
    const timer = setTimeout(() => { pending.delete(id); fail(new Error(`codex app-server: ${method} không trả lời sau 30 giây`)); }, 30_000);
    pending.set(id, (m) => {
      clearTimeout(timer);
      pending.delete(id);
      if (m.error) fail(new Error(`codex app-server: ${method}: ${m.error.message}`));
      else ok(m.result);
    });
    proc.stdin!.write(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n");
  });
  const failed = new Promise<never>((_, fail) => proc.on("error", (e) => fail(new Error(`không chạy được codex: ${e.message}`))));

  try {
    const init = await Promise.race([request("initialize", { clientInfo: { name: "ctxhub-install", version: "0" }, capabilities: {} }), failed]);
    if (real(String(init?.codexHome ?? "")) !== real(home)) {
      throw new Error(`codex app-server dùng ${init?.codexHome}, không phải ${home}; dừng, không ghi gì.`);
    }
    proc.stdin!.write(JSON.stringify({ jsonrpc: "2.0", method: "initialized" }) + "\n");
  } catch (e) {
    close();
    throw e;
  }
  return {
    close,
    async hooksList() {
      const r = await request("hooks/list", { cwds: [home] });
      return (r?.data ?? []).flatMap((e: any) => e.hooks ?? []).filter((h: any) => typeof h.command === "string") as HookInfo[];
    },
    async readConfig() { return (await request("config/read", {}))?.config ?? {}; },
    async batchWrite(edits) { await request("config/batchWrite", { edits }); },
  };
}

async function main(): Promise<number> {
  const [action, ...rest] = process.argv.slice(2);
  const flag = rest.indexOf("--codex-home");
  const given = flag >= 0 ? rest[flag + 1] : process.env.CODEX_HOME;
  if ((action !== "install" && action !== "uninstall") || !given) {
    console.error("cách dùng: bun codex/install.ts install|uninstall --codex-home <thư mục>   (hoặc đặt CODEX_HOME)");
    return 2;
  }
  const home = resolve(given);
  if (!existsSync(home)) {
    console.error(`${home} không tồn tại; chạy codex một lần hoặc tạo thư mục trước.`);
    return 2;
  }
  const app = await codexAppServer(home);
  try {
    if (action === "install") {
      await installCodex(home, app);
      const ours = ourHooks(home, await app.hooksList());
      const untrusted = ours.filter((h) => h.trustStatus !== "trusted");
      console.log(`Đã cài Context Hub cho Codex vào ${home}: ${ours.length} hook (${ours.length - untrusted.length} đã tin cậy), MCP "${MCP_NAME}", skill "ctxhub".`);
      if (untrusted.length) { console.error(`Hook chưa được tin cậy: ${untrusted.map((h) => h.key).join(", ")}`); return 1; }
    } else {
      await uninstallCodex(home, app);
      console.log(`Đã gỡ Context Hub khỏi ${home}.`);
    }
    return 0;
  } finally {
    app.close();
  }
}

if (import.meta.main) {
  try {
    process.exit(await main());
  } catch (e) {
    console.error(e instanceof Error ? e.message : String(e));
    process.exit(1);
  }
}
