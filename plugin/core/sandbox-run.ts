const EDGE_LINES = 20;
const ERROR_LINES = 20;
const MAX_LINE_CHARS = 300;
const ERROR_RE = /error|fail|exception|panic/i;

const tokens = (q: string) => q.toLowerCase().split(/[^\p{L}\p{N}_-]+/u).filter((t) => t.length > 1);

function matchLines(lines: string[], toks: string[]): string[] {
  return toks.length === 0 ? [] : lines.filter((l) => { const x = l.toLowerCase(); return toks.some((t) => x.includes(t)); });
}

/** Fills the excerpt section by section until fits() fails. */
function fillExcerpt(fits: (excerpt: string) => boolean, sections: string[][]): string {
  let excerpt = "";
  for (const section of sections) {
    for (const raw of section) {
      const line = raw.length > MAX_LINE_CHARS ? raw.slice(0, MAX_LINE_CHARS) + "…" : raw;
      const next = excerpt === "" ? line : excerpt + "\n" + line;
      if (fits(next)) { excerpt = next; continue; }
      let lo = 0, hi = line.length;
      while (lo < hi) {
        const mid = (lo + hi + 1) >> 1;
        const cand = excerpt === "" ? line.slice(0, mid) : excerpt + "\n" + line.slice(0, mid);
        if (fits(cand)) lo = mid; else hi = mid - 1;
      }
      if (lo > 0) excerpt = excerpt === "" ? line.slice(0, lo) : excerpt + "\n" + line.slice(0, lo);
      return excerpt;
    }
  }
  return excerpt;
}

/** Excerpt of text within budget bytes: intent matches (from pool when given), head, error lines, tail. */
export function buildExcerpt(text: string, intent: string, budget: number, pool?: string[]): string {
  const lines = text.split("\n");
  if (lines[lines.length - 1] === "") lines.pop();
  const toks = tokens(intent);
  const intentLines = toks.length > 0 ? matchLines(pool ?? lines, toks) : [];
  const head = lines.slice(0, EDGE_LINES);
  const errors = lines.slice(EDGE_LINES, Math.max(EDGE_LINES, lines.length - EDGE_LINES)).filter((l) => ERROR_RE.test(l)).slice(0, ERROR_LINES);
  const tail = lines.slice(Math.max(EDGE_LINES, lines.length - EDGE_LINES));
  const sections = intentLines.length > 0 ? [intentLines, head, errors, tail] : [head, errors, tail];
  return fillExcerpt((e) => Buffer.byteLength(e) <= budget, sections);
}
