#!/usr/bin/env bun
import type { Conventions } from "./config.ts";
import { enroll } from "./enroll.ts";
import { runIndex } from "./run.ts";
import { setup } from "./setup.ts";
import { submit } from "./submit.ts";

const USAGE = [
  "usage: ctxhub-index run [--full] [--out <path>] [--repo <path>] [--graph-json <path>]",
  "       ctxhub-index submit [--summary <file>] [--repo <path>]",
  "       ctxhub-index setup [--project <slug>] [--server <url>] [--token <token>] [--repo <path>]",
  "       ctxhub-index enroll --project <slug> (--repo <path> | --all <dir>) [--conventions his-server|generic] [--git-hooks]",
  "                      [--name <tên>] [--move]   (--name, --move chỉ dùng với --repo)",
].join("\n");

type Flags = Record<string, string | true>;

/** `--flag` (when listed in `bools`) or `--name <value>` pairs; undefined on anything else. */
function parseFlags(argv: string[], bools: string[], values: string[]): Flags | undefined {
  const flags: Flags = {};
  for (let i = 0; i < argv.length; i++) {
    const name = argv[i]!.replace(/^--/, "");
    if (!argv[i]!.startsWith("--")) return undefined;
    if (bools.includes(name)) flags[name] = true;
    else if (values.includes(name) && argv[i + 1] && !argv[i + 1]!.startsWith("--")) flags[name] = argv[++i]!;
    else return undefined;
  }
  return flags;
}

const str = (v: string | true | undefined): string | undefined => (typeof v === "string" ? v : undefined);

async function main(argv: string[]): Promise<number> {
  const [cmd, ...rest] = argv;
  const spec: Record<string, [string[], string[]]> = {
    run: [["full"], ["out", "repo", "graph-json"]],
    submit: [[], ["summary", "repo"]],
    setup: [[], ["project", "server", "token", "repo"]],
    enroll: [["git-hooks", "move"], ["project", "repo", "all", "conventions", "name"]],
  };
  const flags = cmd && spec[cmd] ? parseFlags(rest, ...spec[cmd]) : undefined;
  if (!flags) {
    console.error(USAGE);
    return 1;
  }
  if (cmd === "enroll") {
    const conventions = str(flags.conventions);
    const project = str(flags.project);
    if (!project || !!flags.repo === !!flags.all || (!flags.repo && (flags.name || flags.move)) || (conventions && conventions !== "his-server" && conventions !== "generic")) {
      console.error(USAGE);
      return 1;
    }
    return enroll({ project, repo: str(flags.repo), all: str(flags.all), conventions: conventions as Conventions | undefined, gitHooks: flags["git-hooks"] === true, name: str(flags.name), move: flags.move === true });
  }
  const repo = str(flags.repo) ?? process.cwd();
  if (cmd === "run") return runIndex({ full: flags.full === true, out: str(flags.out), repo, graphJson: str(flags["graph-json"]) });
  if (cmd === "submit") return submit({ repo, summary: str(flags.summary) });
  return setup({ repo, project: str(flags.project), server: str(flags.server), token: str(flags.token) });
}

try {
  process.exit(await main(process.argv.slice(2)));
} catch (e) {
  console.error(`ctxhub-index: ${(e as Error).message}`);
  process.exit(1);
}
