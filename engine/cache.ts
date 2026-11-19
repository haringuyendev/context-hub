import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, readdirSync, renameSync, unlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { parseCSharp, type ParseResult } from "./csharp.ts";
import type { GraphPrev, ParseStore } from "./graph/build.ts";
import type { Graph } from "./graph/types.ts";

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

/** The graph of the previous run and the hash of each file behind it; kept under `<workdir>/graph/`. */
export class GraphCache {
  private readonly dir: string;
  private readonly parseDir: string;
  private readonly live = new Set<string>();

  constructor(workdir: string, private readonly engineVersion: string) {
    this.dir = join(workdir, "graph");
    this.parseDir = join(this.dir, "parsed");
    mkdirSync(this.parseDir, { recursive: true });
  }

  /** Nothing when there is no earlier run, it was made by another engine version, or the file is unreadable. */
  load(): GraphPrev | undefined {
    try {
      const raw = JSON.parse(readFileSync(join(this.dir, "state.json"), "utf8")) as { engine_version: string; hashes: Record<string, string>; graph: Graph };
      if (raw.engine_version !== this.engineVersion || !raw.graph || !raw.hashes) return undefined;
      return { graph: raw.graph, hashes: new Map(Object.entries(raw.hashes)) };
    } catch {
      return undefined;
    }
  }

  save(graph: Graph, hashes: Map<string, string>): void {
    const file = join(this.dir, "state.json");
    const tmp = `${file}.${process.pid}.tmp`;
    writeFileSync(tmp, JSON.stringify({ engine_version: this.engineVersion, hashes: Object.fromEntries(hashes), graph }));
    renameSync(tmp, file);
    // drop parse entries of deleted files and older contents: this run touched every live one
    try {
      for (const name of readdirSync(this.parseDir)) if (!this.live.has(name)) unlinkSync(join(this.parseDir, name));
    } catch {
      // best effort
    }
  }

  /** Per-file parse results, content-addressed (file path and hash) and tied to the engine version. */
  get store(): ParseStore {
    const path = (key: string) => join(this.parseDir, `${createHash("sha1").update(`${this.engineVersion}\0${key}`).digest("hex")}.json`);
    return {
      get: (key) => {
        try {
          const hit = JSON.parse(readFileSync(path(key), "utf8"));
          this.live.add(path(key).slice(this.parseDir.length + 1));
          return hit;
        } catch {
          return undefined;
        }
      },
      put: (key, value) => {
        this.live.add(path(key).slice(this.parseDir.length + 1));
        try {
          writeFileSync(path(key), JSON.stringify(value));
        } catch {
          // a full disk costs only the next run a reparse
        }
      },
    };
  }
}
