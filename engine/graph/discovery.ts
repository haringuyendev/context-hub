import { basename, dirname, posix } from "node:path";
import { redactLines, scanSecrets } from "../secrets.ts";
import type { DocChunk } from "../types.ts";
import type {
  DiscoveryCommunity,
  DiscoveryConfidence,
  DiscoveryEdge,
  DiscoveryGraph,
  DiscoveryNode,
  DiscoveryNodeKind,
} from "./discovery-types.ts";
import type { Graph } from "./types.ts";

const cmp = (a: string | number, b: string | number) => (a < b ? -1 : a > b ? 1 : 0);
const DEFAULT_HUB_THRESHOLD = 50;
const VALID_KINDS = new Set<DiscoveryNodeKind>(["code", "document", "section", "endpoint", "entity", "external"]);
const VALID_CONFIDENCE = new Set<DiscoveryConfidence>(["EXTRACTED", "INFERRED", "AMBIGUOUS"]);

function slugify(s: string): string {
  const out = s
    .normalize("NFKD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
  return out || "section";
}

function round3(n: number): number {
  return Math.round(n * 1000) / 1000;
}

export function computeHubThreshold(degrees: number[]): number {
  if (!degrees.length) return DEFAULT_HUB_THRESHOLD;
  const sorted = [...degrees].sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.floor(0.99 * (sorted.length - 1)));
  return Math.max(DEFAULT_HUB_THRESHOLD, sorted[idx] ?? DEFAULT_HUB_THRESHOLD);
}

/**
 * Deterministic Pure-TS Louvain community detection over an undirected weighted graph.
 * Returns a map from node ID to dense community index (0..K-1, sorted by descending community size).
 */
