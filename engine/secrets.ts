export type SecretHit = { line: number; rule: string };
export type SecretLocation = { file: string; line: number; rule: string };

const RULES: [string, RegExp][] = [
  ["aws_key", /AKIA[0-9A-Z]{16}/],
  ["private_key", /-----BEGIN [A-Z ]*PRIVATE KEY-----/],
  ["password_assign", /(password|passwd|pwd|secret|token|api[_-]?key)\s*[=:]\s*["']?[^\s"']{8,}/i],
  ["connection_string", /(Server|Data Source|Host)=.*;.*(Password|Pwd)=/],
  ["bearer", /Bearer [A-Za-z0-9\-_\.]{20,}/],
];

/** Lines mentioning these are documentation samples, not secrets (matched case-insensitively). */
const IGNORE = /example|placeholder|xxx/i;

/** One hit per (line, rule); `line` is 1-based within `text`. Never returns the matched text. */
export function scanSecrets(text: string): SecretHit[] {
  const hits: SecretHit[] = [];
  text.split(/\r?\n/).forEach((s, i) => {
    if (IGNORE.test(s)) return;
    for (const [rule, re] of RULES) if (re.test(s)) hits.push({ line: i + 1, rule });
  });
  return hits;
}

export class SecretFoundError extends Error {
  constructor(readonly hits: SecretLocation[]) {
    super(`secrets found in ${hits.length} place(s)`);
    this.name = "SecretFoundError";
  }
}
