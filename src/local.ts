import { Database } from "bun:sqlite";
import { chmodSync, cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, renameSync, rmSync, rmdirSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, isAbsolute, join, relative, resolve, sep } from "node:path";
import { configDir, tokenFile } from "../engine/submit.ts";
import { createUser, rotateToken } from "./auth";
import { openDb } from "./db";

/** What the plugin reads from `<config dir>/config.json`; tests/local-backup.test.ts fails when it drifts from plugin/core/config.ts. */
export type HubConfig = { server_url: string; mode: "local" | "remote"; data_dir?: string; install_dir: string; fetch_allow?: string[] };

const DEFAULT_PORT = 7777;
const DB_FILE = "hub.sqlite";
const PAYLOADS = "submissions";

/** Writes `config.json` and the 0600 `token` file into the config dir. */
function saveLocalAccess(opts: { dataDir: string; port?: number; installDir: string }, token: string): void {
  const dir = configDir();
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  chmodSync(dir, 0o700);
  const config: HubConfig = {
    server_url: `http://127.0.0.1:${opts.port ?? DEFAULT_PORT}`, mode: "local", data_dir: opts.dataDir, install_dir: opts.installDir,
  };
  try { // keep the user's fetch_allow across init/restore
    const old = JSON.parse(readFileSync(join(dir, "config.json"), "utf8"));
    if (Array.isArray(old?.fetch_allow)) config.fetch_allow = old.fetch_allow;
  } catch { /* no or unreadable config: nothing to keep */ }
  writeFileSync(join(dir, "config.json"), JSON.stringify(config, null, 2) + "\n");
  writeFileSync(tokenFile(), token + "\n", { mode: 0o600 });
  chmodSync(tokenFile(), 0o600);
}

/** initLocal on a data dir that already has a user: the hub and its token are left as they are. */
export class AlreadyInitialized extends Error {}

/** First-time setup of a hub that runs on this machine: db, an admin for the owner, `config.json` and `token`. */
export function initLocal(opts: { dataDir: string; owner: string; port?: number; installDir: string }): { token: string } {
  const dataDir = resolve(opts.dataDir);
  const db = openDb(join(dataDir, DB_FILE));
  let token: string;
  try {
    if (db.query("SELECT 1 FROM users LIMIT 1").get()) throw new AlreadyInitialized(`hub trong ${dataDir} đã khởi tạo (đã có user)`);
    token = createUser(db, opts.owner, "admin").token;
  } finally {
    db.close();
  }
  saveLocalAccess({ ...opts, dataDir }, token);
  return { token };
}

async function tar(args: string[]): Promise<{ code: number; out: string; err: string }> {
  const proc = Bun.spawn(["tar", ...args], {
    env: { ...process.env, COPYFILE_DISABLE: "1" }, stdout: "pipe", stderr: "pipe", stdin: "ignore",
  });
  const [out, err, code] = await Promise.all([new Response(proc.stdout).text(), new Response(proc.stderr).text(), proc.exited]);
  return { code, out, err: err.trim() };
}

/**
 * One 0600 `.tar.gz` holding a consistent snapshot of `hub.sqlite` and the `submissions/` folder.
 * Safe while the server runs: the db is read through `VACUUM INTO` (a single read transaction),
 * then the payload folder is copied, so every row in the snapshot has its files in the copy.
 */
