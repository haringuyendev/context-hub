import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { parseCSharp, type ParseResult } from "./csharp.ts";

/** All engine state lives here: `CTXHUB_WORKDIR`, default `<repoRoot>/.ctxhub`. */
export function workdirOf(repoRoot: string): string {
  return process.env.CTXHUB_WORKDIR || join(repoRoot, ".ctxhub");
}

/**
 * Content-addressed cache of `parseCSharp` results. Entries are stored path-free
 * (parsed as file "") so identical content at two paths shares one entry; the
 * real path is put back on read.
 */
export class ParseCache {
  private readonly dir: string;
  parsed = 0;
  cached = 0;

  constructor(workdir: string, private readonly engineVersion: string, private readonly bypass: boolean) {
    this.dir = join(workdir, "cache");
    mkdirSync(this.dir, { recursive: true });
  }

  parse(file: string, source: string): ParseResult {
    const key = createHash("sha1").update(`${this.engineVersion}\0${source}`).digest("hex");
    const path = join(this.dir, `${key}.json`);
    let result: ParseResult | undefined;
    if (!this.bypass) {
      try {
        result = JSON.parse(readFileSync(path, "utf8")) as ParseResult;
        this.cached++;
      } catch {
        // missing or unreadable entry: parse again
      }
    }
    if (!result) {
      result = parseCSharp("", source);
      writeFileSync(path, JSON.stringify(result));
      this.parsed++;
    }
    return placeAt(result, file);
  }
}

function placeAt(r: ParseResult, file: string): ParseResult {
  for (const s of r.symbols) {
    s.id = file + s.id;
    s.loc.file = file;
  }
  for (const c of r.rawCalls) {
    c.from = file + c.from;
    c.loc.file = file;
  }
  if (r.warning) r.warning.file = file;
  return r;
}
