import type { Call, Symbol } from "./types.ts";

const MAX_CANDIDATES = 5;

function groupByName(symbols: Symbol[]): Map<string, Symbol[]> {
  const byName = new Map<string, Symbol[]>();
  for (const s of symbols) {
    const group = byName.get(s.name);
    if (group) group.push(s);
    else byName.set(s.name, [s]);
  }
  return byName;
}

const inContainer = (s: Symbol, owner: string) =>
  s.container === owner || (s.container?.endsWith(`.${owner}`) ?? false);

/** Qualified callee `A.B`: method or class `B` inside `A`; `IA` falls back to `A` by naming convention. */
function matchQualified(byName: Map<string, Symbol[]>, callee: string): Symbol[] {
  const dot = callee.lastIndexOf(".");
  const owner = callee.slice(0, dot);
  const candidates = (byName.get(callee.slice(dot + 1)) ?? []).filter((s) => s.kind === "method" || s.kind === "class");
  const direct = candidates.filter((s) => inContainer(s, owner));
  if (direct.length > 0 || !/^I[A-Z]/.test(owner)) return direct;
  return candidates.filter((s) => inContainer(s, owner.slice(1)));
}

/** Plain callee `B`: methods in the caller's file first, else the whole repo; too many means ambiguous. */
function matchPlain(methods: Symbol[], callerFile: string): Symbol[] {
  const sameFile = methods.filter((s) => s.loc.file === callerFile);
  const candidates = sameFile.length > 0 ? sameFile : methods;
  return candidates.length > MAX_CANDIDATES ? [] : candidates;
}

/** Approximate call graph: links raw callee names to symbols by name only, never guessing when ambiguous. */
export function resolveCalls(symbols: Symbol[], rawCalls: { from: string; callee: string }[]): Call[] {
  const byName = groupByName(symbols);
  const edges = new Map<string, Call>();

  for (const { from, callee } of rawCalls) {
    const targets = callee.includes(".")
      ? matchQualified(byName, callee)
      : matchPlain((byName.get(callee) ?? []).filter((s) => s.kind === "method"), from.split("#")[0]!);
    for (const target of targets) {
      if (target.id !== from) edges.set(`${from}|${target.id}`, { from, to: target.id, resolution: "by-name" });
    }
  }

  return [...edges.values()].sort((a, b) => a.from.localeCompare(b.from) || a.to.localeCompare(b.to));
}