export function clusterLouvain(
  nodeIds: string[],
  edges: Array<{ src: string; dst: string; weight?: number }>,
): Map<string, number> {
  const uniqueIds = [...new Set(nodeIds)].sort(cmp);
  const n0 = uniqueIds.length;
  const result = new Map<string, number>();
  if (n0 === 0) return result;

  const idToOrig = new Map<string, number>();
  for (let i = 0; i < n0; i++) idToOrig.set(uniqueIds[i]!, i);

  let numNodes = n0;
  let adj: Map<number, number>[] = Array.from({ length: n0 }, () => new Map<number, number>());
  let selfWeight: number[] = new Array(n0).fill(0);
  // Maps each original node 0..n0-1 to its current super-node index 0..numNodes-1
  const origToSuper = Array.from({ length: n0 }, (_, i) => i);

  for (const e of edges) {
    const u = idToOrig.get(e.src);
    const v = idToOrig.get(e.dst);
    if (u === undefined || v === undefined) continue;
    const w = typeof e.weight === "number" && Number.isFinite(e.weight) && e.weight > 0 ? e.weight : 1;
    if (u === v) {
      selfWeight[u] += w;
    } else {
      adj[u]!.set(v, (adj[u]!.get(v) ?? 0) + w);
      adj[v]!.set(u, (adj[v]!.get(u) ?? 0) + w);
    }
  }

  const totalTwoM = () => {
    let s = 0;
    for (let i = 0; i < numNodes; i++) {
      s += selfWeight[i]!;
      for (const w of adj[i]!.values()) s += w;
    }
    return s;
  };

  const twoM = totalTwoM();
  if (twoM <= 0) {
    for (let i = 0; i < n0; i++) result.set(uniqueIds[i]!, i);
    return result;
  }

  for (let level = 0; level < 10; level++) {
    const k = new Array<number>(numNodes);
    const comm = new Array<number>(numNodes);
    const tot = new Array<number>(numNodes);
    for (let i = 0; i < numNodes; i++) {
      let deg = selfWeight[i]!;
      for (const w of adj[i]!.values()) deg += w;
      k[i] = deg;
      comm[i] = i;
      tot[i] = deg;
    }

    let movedAny = false;
    for (let pass = 0; pass < 20; pass++) {
      let movedInPass = false;
      for (let i = 0; i < numNodes; i++) {
        const cOld = comm[i]!;
        const ki = k[i]!;
        if (ki === 0) continue;

        tot[cOld] -= ki;
        const neighWeights = new Map<number, number>();
        for (const [j, w] of adj[i]!) {
          const cj = comm[j]!;
          neighWeights.set(cj, (neighWeights.get(cj) ?? 0) + w);
        }

        const scoreOf = (c: number) => (neighWeights.get(c) ?? 0) - (ki * tot[c]!) / twoM;
        let cBest = cOld;
        let bestScore = scoreOf(cOld);

        const candidates = [...neighWeights.keys()].sort((a, b) => a - b);
        for (const c of candidates) {
          if (c === cOld) continue;
          const s = scoreOf(c);
          if (s > bestScore + 1e-12 || (Math.abs(s - bestScore) <= 1e-12 && c < cBest)) {
            bestScore = s;
            cBest = c;
          }
        }

        comm[i] = cBest;
        tot[cBest] += ki;
        if (cBest !== cOld) {
          movedInPass = true;
          movedAny = true;
        }
      }
      if (!movedInPass) break;
    }

    if (!movedAny) break;

    // Renumber communities densely for contraction
    const seen = new Map<number, number>();
    const nextSuper = new Array<number>(numNodes);
    let nextCount = 0;
    for (let i = 0; i < numNodes; i++) {
      const c = comm[i]!;
      let mapped = seen.get(c);
      if (mapped === undefined) {
        mapped = nextCount++;
        seen.set(c, mapped);
      }
      nextSuper[i] = mapped;
    }

    for (let orig = 0; orig < n0; orig++) origToSuper[orig] = nextSuper[origToSuper[orig]!]!;
    if (nextCount === numNodes) break;

    // Build contracted graph
    const nextAdj: Map<number, number>[] = Array.from({ length: nextCount }, () => new Map<number, number>());
    const nextSelf = new Array<number>(nextCount).fill(0);
    for (let u = 0; u < numNodes; u++) {
      const cu = nextSuper[u]!;
      nextSelf[cu] += selfWeight[u]!;
      for (const [v, w] of adj[u]!) {
        const cv = nextSuper[v]!;
        if (cu === cv) {
          nextSelf[cu] += w;
        } else {
          nextAdj[cu]!.set(cv, (nextAdj[cu]!.get(cv) ?? 0) + w);
        }
      }
    }
    adj = nextAdj;
    selfWeight = nextSelf;
    numNodes = nextCount;
  }

  // Group original nodes by final community and sort communities cleanly (largest first, then smallest node id)
  const membersByComm = new Map<number, string[]>();
  for (let orig = 0; orig < n0; orig++) {
    const c = origToSuper[orig]!;
    const list = membersByComm.get(c) ?? [];
    list.push(uniqueIds[orig]!);
    membersByComm.set(c, list);
  }
  const orderedComms = [...membersByComm.values()].sort(
    (a, b) => b.length - a.length || cmp(a[0]!, b[0]!),
  );
  orderedComms.forEach((members, cid) => {
    for (const id of members) result.set(id, cid);
  });
  return result;
}

function communitySummary(id: number, members: DiscoveryNode[], edges: DiscoveryEdge[]): DiscoveryCommunity {
  const memberSet = new Set(members.map((m) => m.id));
  const internalPairs = new Set<string>();
  for (const e of edges) {
    if (e.src === e.dst) continue;
    if (memberSet.has(e.src) && memberSet.has(e.dst)) {
      const pair = e.src < e.dst ? `${e.src}\0${e.dst}` : `${e.dst}\0${e.src}`;
      internalPairs.add(pair);
    }
  }
  const n = members.length;
  const cohesion = n <= 1 ? 1 : Math.min(1, round3((2 * internalPairs.size) / (n * (n - 1))));

  const ranked = [...members]
    .filter((m) => m.kind !== "external")
    .sort((a, b) => (b.degree ?? 0) - (a.degree ?? 0) || cmp(a.label, b.label) || cmp(a.id, b.id));
  const top = (ranked.length ? ranked : [...members].sort((a, b) => (b.degree ?? 0) - (a.degree ?? 0) || cmp(a.id, b.id)));
  const topNodes = top.slice(0, 5).map((m) => m.id);

  // Pick a readable label: dominant directory segment + top 1-2 node labels
  const dirCounts = new Map<string, number>();
  for (const m of ranked) {
    if (!m.file) continue;
    const parts = m.file.split("/").filter(Boolean);
    if (parts.length > 1) {
      const seg = parts[0] === "src" || parts[0] === "Features" ? parts[1]! : parts[0]!;
      dirCounts.set(seg, (dirCounts.get(seg) ?? 0) + 1);
    }
  }
  const topDir = [...dirCounts.entries()].sort((a, b) => b[1] - a[1] || cmp(a[0], b[0]))[0];
  const labelNames: string[] = [];
  for (const m of top) {
    if (!labelNames.includes(m.label)) labelNames.push(m.label);
    if (labelNames.length === 2) break;
  }
  const namesStr = labelNames.join(", ") || `community-${id}`;
  const rawLabel =
    topDir && topDir[1] >= Math.max(2, Math.ceil(ranked.length * 0.5)) && !namesStr.toLowerCase().includes(topDir[0].toLowerCase())
      ? `${topDir[0]}: ${namesStr}`
      : namesStr;
  const label = rawLabel.length > 80 ? `${rawLabel.slice(0, 77)}...` : rawLabel;

  return { id, label, cohesion, node_count: n, top_nodes: topNodes };
}

