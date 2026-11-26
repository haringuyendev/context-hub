import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { assemble, type Collected } from "./assemble.ts";
import { GraphCache, ParseCache, workdirOf } from "./cache.ts";
import { configuredRepoName, loadConfig, type CtxhubConfig } from "./config.ts";
import { initParser } from "./csharp.ts";
import { buildGraph } from "./graph/build.ts";
import { buildDiscoveryGraphFromGraph, normalizeGraphifyJson } from "./graph/discovery.ts";
import { chunkMarkdown, featureNamesFromCatalog, firstSummaryComment } from "./docs.ts";
import { extractEndpoints } from "./extract/endpoints.ts";
import { extractEntities } from "./extract/entities.ts";
import { extractHandlers } from "./extract/handlers.ts";
import { extractReport, extractTest } from "./extract/misc.ts";
import { extractServices } from "./extract/services.ts";
import { extractMigration } from "./extract/sql.ts";
import { featureOfPath } from "./features.ts";
import { listFolderFiles } from "./folder.ts";
import { collectGeneric, listTracked } from "./generic.ts";
import { gitInfo, type GitInfo } from "./git.ts";
import type { IndexJson } from "./types.ts";
import { walk } from "./walk.ts";

export type BuildStats = { files: number; parsed: number; cached: number; ms: number };

/** `version` of this repo's package.json, located from this module so any cwd works. */
export const ENGINE_VERSION: string = JSON.parse(
  readFileSync(join(import.meta.dir, "..", "package.json"), "utf8"),
).version;

const CONTROLLERS = /(^|\/)Controllers\//;
const TESTS = /(^|\/)HIS\.Tests\//;
const isDoc = (file: string) => file.startsWith("docs/") && file.endsWith(".md");

async function git(cwd: string, args: string[]): Promise<{ ok: boolean; out: string }> {
  const proc = Bun.spawn(["git", ...args], { cwd, stdout: "pipe", stderr: "ignore" });
  const [out, code] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
  return { ok: code === 0, out };
}

type RepoGit = { tracked?: Set<string>; info?: GitInfo };

/** Tracked files and git metadata; nothing when repoRoot is not a git work tree. */
async function repoGit(root: string, cfg: CtxhubConfig): Promise<RepoGit> {
  if ((await git(root, ["rev-parse", "--is-inside-work-tree"])).out.trim() !== "true") return {};
  const tracked = new Set((await git(root, ["ls-files", "-z"])).out.split("\0").filter(Boolean));
  const hasHead = (await git(root, ["rev-parse", "--verify", "--quiet", "HEAD"])).ok;
  return { tracked, info: hasHead ? await gitInfo(root, cfg) : undefined };
}

/** C# / SQL / report / docs extraction following the his-server convention. */
async function collectHisServer(
  root: string,
  cfg: CtxhubConfig,
  files: string[],
  cache: ParseCache,
  c: Collected,
): Promise<void> {
  for (const file of files) {
    const read = () => readFileSync(join(root, file), "utf8");
    if (file.endsWith(".cs")) {
      const source = read();
      const { symbols, rawCalls, warning } = cache.parse(file, source);
      if (warning) c.warnings.push(warning);
      const { feature, module } = featureOfPath(file, cfg);
      for (const s of symbols) Object.assign(s, feature ? { feature } : {}, module ? { module } : {});
      c.symbols.push(...symbols);
      c.rawCalls.push(...rawCalls);
      c.endpoints.push(...extractEndpoints(file, symbols, rawCalls, cfg));
      c.handlers.push(...extractHandlers(file, symbols, cfg));
      c.services.push(...extractServices(file, symbols, cfg));
      c.entities.push(...extractEntities(file, symbols, cfg));
      if (TESTS.test(file)) c.tests.push(extractTest(file, cfg));
      if (feature && CONTROLLERS.test(file) && !(feature in c.summaryNames)) {
        const summary = firstSummaryComment(source, symbols);
        if (summary) c.summaryNames[feature] = summary;
      }
    } else if (file.endsWith(".sql")) {
      const sql = read();
      c.migrations.push(extractMigration(file, sql, cfg));
      c.sqlSources.set(file, sql);
    } else if (file.endsWith(".repx")) {
      c.reports.push(extractReport(file));
    } else if (isDoc(file)) {
      const text = read();
      c.docs.push(...chunkMarkdown(file, text, cfg));
      c.catalogNames = { ...featureNamesFromCatalog(text, cfg), ...c.catalogNames };
    } else {
      continue; // markdown outside docs/ is not indexed
    }
    c.files.push(file);
  }
}

