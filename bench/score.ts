/** Lower-case, no Vietnamese diacritics: for plain substring filters. */
const fold = (s: string): string => s.normalize("NFD").replace(/\p{M}/gu, "").replace(/[đĐ]/g, "d").toLowerCase();

export type Score = { score: number; found: string[]; missing: string[] } | { score: null };

/** Share of expected items that appear in the answer (case and diacritics ignored). */
export function scoreAnswer(answer: string, expected: string[] | undefined): Score {
  if (!expected || expected.length === 0) return { score: null };
  const haystack = fold(answer);
  const found = expected.filter((item) => haystack.includes(fold(item)));
  const missing = expected.filter((item) => !found.includes(item));
  return { score: found.length / expected.length, found, missing };
}
