import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { randomUUID } from "node:crypto";
import { configDir } from "./config.ts";

export type Language = "shell" | "javascript" | "typescript";

export const SCRIPT_TIMEOUT_MS = 120_000;
export const SCRIPT_TIMEOUT_MAX_MS = 600_000;
export const SCRIPT_MAX_OUTPUT = 50 * 1024 * 1024;
export const CAP_MARKER = "\n…[dừng: output vượt 50 MB]";

const STREAM_GRACE_MS = 200;

export type ProcessResult = { text: string; code: number; timedOut: boolean; capped: boolean };

/** Runs argv in its own process group, merging stdout and stderr; kills the group on timeout or when output passes maxBytes. */
export async function runProcess(argv: string[], cwd: string, timeoutMs: number, maxBytes: number, env?: Record<string, string>): Promise<ProcessResult> {
  const proc = Bun.spawn(argv, { cwd, ...(env ? { env } : {}), stdout: "pipe", stderr: "pipe", stdin: "ignore", ...({ detached: true } as object) });
  const parts: string[] = [];
  const decoder = new TextDecoder();
  let total = 0, capped = false, closed = false, timedOut = false;
  const killAll = () => {
    try {
      process.kill(-proc.pid, "SIGKILL");
    } catch {
      try { proc.kill("SIGKILL"); } catch {}
    }
  };
  const drain = async (s: ReadableStream<Uint8Array>) => {
    for await (const c of s as unknown as AsyncIterable<Uint8Array>) {
      if (closed) return;
      total += c.length;
      parts.push(decoder.decode(c, { stream: true }));
      if (total > maxBytes) {
        capped = true;
        killAll();
        return;
      }
    }
  };
  const timer = setTimeout(() => {
    timedOut = true;
    killAll();
  }, timeoutMs);
  const streams = Promise.all([drain(proc.stdout as ReadableStream<Uint8Array>), drain(proc.stderr as ReadableStream<Uint8Array>)]).catch(() => {});
  const exit = await proc.exited;
  clearTimeout(timer);
  // A background child may keep the pipes open after the shell exits: read for a short grace period only.
  await Promise.race([streams, new Promise((r) => setTimeout(r, STREAM_GRACE_MS))]);
  closed = true;
  for (const st of [proc.stdout, proc.stderr]) { try { void (st as ReadableStream<Uint8Array>).cancel().catch(() => {}); } catch {} }
  let text = parts.join("");
  if (capped) text += CAP_MARKER;
  return { text, code: timedOut ? 124 : exit, timedOut, capped };
}

export type ScriptOptions = {
  language: Language;
  code: string;
  cwd: string;
  timeoutMs?: number;
  maxOutputBytes?: number;
  tmpDir?: string;
  /** The project root and session a JS/TS script's `hub` object works in (CTXHUB_SDK_PROJECT, CTXHUB_SDK_SESSION); the project defaults to cwd. */
  projectDir?: string;
  session?: string;
};

export type ScriptResult = { output: string; exit_code: number; timed_out: boolean; capped: boolean };

const SDK_PRELOAD = join(import.meta.dir, "script-sdk.ts");
const EXT: Record<Language, string> = { shell: "sh", javascript: "js", typescript: "ts" };

export async function runScript(o: ScriptOptions): Promise<ScriptResult> {
  const dir = o.tmpDir ?? join(configDir(), "sandbox", "tmp");
  mkdirSync(dir, { recursive: true });
  const file = join(dir, `${randomUUID()}.${EXT[o.language]}`);
  writeFileSync(file, o.code, { mode: 0o600 });
  const asked = typeof o.timeoutMs === "number" && Number.isFinite(o.timeoutMs) ? o.timeoutMs : SCRIPT_TIMEOUT_MS;
  const timeout = Math.min(SCRIPT_TIMEOUT_MAX_MS, Math.max(1, asked));
  const argv = o.language === "shell" ? ["/bin/sh", file] : [process.execPath, "--preload", SDK_PRELOAD, file];
  const env = o.language === "shell" ? undefined : { ...(process.env as Record<string, string>), CTXHUB_SDK_PROJECT: o.projectDir ?? o.cwd, CTXHUB_SDK_SESSION: o.session ?? "" };
  try {
    const r = await runProcess(argv, o.cwd, timeout, o.maxOutputBytes ?? SCRIPT_MAX_OUTPUT, env);
    return { output: r.text, exit_code: r.code, timed_out: r.timedOut, capped: r.capped };
  } finally {
    try { rmSync(file, { force: true }); } catch {}
  }
}