/** Index one repository. Throws `SecretFoundError` when the output would carry a secret. */
export async function buildIndex(
  repoRoot: string,
  opts: { full?: boolean; graphJsonPath?: string },
): Promise<{ index: IndexJson; stats: BuildStats }> {
  const started = performance.now();
  const root = resolve(repoRoot);
  const cfg = loadConfig(root);
  // a folder has no git: no process is started for it
  const { tracked, info } = cfg.conventions === "folder" ? ({} as RepoGit) : await repoGit(root, cfg);
  const cache = new ParseCache(workdirOf(root), ENGINE_VERSION, !!opts.full);

  const c: Collected = {
    files: [], symbols: [], rawCalls: [], endpoints: [], handlers: [], services: [], entities: [],
    migrations: [], sqlSources: new Map(), reports: [], tests: [], docs: [], warnings: [],
    catalogNames: {}, summaryNames: {},
  };
  let listed: string[];
  if (cfg.conventions === "folder") {
    // `.ctxhub/` is always left out, whatever the hub's list says: it holds notes not yet masked
    const { files, docs } = await collectGeneric(root, cfg, new Set(listFolderFiles(root, [...cfg.exclude, ".ctxhub/**"])));
    c.files = files;
    c.docs = docs;
    listed = files;
  } else if (cfg.conventions === "generic") {
    const set = tracked ?? new Set(await walk(root, cfg, { allExtensions: true }));
    const { files, docs } = await collectGeneric(root, cfg, set);
    c.files = files;
    c.docs = docs;
    listed = files;
  } else {
    await initParser();
    const walked = (await walk(root, cfg)).filter((f) => !tracked || tracked.has(f));
    await collectHisServer(root, cfg, walked, cache, c);
    listed = tracked ? listTracked(root, cfg, tracked) : await walk(root, cfg, { allExtensions: true });
  }

  const graphCache = new GraphCache(workdirOf(root), ENGINE_VERSION);
  const built = cfg.conventions === "folder"
    ? undefined
    : await buildGraph(root, listed, (f) => readFileSync(join(root, f), "utf8"), opts.full ? undefined : graphCache.load(), graphCache.store);
  const discoveryGraph = opts.graphJsonPath
    ? normalizeGraphifyJson(JSON.parse(readFileSync(opts.graphJsonPath, "utf8")))
    : buildDiscoveryGraphFromGraph({ graph: built?.graph, docs: c.docs, files: listed });
  const index = assemble(c, cfg, {
    engine_version: ENGINE_VERSION,
    repo: configuredRepoName(root) ?? info?.repo ?? cfg.repo, // the enrolled name wins over the git-derived one
    branch: info?.branch ?? "",
    commit: info?.commit ?? "",
    ancestors: info?.ancestors ?? [],
    commits: info?.commits ?? [],
    files: listed,
    graph: built?.graph,
    discovery_graph: discoveryGraph,
  });
  if (built) {
    graphCache.save(index.graph!, built.hashes); // the redacted graph: no secret at rest in the work dir
    // C# parse errors are already warnings from the symbol pass; TypeScript ones are new
    const known = new Set(index.warnings.map((w) => `${w.file}\0${w.reason}`));
    for (const w of built.warnings) if (!known.has(`${w.file}\0${w.reason}`)) index.warnings.push(w);
    index.warnings.sort((a, b) => (a.file < b.file ? -1 : a.file > b.file ? 1 : a.reason < b.reason ? -1 : a.reason > b.reason ? 1 : 0));
  }
  const ms = Math.round(performance.now() - started);
  return { index, stats: { files: c.files.length, parsed: cache.parsed, cached: cache.cached, ms } };
}