function finalizeDiscoveryGraph(
  producer: DiscoveryGraph["producer"],
  nodeList: Array<Omit<DiscoveryNode, "community" | "degree"> & { community?: number; degree?: number }>,
  edgeList: DiscoveryEdge[],
  preserveCommunities: boolean,
  explicitHubThreshold?: number,
): DiscoveryGraph {
  const nodeMap = new Map<string, Omit<DiscoveryNode, "community" | "degree"> & { community?: number; degree?: number }>();
  for (const n of nodeList) {
    if (!n.id) continue;
    if (!nodeMap.has(n.id)) nodeMap.set(n.id, n);
  }

  // Synthesize missing endpoints referenced by valid edges so graph edges never dangle
  for (const e of edgeList) {
    for (const id of [e.src, e.dst]) {
      if (nodeMap.has(id)) continue;
      const kind: DiscoveryNodeKind = id.startsWith("route:")
        ? "endpoint"
        : id.startsWith("entity:")
          ? "entity"
          : id.startsWith("doc:")
            ? "document"
            : "external";
      const label = kind === "endpoint" || kind === "entity" ? id.slice(id.indexOf(":") + 1) : id;
      nodeMap.set(id, { id, label, kind });
    }
  }

  // Deduplicate edges on (src, dst, relation)
  const edgeSeen = new Map<string, DiscoveryEdge>();
  for (const e of edgeList) {
    if (!e.src || !e.dst) continue;
    const key = `${e.src}\0${e.dst}\0${e.relation}`;
    const prev = edgeSeen.get(key);
    const weight = typeof e.weight === "number" && Number.isFinite(e.weight) && e.weight > 0 ? e.weight : 1;
    if (!prev || weight > (prev.weight ?? 1)) {
      edgeSeen.set(key, {
        src: e.src,
        dst: e.dst,
        relation: e.relation,
        ...(e.confidence ? { confidence: e.confidence } : {}),
        ...(weight !== 1 ? { weight } : {}),
      });
    }
  }
  const edges = [...edgeSeen.values()].sort(
    (a, b) => cmp(a.src, b.src) || cmp(a.dst, b.dst) || cmp(a.relation, b.relation),
  );

  // Undirected degrees across unique neighbor edges (self-loops count 1)
  const degrees = new Map<string, number>();
  for (const id of nodeMap.keys()) degrees.set(id, 0);
  for (const e of edges) {
    degrees.set(e.src, (degrees.get(e.src) ?? 0) + 1);
    if (e.src !== e.dst) degrees.set(e.dst, (degrees.get(e.dst) ?? 0) + 1);
  }

  const allHaveCommunity = preserveCommunities && [...nodeMap.values()].every((n) => Number.isInteger(n.community) && n.community! >= 0);
  const louvain = allHaveCommunity ? null : clusterLouvain([...nodeMap.keys()], edges);

  const nodes: DiscoveryNode[] = [...nodeMap.values()]
    .map((n) => ({
      id: n.id,
      label: n.label,
      ...(n.file !== undefined ? { file: n.file } : {}),
      ...(n.line !== undefined ? { line: n.line } : {}),
      ...(n.kind !== undefined ? { kind: n.kind } : {}),
      community: louvain ? louvain.get(n.id)! : n.community!,
      degree: Math.max(n.degree ?? 0, degrees.get(n.id) ?? 0),
    }))
    .sort((a, b) => cmp(a.id, b.id));

  const byComm = new Map<number, DiscoveryNode[]>();
  for (const n of nodes) {
    const list = byComm.get(n.community) ?? [];
    list.push(n);
    byComm.set(n.community, list);
  }
  const communities = [...byComm.entries()]
    .sort((a, b) => a[0] - b[0])
    .map(([cid, members]) => communitySummary(cid, members, edges));

  const computedThreshold = computeHubThreshold(nodes.map((n) => n.degree ?? 0));
  const hub_threshold = typeof explicitHubThreshold === "number" && Number.isFinite(explicitHubThreshold) && explicitHubThreshold >= 1
    ? explicitHubThreshold
    : computedThreshold;
  return { version: 1, producer, hub_threshold, nodes, edges, communities };
}

