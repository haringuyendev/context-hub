// The rule that picks the error line of a failed command's output. The plugin stores the line with the command record and
// sends it in the hint query; the hub reads the stored line back with the same rule. src/error-line.ts is a byte-identical
// copy (plugin/ imports nothing outside plugin/); tests/plugin-action-line.test.ts pins the two together.

/** The error line sent and stored is cut here (bytes). */
export const ERROR_LINE_BYTES = 300;

/** Lines that only restate that something failed, and stack frames: nothing a past session can be matched on. */
const GENERIC = [
  /^exit code:?\s*-?\d+\.?$/i,
  /^command (failed|exited|interrupted).*$/i,
  /^(error|errors|failed|failure|aborted|fatal)[.:!]?$/i,
  /^build (failed|succeeded)\.?$/i,
  /^npm (err!|warn|notice)/i,
  /^(at|in)\s+\S.*[(:]/,
  /^at\s+\S+$/,
  /^\s*File ".*", line \d+/,
  /^\s*\d+ (error|warning)\(s\)\.?$/i,
  /^(\d+ )?(error|warning)s?\.?$/i,
];

/** True for a line that only says the command failed, or a stack frame. */
export function isGenericLine(line: string): boolean {
  const l = line.trim();
  return l === "" || GENERIC.some((re) => re.test(l));
}

function cutBytes(s: string, max: number): string {
  let out = "";
  let used = 0;
  for (const ch of s) {
    const n = Buffer.byteLength(ch);
    if (used + n > max) break;
    out += ch;
    used += n;
  }
  return out;
}

/**
 * The line of a failed command's output that names the error: the last line that reads like an error, else the last line that
 * is not generic; never a stack frame; null when nothing specific is left.
 */
export function errorLineOf(output: string): string | null {
  const lines = output.split(/\r?\n/).map((l) => l.trim()).filter((l) => !isGenericLine(l));
  const line = [...lines].reverse().find((l) => /error|lỗi|fail|exception|fatal|cannot|not found|denied|refused/i.test(l)) ?? lines[lines.length - 1];
  return line ? cutBytes(line, ERROR_LINE_BYTES) : null;
}
