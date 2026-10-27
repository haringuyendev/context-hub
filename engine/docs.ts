import type { CtxhubConfig } from "./config.ts";
import { extractFeatureCodes } from "./features.ts";
import type { DocChunk, Symbol } from "./types.ts";

const MAX_WORDS = 800;
const HEADING = /^#{1,3}\s+(.+?)\s*$/;
const FENCE = /^\s*(`{3,}|~{3,})/;

type Line = { n: number; s: string };

const wordCount = (s: string) => s.split(/\s+/).filter(Boolean).length;

/** Consecutive non-blank lines. */
function paragraphs(lines: Line[]): Line[][] {
  const out: Line[][] = [];
  let cur: Line[] = [];
  for (const l of lines) {
    if (l.s.trim()) cur.push(l);
    else if (cur.length) { out.push(cur); cur = []; }
  }
  if (cur.length) out.push(cur);
  return out;
}

/** Body lines of one section -> pieces of at most MAX_WORDS words. */
function splitBody(lines: Line[]): { text: string; line: number; end: number }[] {
  const pieces: { text: string; line: number; end: number }[] = [];
  const paras = paragraphs(lines);
  let group: Line[][] = [];
  let count = 0;
  const flush = () => {
    if (!group.length) return;
    const first = group[0][0].n;
    const last = group[group.length - 1].at(-1)!.n;
    const text = lines.filter((l) => l.n >= first && l.n <= last).map((l) => l.s).join("\n").trim();
    pieces.push({ text, line: first, end: last });
    group = [];
    count = 0;
  };
  for (const p of paras) {
    const n = wordCount(p.map((l) => l.s).join(" "));
    if (n > MAX_WORDS) {
      flush();
      const toks = p.flatMap((l) => l.s.split(/\s+/).filter(Boolean).map((w) => ({ w, n: l.n })));
      for (let i = 0; i < toks.length; i += MAX_WORDS) {
        const part = toks.slice(i, i + MAX_WORDS);
        pieces.push({ text: part.map((t) => t.w).join(" "), line: part[0].n, end: part.at(-1)!.n });
      }
      continue;
    }
    if (count + n > MAX_WORDS) flush();
    group.push(p);
    count += n;
  }
  flush();
  return pieces;
}

/** Splits markdown at `#`..`###` headings into searchable chunks of at most 800 words. */
export function chunkMarkdown(file: string, text: string, cfg: CtxhubConfig): DocChunk[] {
  const sections: { heading: string; body: Line[] }[] = [{ heading: "", body: [] }];
  let fence: string | undefined;
  text.split(/\r?\n/).forEach((s, i) => {
    const f = FENCE.exec(s);
    if (f) {
      if (!fence) fence = f[1][0];
      else if (f[1][0] === fence) fence = undefined;
    }
    const h = !f && !fence ? HEADING.exec(s) : null;
    if (h) sections.push({ heading: h[1], body: [] });
    else sections[sections.length - 1].body.push({ n: i + 1, s });
  });

  const chunks: DocChunk[] = [];
  for (const { heading, body } of sections) {
    for (const p of splitBody(body)) {
      chunks.push({
        file,
        heading,
        text: p.text,
        features: extractFeatureCodes(heading + "\n" + p.text, cfg),
        loc: { file, line: p.line, end_line: p.end },
      });
    }
  }
  return chunks;
}

/** Code -> Vietnamese name from the markdown catalog table (first cell `**CODE**`, second cell the name). */
export function featureNamesFromCatalog(text: string, cfg: CtxhubConfig): Record<string, string> {
  const names: Record<string, string> = {};
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line.startsWith("|")) continue;
    const cells = line.split("|").slice(1).map((c) => c.trim());
    const m = /^\*\*(.+)\*\*$/.exec(cells[0] ?? "");
    if (!m) continue;
    const codes = extractFeatureCodes(m[1], cfg);
    if (codes.length !== 1 || codes[0] !== m[1]) continue;
    const name = (cells[1] ?? "").replace(/[*`]|__/g, "").replace(/\s+/g, " ").trim();
    if (name && !(codes[0] in names)) names[codes[0]] = name;
  }
  return names;
}

/** Text of the `<summary>` doc comment directly above the first class (attributes skipped). */
export function firstSummaryComment(source: string, symbols: Symbol[]): string | undefined {
  const cls = symbols.filter((s) => s.kind === "class").sort((a, b) => a.loc.line - b.loc.line)[0];
  if (!cls) return undefined;
  const lines = source.split(/\r?\n/);
  let i = cls.loc.line - 2;
  while (i >= 0 && lines[i].trim().startsWith("[")) i--;
  const doc: string[] = [];
  for (; i >= 0 && lines[i].trim().startsWith("///"); i--) doc.unshift(lines[i].trim().slice(3));
  const m = /<summary>([\s\S]*?)<\/summary>/.exec(doc.join("\n"));
  const out = m?.[1].replace(/<[^>]*>/g, "").replace(/\s+/g, " ").trim();
  return out || undefined;
}
