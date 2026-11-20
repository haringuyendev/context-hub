import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import { workdirOf } from "./cache.ts";
import { loadConfig, type CtxhubConfig } from "./config.ts";
import { extractFeatureCodes } from "./features.ts";
import { git } from "./git.ts";
import { runIndex } from "./run.ts";
import { scanSecrets } from "./secrets.ts";

const TIMEOUT_MS = 120_000;

/** Where `setup --token` keeps the token: `~/.config/ctxhub`, or `CTXHUB_CONFIG_DIR` (used by tests). */
export function configDir(): string {
  return process.env.CTXHUB_CONFIG_DIR || join(homedir(), ".config", "ctxhub");
}

export const tokenFile = (): string => join(configDir(), "token");

export function readToken(): string | undefined {
  if (process.env.CTXHUB_TOKEN) return process.env.CTXHUB_TOKEN;
  try {
    return readFileSync(tokenFile(), "utf8").trim() || undefined;
  } catch {
    return undefined;
  }
}

/** `server_url` from `config.json` in the config dir, or undefined. */
function configServerUrl(): string | undefined {
  try {
    const url = JSON.parse(readFileSync(join(configDir(), "config.json"), "utf8")).server_url;
    return typeof url === "string" && url !== "" ? url : undefined;
  } catch {
    return undefined;
  }
}

/** True when the workdir holds an index built from `head`. */
function isFresh(workdir: string, head: string): boolean {
  const meta = join(workdir, "index.meta.json");
  if (!existsSync(join(workdir, "index.json.gz")) || !existsSync(meta)) return false;
  try {
    return JSON.parse(readFileSync(meta, "utf8")).commit === head;
  } catch {
    return false;
  }
}

async function defaultSummary(repo: string, cfg: CtxhubConfig): Promise<string> {
  if (cfg.conventions === "folder") return `Thư mục ${cfg.repo}`; // no git, no commit subject
  const subject = (await git(repo, ["log", "-1", "--format=%s"])).trim();
  const branch = (await git(repo, ["rev-parse", "--abbrev-ref", "HEAD"])).trim();
  const codes = extractFeatureCodes(`${subject}\n${branch}`, cfg);
  return `${subject}\n\nMã chức năng: ${codes.join(", ")}`;
}

/** `ctxhub-index submit`: builds the index when missing or older than HEAD, then POSTs it to `/api/submit`. */
export async function submit(opts: { repo: string; summary?: string }): Promise<number> {
  const repo = resolve(opts.repo);
  const cfg = loadConfig(repo);
  const token = readToken();
  if (!token) {
    console.error(`thiếu token: đặt CTXHUB_TOKEN hoặc chạy "ctxhub-index setup --token <token>" (lưu ở ${tokenFile()})`);
    return 1;
  }
  // The token goes where the user configured; a repository picks the hub only when the user named none.
  const url = (process.env.CTXHUB_URL || configServerUrl() || cfg.server_url)?.replace(/\/+$/, "");
  if (!url) {
    console.error(`thiếu địa chỉ server: đặt CTXHUB_URL hoặc "server_url" trong ctxhub.json`);
    return 1;
  }

  const summary = opts.summary ? readFileSync(resolve(opts.summary), "utf8") : await defaultSummary(repo, cfg);
  const hits = scanSecrets(summary);
  if (hits.length) {
    console.error(`secrets found in summary, not submitted (${hits.length}):`);
    for (const h of hits) console.error(`${h.rule}:${h.line}`);
    return 2;
  }

  const workdir = workdirOf(repo);
  // A folder has no commit to compare: it is indexed again at every submit (the plugin decides how often that is).
  const fresh = cfg.conventions !== "folder" && isFresh(workdir, (await git(repo, ["rev-parse", "HEAD"])).trim());
  if (!fresh) {
    const code = await runIndex({ full: false, repo });
    if (code !== 0) return code;
  }

  const form = new FormData();
  form.set("kind", "code-index");
  form.set("project", cfg.project);
  form.set("summary", summary);
  form.set("index", new Blob([readFileSync(join(workdir, "index.json.gz"))]), "index.json.gz");
  let res: Response;
  try {
    res = await fetch(`${url}/api/submit`, {
      method: "POST",
      headers: { authorization: `Bearer ${token}` },
      body: form,
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
  } catch (e) {
    console.error(`không kết nối được server ${url}: ${(e as Error).message}`);
    return 1;
  }
  const body = (await res.json().catch(() => undefined)) as { id?: number; status?: string; reason?: string } | undefined;
  if (res.status === 200) {
    console.log(body?.id !== undefined ? `submitted #${body.id} (${body.status})` : "submitted (phản hồi không đọc được)");
    return 0;
  }
  if (res.status === 409) {
    console.log("stale, bỏ qua");
    return 0;
  }
  console.error(`submit thất bại: ${res.status} ${body?.reason ?? res.statusText}`);
  return 1;
}
