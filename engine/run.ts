import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { gzipSync } from "node:zlib";
import { buildIndex } from "./build.ts";
import { workdirOf } from "./cache.ts";
import { SecretFoundError } from "./secrets.ts";

export type RunOptions = { full: boolean; out?: string; repo: string; graphJson?: string };

/** `ctxhub-index run`: writes `index.json.gz` and `index.meta.json`. Exit code 2 when secrets survive redaction. */
export async function runIndex(opts: RunOptions): Promise<number> {
  const started = performance.now();
  const repo = resolve(opts.repo);
  let built;
  try {
    built = await buildIndex(repo, { full: opts.full, graphJsonPath: opts.graphJson ? resolve(opts.graphJson) : undefined });
  } catch (e) {
    if (!(e instanceof SecretFoundError)) throw e;
    console.error(`secrets found, index not written (${e.hits.length}):`);
    for (const h of e.hits) console.error(`${h.file}:${h.line} ${h.rule}`);
    return 2;
  }
  const { index, stats } = built;
  const workdir = workdirOf(repo);
  const out = opts.out ? resolve(opts.out) : join(workdir, "index.json.gz");
  const gz = gzipSync(JSON.stringify(index));
  mkdirSync(dirname(out), { recursive: true });
  mkdirSync(workdir, { recursive: true });
  writeFileSync(out, gz);
  const ms = Math.round(performance.now() - started);
  const meta = { commit: index.commit, branch: index.branch, size_bytes: gz.length, ms, warnings: index.warnings.length };
  writeFileSync(join(workdir, "index.meta.json"), JSON.stringify(meta, null, 2) + "\n");
  console.log(`indexed ${stats.files} files in ${ms}ms, ${Math.round(gz.length / 1024)}KB, ${meta.warnings} warnings`);
  const redacted = index.warnings.filter((w) => w.reason.startsWith("redacted:")).length;
  if (redacted) console.log(`redacted ${redacted} secret line(s)`);
  return 0;
}
