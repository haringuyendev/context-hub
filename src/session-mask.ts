/**
 * Masks secrets in free text before a session record is stored (R29). Unlike the code-index scan it has no "example"
 * escape hatch (a real secret on a line that says "example" is still a secret), it also knows token shapes and
 * prose ("set the password to ..."), and it replaces the value rather than the whole line so the rest stays readable.
 * The engine's own rules are reused as they are; `engine/secrets.ts` behaviour for code indexing does not change.
 */
import { RULES } from "../engine/secrets.ts";
import { redactionMarker } from "./notes.ts";

/** `group`: replace only this capture group of the match, else the whole match. */
type Span = { name: string; re: RegExp; group?: number };

const SPANS: Span[] = [
  // a private key from its header to its footer, or to the end of the text when the footer was cut off
  { name: "private_key", re: /-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY-----|$)/g },
  // scheme://user:password@host -> only the password goes
  { name: "url_credentials", re: /\b[a-z][a-z0-9+.-]*:\/\/[^\s:/@]+:([^\s@/]+)@/gi, group: 1 },
  { name: "api_key", re: /\bsk-[A-Za-z0-9_-]{16,}/g },
  { name: "github_token", re: /\bgh[pousr]_[A-Za-z0-9]{20,}/g },
  { name: "slack_token", re: /\bxox[abprs]-[A-Za-z0-9-]{10,}/g },
  { name: "jwt", re: /\beyJ[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}/g },
  // "password is X", "mật khẩu là X", "token: X", "secret to X": the word after the verb goes
  { name: "password_prose", re: /(?<![A-Za-z0-9_])(?:password|passwd|pwd|mật khẩu|token|secret)(?:\s+(?:is|to|là)\s+|\s*[=:]\s*)["'`]?(?!\[ctxhub)([^\s"'`,;]{3,})/gi, group: 1 },
];

/** `text` with every secret value replaced by `[ctxhub: redacted <rule>]`. */
export function maskSessionText(text: string): string {
  let out = text;
  for (const { name, re, group } of SPANS) {
    out = out.replace(re, (...m) => {
      const whole = m[0] as string;
      if (group === undefined) return redactionMarker(name);
      const value = m[group] as string;
      const at = whole.lastIndexOf(value);
      return whole.slice(0, at) + redactionMarker(name) + whole.slice(at + value.length);
    });
  }
  for (const { name, re, accept } of RULES) {
    if (name === "private_key") continue; // handled above, with its body
    out = out.replace(new RegExp(re.source, re.flags.includes("g") ? re.flags : re.flags + "g"), (m) => (!m.includes("[ctxhub") && (!accept || accept(m)) ? redactionMarker(name) : m));
  }
  return out;
}
