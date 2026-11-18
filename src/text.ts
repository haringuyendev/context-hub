import { fold } from "./queries/common.ts";

/** Anything that is not a letter, mark or digit separates words. */
const NOT_WORD = /[^\p{L}\p{M}\p{N}]+/u;
/** A camel-case boundary: lower-case then upper-case, or the last upper-case letter of an acronym before a lower-case one. */
const CAMEL = /(?<=\p{Ll})(?=\p{Lu})|(?<=[\p{L}\p{N}])(?=\p{Lu}\p{Ll})/u;

/** Words of an identifier, lower-case: `AddPrescription` -> add, prescription; `_` and `-` separate too. */
export function splitIdentifier(s: string): string[] {
  const words: string[] = [];
  for (const part of s.normalize("NFC").split(NOT_WORD)) {
    for (const word of part.split(CAMEL)) if (word) words.push(word.toLowerCase());
  }
  return words;
}

/** Lower-case without Vietnamese diacritics (đ included), so text and queries meet in the same form. */
export const foldText = (s: string): string => fold(s);

/**
 * An FTS5 MATCH expression for a free-text query: every word folded, quoted and joined by OR, so no
 * character of the query can act as FTS syntax. `null` when the query holds no word.
 */
export function ftsTerms(query: string): string | null {
  const words = [...new Set(splitIdentifier(query).map(foldText).filter(Boolean))];
  return words.length ? words.map((w) => `"${w}"`).join(" OR ") : null;
}
