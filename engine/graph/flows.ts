import { createHash } from "node:crypto";
import { posix } from "node:path";
import type { GEdge, GEntity, GFlow, GRoute, GSymbol } from "./types.ts";

/** A raw call as the parsers record it; only the fields flows read. */
export type FlowRawCall = { from: string; callee: string; receiver?: string; receiverType?: string };
export type FlowInput = {
  symbols: GSymbol[];
  edges: GEdge[];
  routes: GRoute[];
  entities: GEntity[];
  /** Raw calls, to tell `http` and `queue` terminals apart by call name; without them those kinds are not detected. */
  rawCalls?: FlowRawCall[];
};

const MAX_DEPTH = 10;
const MAX_BRANCH = 4;
const MIN_STEPS = 3;
const MIN_CALLEES_FOR_ENTRY = 3;
const MAX_FLOWS_PER_ENTRY = 8;
/** Bound on nodes visited per entry, so a dense graph cannot blow up the enumeration. */
const VISIT_BUDGET = 5000;
const KIND_ORDER: GFlow["kind"][] = ["data", "http", "queue", "leaf"];
const QUEUE_CLIENT = /queue|bus|broker|publisher|producer|kafka|rabbit|sqs|sns|servicebus|\bmq\b/i;
const QUEUE_VERB = /publish|enqueue|send/i;

/** A C# file belongs to its namespace; a file without one (TypeScript, or C# with no namespace) to its folder. */
export function moduleOf(file: string, namespace?: string): string {
  return namespace || posix.dirname(file);
}

function kindOf(terminal: string, entityUsers: Set<string>, calls: Map<string, FlowRawCall[]>): GFlow["kind"] {
  if (entityUsers.has(terminal)) return "data";
  const raw = calls.get(terminal) ?? [];
  if (raw.some(isHttp)) return "http";
  if (raw.some(isQueue)) return "queue";
  return "leaf";
}

function isHttp(c: FlowRawCall): boolean {
  const full = c.receiver ? `${c.receiver}.${c.callee}` : c.callee;
  if (!c.receiver && c.callee === "fetch") return true;
  if (/^(window|globalThis|self)\.fetch$/.test(full)) return true;
  if (/^axios(\.|$)/.test(full)) return true;
  if (c.receiverType && /^HttpClient\b/.test(c.receiverType)) return true;
  if (c.receiver && /httpclient/i.test(c.receiver) && /Async$/.test(c.callee)) return true;
  return /^HttpClient\./.test(full);
}

function isQueue(c: FlowRawCall): boolean {
  const verb = c.callee.split(".").pop() ?? c.callee;
  if (!QUEUE_VERB.test(verb)) return false;
  return QUEUE_CLIENT.test(c.receiver ?? "") || QUEUE_CLIENT.test(c.receiverType ?? "");
}

/**
 * Precomputed flows. Entries: the handler of each route, then any symbol with at least 3 callees and no caller.
 * From an entry, follow `calls` edges of high confidence (never low), at most 10 steps deep and 4 callees per
 * step, without revisiting a symbol on the same path. A chain of 3 steps or more is kept. The kind comes from
 * the last step (`data`, `http`, `queue`, else `leaf`); up to 8 flows per entry are kept, `data`/`http`/`queue`
 * before `leaf`, taking turns between end points so one utility called from everywhere does not fill the slots.
 */