export async function backup(dataDir: string, outFile: string): Promise<void> {
  const data = resolve(dataDir);
  const out = resolve(outFile);
  const inside = relative(data, out);
  if (inside === "" || (inside.split(sep)[0] !== ".." && !isAbsolute(inside))) {
    throw new Error(`file sao lưu không được nằm trong thư mục dữ liệu ${data}`);
  }
  if (!existsSync(join(data, DB_FILE))) throw new Error(`không có ${DB_FILE} trong ${data}`);

  const stage = mkdtempSync(join(tmpdir(), "ctxhub-backup-"));
  const partial = `${out}.tmp-${process.pid}`;
  try {
    const source = new Database(join(data, DB_FILE));
    try {
      source.run("PRAGMA busy_timeout=10000");
      source.run("VACUUM INTO ?", [join(stage, DB_FILE)]);
    } finally {
      source.close();
    }
    if (existsSync(join(data, PAYLOADS))) cpSync(join(data, PAYLOADS), join(stage, PAYLOADS), { recursive: true });
    else mkdirSync(join(stage, PAYLOADS));

    mkdirSync(dirname(out), { recursive: true });
    writeFileSync(partial, "", { mode: 0o600 }); // private from the first byte
    const r = await tar(["-czf", partial, "-C", stage, DB_FILE, PAYLOADS]);
    if (r.code !== 0) throw new Error(`tar không tạo được file sao lưu: ${r.err}`);
    chmodSync(partial, 0o600);
    renameSync(partial, out);
  } finally {
    rmSync(partial, { force: true });
    rmSync(stage, { recursive: true, force: true });
  }
}

const corrupt = (why: string) => new Error(`file sao lưu hỏng hoặc không đọc được: ${why}`);

/** Only regular files (not hard-linked elsewhere) and folders may come out of an archive: no symlinks, devices or fifos. */
function requirePlainTree(dir: string): void {
  for (const entry of readdirSync(dir)) {
    const path = join(dir, entry);
    const st = lstatSync(path);
    if (st.isDirectory()) requirePlainTree(path);
    else if (!st.isFile() || st.nlink > 1) throw corrupt(`thành viên không phải file thường: ${entry}`);
  }
}

/** Unpacks into `into`, refusing entries that would land outside it. */
async function unpack(file: string, into: string): Promise<void> {
  const listing = await tar(["-tzf", file]);
  if (listing.code !== 0) throw corrupt(listing.err);
  const names = listing.out.split("\n").filter(Boolean);
  if (names.some((n) => isAbsolute(n) || n.split("/").includes(".."))) throw corrupt("đường dẫn không an toàn");
  const r = await tar(["-xzf", file, "-C", into]);
  if (r.code !== 0) throw corrupt(r.err);
  requirePlainTree(into);
  if (!existsSync(join(into, DB_FILE))) throw corrupt(`thiếu ${DB_FILE}`);
}

/**
 * Brings a hub back from a backup file into an empty (or missing) directory. Nothing is written
 * unless the whole backup checks out. The backup holds only token hashes, so the owner gets a new token.
 */
export async function restore(
  file: string, opts: { dataDir: string; owner?: string; port?: number; installDir: string },
): Promise<{ owner: string; token: string }> {
  const data = resolve(opts.dataDir);
  if (existsSync(data) && (!statSync(data).isDirectory() || readdirSync(data).length > 0)) {
    throw new Error(`thư mục dữ liệu ${data} không trống; không ghi gì`);
  }
  if (!existsSync(file)) throw new Error(`không thấy file sao lưu ${file}`);

  mkdirSync(dirname(data), { recursive: true });
  const stage = mkdtempSync(join(dirname(data), ".ctxhub-restore-")); // same filesystem, so the final rename is atomic
  let result: { owner: string; token: string };
  try {
    await unpack(file, stage);
    let db: Database;
    try {
      db = openDb(join(stage, DB_FILE));
    } catch (e) {
      throw corrupt((e as Error).message);
    }
    try {
      const check = db.query("PRAGMA integrity_check").get() as { integrity_check: string };
      if (check.integrity_check !== "ok") throw corrupt("db không toàn vẹn");
      const owner = opts.owner
        ?? (db.query("SELECT name FROM users WHERE role = 'admin' AND revoked_at IS NULL ORDER BY id LIMIT 1").get() as { name: string } | null)?.name;
      if (!owner) throw new Error("file sao lưu không có admin nào đang hoạt động; chỉ rõ --owner");
      result = { owner, token: rotateToken(db, owner).token };
    } finally {
      db.close();
    }
    mkdirSync(join(stage, PAYLOADS), { recursive: true });
    if (existsSync(data)) rmdirSync(data);
    renameSync(stage, data);
  } catch (e) {
    rmSync(stage, { recursive: true, force: true });
    throw e;
  }
  saveLocalAccess({ dataDir: data, port: opts.port, installDir: opts.installDir }, result.token);
  return result;
}