function extractMarkdownLinksAndRefs(
  docFile: string,
  text: string,
  knownDocs: Set<string>,
  symbolLookup: Map<string, string[]>,
  seenDocLinks: Set<string>,
  edges: DiscoveryEdge[],
): void {
  const fromId = `doc:${docFile}`;
  const dir = dirname(docFile);

  // Markdown links: [text](target.md) or [text](target.md#anchor)
  for (const m of text.matchAll(/\[[^\]]+\]\(([^)#\s]+)(?:#([^)\s]+))?\)/g)) {
    const targetRaw = m[1]!;
    if (/^(https?:|mailto:|#)/i.test(targetRaw)) continue;
    const resolved = posix.normalize(dir === "." ? targetRaw : `${dir}/${targetRaw}`).replace(/^\.\//, "");
    if (!resolved || resolved.startsWith("../")) continue;
    if (knownDocs.has(resolved) && resolved !== docFile) {
      const toId = `doc:${resolved}`;
      const key = `${fromId}->${toId}`;
      if (!seenDocLinks.has(key)) {
        seenDocLinks.add(key);
        edges.push({ src: fromId, dst: toId, relation: "links_to", confidence: "EXTRACTED", weight: 1 });
      }
    }
  }

  // Inline code identifiers mentioning codebase symbols uniquely (max 3 ambiguous matches per name)
  const seenRefs = new Set<string>();
  for (const m of text.matchAll(/`([A-Za-z_][A-Za-z0-9_.]{2,80})`/g)) {
    const symKey = m[1]!.toLowerCase();
    if (seenRefs.has(symKey)) continue;
    seenRefs.add(symKey);
    const targets = symbolLookup.get(symKey);
    if (!targets || targets.length === 0 || targets.length > 3) continue;
    for (const dst of targets) {
      edges.push({ src: fromId, dst, relation: "documents", confidence: "INFERRED", weight: 0.7 });
    }
  }
}

/** Builds the zero-Python `DiscoveryGraph` baseline from `engine/graph/` output plus Markdown docs. */
export function buildDiscoveryGraphFromGraph(input: {
  graph?: Graph;
  docs: DocChunk[];
  files: string[];
}): DiscoveryGraph | undefined {
  const { graph, docs, files } = input;
  const nodes: Array<Omit<DiscoveryNode, "community" | "degree">> = [];
  const edges: DiscoveryEdge[] = [];
  const symbolLookup = new Map<string, string[]>();

  const registerSym = (key: string, id: string) => {
    const k = key.toLowerCase();
    const list = symbolLookup.get(k) ?? [];
    if (!list.includes(id)) list.push(id);
    symbolLookup.set(k, list);
  };

  if (graph) {
    for (const s of graph.symbols) {
      nodes.push({ id: s.id, label: s.name, file: s.file, line: s.line, kind: "code" });
      registerSym(s.name, s.id);
      if (s.qualified && s.qualified !== s.name) registerSym(s.qualified, s.id);
    }
    for (const e of graph.entities) {
      nodes.push({ id: e.id, label: e.name, file: e.file, line: e.line, kind: "entity" });
      registerSym(e.name, e.id);
    }
    for (const r of graph.routes) {
      const id = `route:${r.verb}:${r.path}`;
      nodes.push({ id, label: `${r.verb} ${r.path}`, kind: "endpoint" });
    }
    for (const e of graph.edges) {
      edges.push({
        src: e.src,
        dst: e.dst,
        relation: e.kind,
        confidence: e.confidence === "high" ? "EXTRACTED" : "INFERRED",
        weight: e.confidence === "high" ? 1 : 0.6,
      });
    }
  }

  // Group docs by file so each Markdown/text doc gets a document node plus section nodes
  const docsByFile = new Map<string, DocChunk[]>();
  for (const d of docs) {
    const list = docsByFile.get(d.file) ?? [];
    list.push(d);
    docsByFile.set(d.file, list);
  }
  const knownDocs = new Set<string>([...docsByFile.keys(), ...files.filter((f) => /\.(md|mdx|txt)$/i.test(f))]);
  const seenDocLinks = new Set<string>();
  const usedSections = new Set<string>();

  for (const [docFile, chunks] of [...docsByFile.entries()].sort((a, b) => cmp(a[0], b[0]))) {
    const docId = `doc:${docFile}`;
    nodes.push({ id: docId, label: basename(docFile), file: docFile, line: 1, kind: "document" });

    for (const chunk of chunks) {
      const rawHeading = chunk.heading.trim();
      if (rawHeading && rawHeading !== basename(docFile)) {
        const hasSecret = scanSecrets(rawHeading).length > 0;
        const safeHeading = hasSecret ? redactLines(rawHeading, (rule) => `[ctxhub: redacted ${rule}]`).text : rawHeading;
        const slug = hasSecret ? `sec-l${chunk.loc.line}` : slugify(rawHeading);
        let secId = `doc:${docFile}#${slug}`;
        if (usedSections.has(secId)) secId = `${secId}-l${chunk.loc.line}`;
        usedSections.add(secId);
        nodes.push({ id: secId, label: safeHeading, file: docFile, line: chunk.loc.line, kind: "section" });
        edges.push({ src: docId, dst: secId, relation: "defines", confidence: "EXTRACTED", weight: 1 });
      }
      extractMarkdownLinksAndRefs(docFile, chunk.text, knownDocs, symbolLookup, seenDocLinks, edges);
    }
  }

  if (nodes.length === 0) return undefined;
  return finalizeDiscoveryGraph("ctxhub-louvain", nodes, edges, false);
}

/** Normalizes a Graphify `graph.json` v1 (`--code-only` or full) or an existing `DiscoveryGraph` into `DiscoveryGraph`. */
export function normalizeGraphifyJson(raw: unknown): DiscoveryGraph {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
    throw new Error("invalid_discovery_graph: expected JSON object");
  }
  const obj = raw as Record<string, unknown>;

  // Already in normalized DiscoveryGraph format
  if (obj.version === 1 && Array.isArray(obj.nodes) && Array.isArray(obj.edges) && (obj.producer === "ctxhub-louvain" || obj.producer === "graphify-v1")) {
    const nodes: Array<Omit<DiscoveryNode, "community" | "degree"> & { community?: number; degree?: number }> = [];
    for (const item of obj.nodes) {
      if (!item || typeof item !== "object") continue;
      const n = item as Record<string, unknown>;
      const id = typeof n.id === "string" ? n.id.trim() : "";
      const label = typeof n.label === "string" && n.label.trim() ? n.label.trim() : id;
      if (!id) continue;
      const kind = typeof n.kind === "string" && VALID_KINDS.has(n.kind as DiscoveryNodeKind) ? (n.kind as DiscoveryNodeKind) : "code";
      const file = typeof n.file === "string" && n.file.trim() ? n.file.trim() : undefined;
      const line = typeof n.line === "number" && Number.isInteger(n.line) && n.line > 0 ? n.line : undefined;
      const community = typeof n.community === "number" && Number.isInteger(n.community) && n.community >= 0 ? n.community : undefined;
      const degree = typeof n.degree === "number" && Number.isInteger(n.degree) && n.degree >= 0 ? n.degree : undefined;
      nodes.push({ id, label, ...(file ? { file } : {}), ...(line ? { line } : {}), kind, ...(community !== undefined ? { community } : {}), ...(degree !== undefined ? { degree } : {}) });
    }
    const edges: DiscoveryEdge[] = [];
    for (const item of obj.edges) {
      if (!item || typeof item !== "object") continue;
      const e = item as Record<string, unknown>;
      const src = typeof e.src === "string" ? e.src.trim() : "";
      const dst = typeof e.dst === "string" ? e.dst.trim() : "";
      const relation = typeof e.relation === "string" && e.relation.trim() ? e.relation.trim() : "";
      if (!src || !dst || !relation) continue;
      const confidence = typeof e.confidence === "string" && VALID_CONFIDENCE.has(e.confidence as DiscoveryConfidence)
        ? (e.confidence as DiscoveryConfidence)
        : undefined;
      const weight = typeof e.weight === "number" && Number.isFinite(e.weight) && e.weight > 0 ? e.weight : undefined;
      edges.push({ src, dst, relation, ...(confidence ? { confidence } : {}), ...(weight !== undefined ? { weight } : {}) });
    }
    const hubThreshold = typeof obj.hub_threshold === "number" ? obj.hub_threshold : undefined;
    return finalizeDiscoveryGraph(obj.producer, nodes, edges, true, hubThreshold);
  }

  // Raw Graphify graph.json v1 (NetworkX node-link JSON: nodes + links/edges)
  if (!Array.isArray(obj.nodes)) {
    throw new Error("invalid_discovery_graph: missing nodes array");
  }
  const rawLinks = Array.isArray(obj.links) ? obj.links : Array.isArray(obj.edges) ? obj.edges : [];
  const nodes: Array<Omit<DiscoveryNode, "community" | "degree"> & { community?: number }> = [];

  for (const item of obj.nodes) {
    if (!item || typeof item !== "object") continue;
    const n = item as Record<string, unknown>;
    const id = typeof n.id === "string" ? n.id.trim() : typeof n.id === "number" ? String(n.id) : "";
    if (!id) continue;
    const labelRaw = typeof n.label === "string" ? n.label : typeof n.name === "string" ? n.name : id;
    const label = labelRaw.trim() || id;
    const fileRaw = typeof n.source_file === "string" ? n.source_file : typeof n.file === "string" ? n.file : "";
    const file = fileRaw.trim() || undefined;

    let line: number | undefined;
    if (typeof n.line === "number" && Number.isInteger(n.line) && n.line > 0) {
      line = n.line;
    } else if (typeof n.source_location === "string") {
      const m = /^L?(\d+)/i.exec(n.source_location.trim());
      if (m) line = Number(m[1]);
    }

    const fileType = typeof n.file_type === "string" ? n.file_type.trim().toLowerCase() : "";
    let kind: DiscoveryNodeKind = "code";
    if (fileType === "external" || n.kind === "external" || id.startsWith("ext:")) {
      kind = "external";
    } else if (fileType === "document" || fileType === "paper" || fileType === "markdown") {
      kind = "document";
    } else if (typeof n.kind === "string" && VALID_KINDS.has(n.kind as DiscoveryNodeKind)) {
      kind = n.kind as DiscoveryNodeKind;
    }

    const community = typeof n.community === "number" && Number.isInteger(n.community) && n.community >= 0 ? n.community : undefined;
    nodes.push({ id, label, ...(file ? { file } : {}), ...(line ? { line } : {}), kind, ...(community !== undefined ? { community } : {}) });
  }

  const edges: DiscoveryEdge[] = [];
  for (const item of rawLinks) {
    if (!item || typeof item !== "object") continue;
    const e = item as Record<string, unknown>;
    const rawSrc = e.source ?? e.src ?? e._src;
    const rawDst = e.target ?? e.dst ?? e._tgt;
    const src = typeof rawSrc === "string" ? rawSrc.trim() : typeof rawSrc === "number" ? String(rawSrc) : "";
    const dst = typeof rawDst === "string" ? rawDst.trim() : typeof rawDst === "number" ? String(rawDst) : "";
    if (!src || !dst) continue;
    const relRaw = typeof e.relation === "string" ? e.relation : typeof e.kind === "string" ? e.kind : "calls";
    const relation = relRaw.trim() || "calls";
    let confidence: DiscoveryConfidence | undefined;
    if (typeof e.confidence === "string") {
      const up = e.confidence.trim().toUpperCase();
      if (VALID_CONFIDENCE.has(up as DiscoveryConfidence)) confidence = up as DiscoveryConfidence;
      else if (up === "HIGH") confidence = "EXTRACTED";
      else if (up === "LOW") confidence = "INFERRED";
    }
    const weight = typeof e.weight === "number" && Number.isFinite(e.weight) && e.weight > 0 ? e.weight : undefined;
    edges.push({ src, dst, relation, ...(confidence ? { confidence } : {}), ...(weight !== undefined ? { weight } : {}) });
  }

  return finalizeDiscoveryGraph("graphify-v1", nodes, edges, true);
}
