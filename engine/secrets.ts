export type SecretHit = { line: number; rule: string };
export type SecretLocation = { file: string; line: number; rule: string };

/** A rule with an optional post-match check; a match counts only when `accept` returns true. */
export type Rule = { name: string; re: RegExp; accept?: (match: string) => boolean };

/** Value part of a `password_assign` match: what follows `=`/`:`, spaces and an optional quote. */
const ASSIGNED_VALUE = /[=:]\s*["']?(.*)$/;
/** C# literal keywords assigned as defaults (`CancellationToken cancellationToken = default`), not secrets. */
const LITERAL_KEYWORD = /^(default|null|true|false|string\.Empty|String\.Empty)(?![A-Za-z0-9_])/;

export const RULES: Rule[] = [
  { name: "aws_key", re: /AKIA[0-9A-Z]{16}/ },
  { name: "private_key", re: /-----BEGIN [A-Z ]*PRIVATE KEY-----/ },
  {
    name: "password_assign",
    re: /(password|passwd|pwd|secret|token|api[_-]?key)\s*[=:]\s*["']?[^\s"']{8,}/i,
    // documented exception: the assigned value is a C# literal keyword
    accept: (m) => !LITERAL_KEYWORD.test(ASSIGNED_VALUE.exec(m)?.[1] ?? ""),
  },
  { name: "connection_string", re: /(Server|Data Source|Host)=.*;.*(Password|Pwd)=/ },
  { name: "bearer", re: /Bearer [A-Za-z0-9\-_\.]{20,}/ },
];

/** Lines mentioning these are documentation samples, not secrets (matched case-insensitively). */
const IGNORE = /example|placeholder|xxx/i;

/** Cheap `test` first; only a rule with a post-check walks every match on the line. */
function hasHit(line: string, { re, accept }: Rule): boolean {
  if (!re.test(line)) return false;
  if (!accept) return true;
  for (const m of line.matchAll(new RegExp(re.source, `${re.flags}g`))) if (accept(m[0])) return true;
  return false;
}

/** One hit per (line, rule); `line` is 1-based within `text`. Never returns the matched text. */
export function scanSecrets(text: string): SecretHit[] {
  const hits: SecretHit[] = [];
  text.split(/\r?\n/).forEach((s, i) => {
    if (IGNORE.test(s)) return;
    for (const rule of RULES) if (hasHit(s, rule)) hits.push({ line: i + 1, rule: rule.name });
  });
  return hits;
}

/**
 * Replaces every line with a hit by `marker(rule)` (first rule on the line), keeping the
 * line count and any `\r` so line numbers stay valid. `hits` has one entry per redacted line.
 */
export function redactLines(text: string, marker: (rule: string) => string): { text: string; hits: SecretHit[] } {
  const hits = scanSecrets(text).filter((h, i, all) => i === 0 || all[i - 1]!.line !== h.line);
  if (!hits.length) return { text, hits };
  const lines = text.split("\n");
  for (const h of hits) lines[h.line - 1] = marker(h.rule) + (lines[h.line - 1]!.endsWith("\r") ? "\r" : "");
  return { text: lines.join("\n"), hits };
}

export class SecretFoundError extends Error {
  constructor(readonly hits: SecretLocation[]) {
    super(`secrets found in ${hits.length} place(s)`);
    this.name = "SecretFoundError";
  }
}
