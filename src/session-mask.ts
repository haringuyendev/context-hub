/**
 * Masks secrets in free text before a session record is stored (R29). Unlike the code-index scan it has no "example"
 * escape hatch (a real secret on a line that says "example" is still a secret), it also knows token shapes and
 * prose ("set the password to ..."), and it replaces the value rather than the whole line so the rest stays readable.
 * The engine's own rules are reused as they are; `engine/secrets.ts` behaviour for code indexing does not change.
 *
 * Every rule looks at the original text. The spans they find are merged where they overlap and replaced once, so one
 * rule never matches inside another rule's marker and the output holds only whole, well-formed markers.
 */
import { RULES } from "../engine/secrets.ts";
import { redactionMarker } from "./notes.ts";

/**
 * `groups`: replace only the first of these capture groups that matched, else the whole match.
 * `accept`: a match counts only when this says so. `when`: the rule runs only on text this accepts.
 */
type Span = { name: string; re: RegExp; groups?: number[]; accept?: (match: string) => boolean; when?: (text: string) => boolean };

const hasUpperAndLower = (s: string): boolean => /[A-Z]/.test(s) && /[a-z]/.test(s);
/** A bare 40-character token: with `/` or `+`, or mixed case that is not hex. A git SHA (hex only) is not a secret. */
const looksLikeAwsSecret = (s: string): boolean => /[/+]/.test(s) || (hasUpperAndLower(s) && !/^[0-9a-fA-F]+$/.test(s));

const SPANS: Span[] = [
  // a private key from its header to its footer, or to the end of the text when the footer was cut off
  { name: "private_key", re: /-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY-----|$)/g },
  // scheme://user:password@host -> only the password goes
  { name: "url_credentials", re: /\b[a-z][a-z0-9+.-]{0,31}:\/\/[^\s:/@]{1,256}:([^\s@/]{1,256})@/gi, groups: [1] },
  { name: "api_key", re: /\bsk-[A-Za-z0-9_-]{16,}/g },
  { name: "github_token", re: /\bgh[pousr]_[A-Za-z0-9]{20,}/g },
  { name: "slack_token", re: /\bxox[abprs]-[A-Za-z0-9-]{10,}/g },
  { name: "slack_webhook", re: /hooks\.slack\.com\/services\/([A-Za-z0-9]+\/[A-Za-z0-9]+\/[A-Za-z0-9]+)/g, groups: [1] },
  { name: "jwt", re: /\beyJ[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}/g },
  { name: "aws_secret", re: /aws_?secret_?(?:access_?)?key["']?\s*[=:]\s*["']?([A-Za-z0-9/+=]{40})/gi, groups: [1] },
  { name: "aws_secret", re: /(?<![A-Za-z0-9/+=])[A-Za-z0-9/+]{40}(?![A-Za-z0-9/+=])/g, accept: looksLikeAwsSecret },
  // Azure storage and service bus connection strings
  { name: "azure_key", re: /\b(?:AccountKey|SharedAccessKey|SharedAccessSignature)\s*=\s*([^\s;"']{8,})/gi, groups: [1] },
  // mysql -uroot -pS3cret, mysql -p'S3 cret': the password glued to -p (a bare `-p` or `mkdir -p dir` has none)
  {
    name: "cli_password", re: /(?<![A-Za-z0-9])-p(?:'([^']+)'|"([^"]+)"|([^\s'"-][^\s]*))/g, groups: [1, 2, 3],
    when: (t) => /\b(?:mysql|mysqldump|mysqladmin|mariadb|mariadb-dump)\b/i.test(t),
  },
  // "password is X", "mật khẩu là X", "token: X", "secret to X": the word after the verb goes
  { name: "password_prose", re: /(?<![A-Za-z0-9_])(?:password|passwd|pwd|mật khẩu|token|secret)(?:\s+(?:is|to|là)\s+|\s*[=:]\s*)["'`]?([^\s"'`,;]{3,})/gi, groups: [1] },
  // ADO.NET connection string. The engine's rule (/(Server|Data Source|Host)=.*;.*(Password|Pwd)=/) is cubic on text
  // such as "Server=a;" repeated (35-54 s on 16k chars); this bounded form is linear (each start does bounded work) and
  // also takes the password value. The engine keeps its own rule, so code indexing does not change.
  { name: "connection_string", re: /(?:Server|Data Source|Host)=[^;\n]{0,512};[^\n]{0,1024}?(?:Password|Pwd)=[^;\n]{0,256}/g },
  // the engine's other rules (password=..., bearer, AWS access key id), minus its "example" skip. Audited for
  // backtracking: each has one unbounded run after a fixed prefix and a match consumes that run, so all are linear.
  ...RULES.filter((r) => r.name !== "private_key" && r.name !== "connection_string").map((r): Span => ({ name: r.name, re: r.re, accept: r.accept })),
];

/**
 * `text` with every secret value replaced by `[ctxhub: redacted <rule>]`. With `keepBefore`, the output holds only what
 * comes from `text[0, keepBefore)`: rules still see the whole text, a span that starts before `keepBefore` becomes its
 * marker, and nothing of `text` at or after `keepBefore` is emitted.
 */
export function maskSessionText(text: string, keepBefore = text.length): string {
  const found: { start: number; end: number; name: string }[] = [];
  for (const { name, re, groups, accept, when } of SPANS) {
    if (when && !when(text)) continue;
    for (const m of text.matchAll(new RegExp(re.source, re.flags.includes("g") ? re.flags : re.flags + "g"))) {
      const whole = m[0];
      if (accept && !accept(whole)) continue;
      let start = m.index!, end = start + whole.length;
      if (groups) {
        const g = groups.map((i) => m[i]).find((v) => v !== undefined);
        if (g === undefined) continue;
        const at = whole.lastIndexOf(g);
        start += at;
        end = start + g.length;
      }
      if (end > start) found.push({ start, end, name });
    }
  }
  if (found.length === 0) return text.slice(0, keepBefore);
  found.sort((a, b) => a.start - b.start || b.end - a.end);
  let out = "", pos = 0;
  for (let i = 0; i < found.length;) {
    const { start, name } = found[i]!;
    if (start >= keepBefore) break;
    let end = found[i]!.end;
    for (i++; i < found.length && found[i]!.start < end; i++) end = Math.max(end, found[i]!.end); // overlapping spans become one
    out += text.slice(pos, start) + redactionMarker(name);
    pos = end;
  }
  return out + text.slice(pos, Math.max(pos, keepBefore));
}