export function computeFlows(g: FlowInput): GFlow[] {
  const symbols = new Map(g.symbols.map((s) => [s.id, s]));
  const callees = new Map<string, string[]>();
  const hasCaller = new Set<string>();
  const entityUsers = new Set<string>();
  for (const e of g.edges) {
    if (e.kind === "uses_entity") entityUsers.add(e.src);
    if (e.kind !== "calls" || e.confidence !== "high" || e.src === e.dst) continue;
    const list = callees.get(e.src) ?? [];
    if (!list.includes(e.dst)) list.push(e.dst);
    callees.set(e.src, list);
    hasCaller.add(e.dst);
  }
  for (const list of callees.values()) list.sort();
  const rawBySrc = new Map<string, FlowRawCall[]>();
  for (const c of g.rawCalls ?? []) {
    const list = rawBySrc.get(c.from) ?? [];
    list.push(c);
    rawBySrc.set(c.from, list);
  }

  const routeOf = new Map<string, string>();
  const entries: string[] = [];
  for (const r of g.routes) {
    if (!symbols.has(r.handler)) continue;
    if (!routeOf.has(r.handler)) {
      routeOf.set(r.handler, `${r.verb} ${r.path}`);
      entries.push(r.handler);
    }
  }
  const auto = [...callees.entries()]
    .filter(([src, list]) => list.length >= MIN_CALLEES_FOR_ENTRY && !hasCaller.has(src) && !routeOf.has(src) && symbols.has(src))
    .map(([src]) => src)
    .sort();
  entries.push(...auto);

  const flows: GFlow[] = [];
  const seen = new Set<string>();
  for (const entry of entries) {
    const label = routeOf.get(entry) ?? symbols.get(entry)?.qualified ?? entry;
    for (const steps of pickPaths(entry, callees, (t) => kindOf(t, entityUsers, rawBySrc))) {
      const terminal = steps[steps.length - 1]!;
      const id = createHash("sha1").update(`${entry}\0${steps.join("\0")}`).digest("hex").slice(0, 12);
      if (seen.has(id)) continue;
      seen.add(id);
      flows.push({ id, label: `${label} -> ${symbols.get(terminal)?.qualified ?? terminal}`, entry, terminal, kind: kindOf(terminal, entityUsers, rawBySrc), steps });
    }
  }
  return flows;
}

/** The chains kept for one entry, in output order. */
function pickPaths(entry: string, callees: Map<string, string[]>, kind: (terminal: string) => GFlow["kind"]): string[][] {
  const found: string[][] = [];
  const path = [entry];
  const onPath = new Set(path);
  let budget = VISIT_BUDGET;
  const walk = (node: string): void => {
    if (budget-- <= 0) return;
    const open = (callees.get(node) ?? []).filter((c) => !onPath.has(c));
    // callees that touch data/http/queue directly come first, so the branch cap never drops them
    const next = [...open.filter((c) => kind(c) !== "leaf"), ...open.filter((c) => kind(c) === "leaf")].slice(0, MAX_BRANCH);
    const end = next.length === 0 || path.length >= MAX_DEPTH;
    // a data/http/queue step ends a chain of its own even when the walk goes on past it
    if ((end || kind(node) !== "leaf") && path.length >= MIN_STEPS) found.push([...path]);
    if (end) return;
    for (const c of next) {
      path.push(c);
      onPath.add(c);
      walk(c);
      onPath.delete(c);
      path.pop();
    }
  };
  walk(entry);

  // end point -> its chains, shortest first
  const byTerminal = new Map<string, string[][]>();
  for (const steps of found) {
    const t = steps[steps.length - 1]!;
    const list = byTerminal.get(t) ?? [];
    list.push(steps);
    byTerminal.set(t, list);
  }
  for (const list of byTerminal.values()) list.sort((a, b) => a.length - b.length || a.join("\0").localeCompare(b.join("\0")));

  const out: string[][] = [];
  for (const k of KIND_ORDER) {
    const queues = [...byTerminal.entries()].filter(([t]) => kind(t) === k).map(([, list]) => list);
    for (let round = 0; out.length < MAX_FLOWS_PER_ENTRY; round++) {
      let took = false;
      for (const q of queues) {
        const steps = q[round];
        if (!steps) continue;
        took = true;
        if (out.length < MAX_FLOWS_PER_ENTRY) out.push(steps);
      }
      if (!took) break;
    }
  }
  return out;
}
