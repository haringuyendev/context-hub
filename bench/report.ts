export type RunStats = {
  wallSeconds: number;
  rounds: number;
  inputTokens: number;
  cachedTokens: number;
  outputTokens: number;
  cost: number;
  costKind: "usd" | "tokens";
  toolCalls: Record<string, number>;
  gitDenied: number;
  broken: boolean;
  answer: string;
};

export type ReportRow = {
  agent: string;
  config: string;
  question: string;
  runs: RunStats[];
  scores: (number | null)[];
};

export function summarize(values: number[]): { median: number; min: number; max: number } {
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  const median = sorted.length % 2 ? sorted[mid]! : (sorted[mid - 1]! + sorted[mid]!) / 2;
  return { median, min: sorted[0]!, max: sorted[sorted.length - 1]! };
}

const fmt = (n: number) => (Number.isInteger(n) ? String(n) : n.toFixed(2));
const range = (values: number[]) => {
  const s = summarize(values);
  return `${fmt(s.median)} (${fmt(s.min)}-${fmt(s.max)})`;
};

function scoreCell(scores: (number | null)[]): string {
  const scored = scores.filter((s): s is number => s !== null);
  return scored.length === 0 ? "chưa chấm" : range(scored);
}

function costCell(runs: RunStats[]): string {
  const unit = runs.every((r) => r.costKind === "usd") ? "$" : " tok";
  const text = range(runs.map((r) => r.cost));
  return unit === "$" ? `$${text}` : `${text}${unit}`;
}

/** One line per agent/config: median (min-max) over run numbers of the cost summed over all questions. */
export function renderTotals(rows: ReportRow[]): string[] {
  const groups = new Map<string, ReportRow[]>();
  for (const row of rows) {
    const key = `${row.agent}/${row.config}`;
    groups.set(key, [...(groups.get(key) ?? []), row]);
  }
  const lines: string[] = [];
  for (const [key, group] of groups) {
    const count = Math.max(...group.map((r) => r.runs.length));
    const totals: RunStats[] = [];
    for (let n = 0; n < count; n++) {
      const present = group.map((r) => r.runs[n]).filter((r): r is RunStats => !!r);
      totals.push({ ...present[0]!, cost: present.reduce((sum, r) => sum + r.cost, 0), costKind: present.every((r) => r.costKind === "usd") ? "usd" : "tokens" });
    }
    const broken = group.reduce((sum, r) => sum + r.runs.filter((x) => x.broken).length, 0);
    lines.push(`Tổng chi phí ${key} (${group.length} câu, trung vị theo lượt): ${costCell(totals)}${broken ? ` | broken ${broken}` : ""}`);
  }
  return lines;
}

/** Markdown table: one row per agent/config/question, median (min-max) over runs. */
export function renderTable(rows: ReportRow[]): string {
  const header = ["agent", "config", "question", "runs", "score", "wall s", "rounds", "output tok", "cost", "git denied", "status"];
  const lines = [`| ${header.join(" | ")} |`, `|${header.map(() => "---").join("|")}|`];
  for (const row of rows) {
    const brokenCount = row.runs.filter((r) => r.broken).length;
    const cells = [
      row.agent,
      row.config,
      row.question,
      String(row.runs.length),
      scoreCell(row.scores),
      range(row.runs.map((r) => r.wallSeconds)),
      range(row.runs.map((r) => r.rounds)),
      range(row.runs.map((r) => r.outputTokens)),
      costCell(row.runs),
      String(row.runs.reduce((sum, r) => sum + r.gitDenied, 0)),
      brokenCount ? `broken ${brokenCount}/${row.runs.length}` : "ok",
    ];
    lines.push(`| ${cells.join(" | ")} |`);
  }
  return lines.join("\n");
}
