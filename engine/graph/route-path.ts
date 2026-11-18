import { posix } from "node:path";
import type { CtxhubConfig } from "../config.ts";
import type { ParseResult } from "../csharp.ts";
import type { TsParseResult } from "../typescript.ts";
import type { GRoute, GSymbol } from "./types.ts";

/**
 * What the entry extractors, DI and entity passes read. `files` (every repo file, for non-source files such as
 * `schema.prisma`) and `cfg` (feature-code convention) are optional: without them only the parsed sources are used.
 */
export type EntryCtx = {
  symbols: GSymbol[];
  read: (file: string) => string;
  parsed: Map<string, ParseResult | TsParseResult>;
  files?: string[];
  cfg?: CtxhubConfig;
};

export type EntryExtractor = {
  name: string;
  detect(files: string[], read: (file: string) => string): boolean;
  routes(ctx: EntryCtx): GRoute[];
};

const PARAM = /\[\[?\.{0,3}[^\]]*\]\]?|\{[^}]*\}|:[A-Za-z_]\w*\??/g;

/** Lowercase, leading `/`, no trailing `/`, every parameter (`:id`, `{id}`, `[id]`, `[...rest]`) as `{}`. */
export function normalizeRoute(path: string): string {
  return `/${path.trim().replace(PARAM, "{}").toLowerCase().split("/").filter(Boolean).join("/")}`;
}

/** Join route pieces with single slashes; empty pieces vanish. */
export const joinRoute = (...parts: (string | undefined)[]): string =>
  parts.flatMap((p) => (p ?? "").split("/")).filter(Boolean).join("/");

export const routeKey = (r: Pick<GRoute, "verb" | "path">): string => `${r.verb} ${r.path}`;

/** 1-based line of a character offset. */
export function lineAt(text: string, index: number): number {
  let line = 1;
  for (let i = text.indexOf("\n"); i >= 0 && i < index; i = text.indexOf("\n", i + 1)) line++;
  return line;
}

const EXTENSIONS = ["", ".ts", ".tsx", ".js", ".jsx", "/index.ts", "/index.tsx", "/index.js"];

/** The repo file a TS import spec points at: relative paths and `@/`, `~/` aliases only. */
export function resolveSpec(from: string, spec: string, files: Set<string>): string | undefined {
  const bare = spec.replace(/\.[cm]?[jt]sx?$/, "");
  if (spec.startsWith(".")) {
    const base = posix.join(posix.dirname(from), bare);
    return EXTENSIONS.map((e) => base + e).find((f) => files.has(f));
  }
  if (!/^[@~]\//.test(spec)) return undefined;
  const rest = bare.slice(2);
  for (const e of EXTENSIONS) for (const f of files) if (f === rest + e || f.endsWith(`/${rest}${e}`)) return f;
  return undefined;
}

/** The file's text split into lines, remembered per extractor run. */
export function linesOf(read: (file: string) => string): (file: string) => string[] {
  const cache = new Map<string, string[]>();
  return (file) => {
    let lines = cache.get(file);
    if (!lines) cache.set(file, (lines = read(file).split("\n")));
    return lines;
  };
}
