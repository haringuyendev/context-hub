/** Cut an over-long text down to a window around the first place where the query matches, "…" marking what is gone. */

/** The terms of a query: its words and the query as a whole. */
export function queryTerms(q: string): string[] {
  const raw = q.trim();
  return [...(raw ? [raw] : []), ...(raw.match(/[\p{L}\p{N}_]+/gu) ?? [])];
}

/** Index of the earliest case-insensitive occurrence of any term, or -1. */
function firstMatch(text: string, terms: string[]): number {
  const low = text.toLowerCase();
  let best = -1;
  for (const t of terms) {
    if (!t) continue;
    const i = low.indexOf(t.toLowerCase());
    if (i >= 0 && (best < 0 || i < best)) best = i;
  }
  return best;
}

/**
 * `text` cut to the longest window (starting at `room` chars, shrinking by a tenth) that `fits`. The window starts a
 * little before the first match; with no match it is the head. Any omitted side gets "…".
 */
export function clipAround(text: string, q: string, room: number, fits: (t: string) => boolean): string {
  const hit = firstMatch(text, queryTerms(q));
  let len = Math.min(text.length, Math.max(0, room));
  while (len > 0) {
    const start = hit < 0 ? 0 : Math.max(0, Math.min(hit - Math.floor(len / 4), text.length - len));
    const end = start + len;
    const out = (start > 0 ? "…" : "") + text.slice(start, end) + (end < text.length ? "…" : "");
    if (fits(out)) return out;
    len = Math.floor(len * 0.9) - (len < 10 ? 1 : 0);
  }
  return "";
}
