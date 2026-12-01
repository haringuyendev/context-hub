// Renders docs/assets/token-savings-{light,dark}.svg from a hub's usage log (read-only, aggregate byte counts only).
// usage: bun scripts/token-chart.ts [path/to/hub.sqlite] [--since YYYY-MM-DD]
import { Database } from "bun:sqlite";
import { mkdirSync, writeFileSync } from "fs";
import { join } from "path";

const args = process.argv.slice(2);
const dbPath = args.find((a) => !a.startsWith("--")) ?? join(process.env.HOME!, ".ctxhub/data/hub.sqlite");
const sinceIdx = args.indexOf("--since");
const since = sinceIdx >= 0 ? args[sinceIdx + 1] : "0000";

const db = new Database(`file:${dbPath}?mode=ro`, { readonly: true });
type Row = { d: string; calls: number; src: number; sent: number };
const rows = db
  .query(
    "SELECT substr(at,1,10) d, count(*) calls, sum(source_bytes) src, sum(served_bytes) sent FROM usage WHERE substr(at,1,10) >= ? GROUP BY d ORDER BY d",
  )
  .all(since) as Row[];
if (!rows.length) throw new Error("no usage rows");

const BYTES_PER_TOKEN = 4; // rough rule of thumb for code and English/Vietnamese text
const total = rows.reduce((a, r) => ({ calls: a.calls + r.calls, src: a.src + r.src, sent: a.sent + r.sent }), { calls: 0, src: 0, sent: 0 });
const savedPct = (1 - total.sent / total.src) * 100;
const savedTokens = (total.src - total.sent) / BYTES_PER_TOKEN;
const MB = 1024 * 1024;

const fmt = (n: number, d = 1) => n.toLocaleString("en-US", { maximumFractionDigits: d, minimumFractionDigits: d });
const day = (iso: string) => {
  const [, m, d] = iso.split("-");
  return `${["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][+m - 1]} ${+d}`;
};

const themes = {
  light: { surface: "#ffffff", text: "#191919", text2: "#666666", grid: "#e6e6e6", src: "#f47230", sent: "#257de0" },
  dark: { surface: "#191919", text: "#efefef", text2: "#9c9c9c", grid: "#333333", src: "#e76624", sent: "#338ced" },
};

function svg(t: (typeof themes)["light"]): string {
  const W = 880, H = 470;
  const plot = { x: 64, y: 196, w: W - 64 - 24, h: 200 };
  const maxMB = Math.max(...rows.map((r) => r.src / MB));
  const step = maxMB > 40 ? 20 : maxMB > 20 ? 10 : 5;
  const top = Math.ceil(maxMB / step) * step;
  const y = (mb: number) => plot.y + plot.h - (mb / top) * plot.h;
  const slot = plot.w / rows.length;
  const barW = Math.min(22, (slot - 10) / 2);
  const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");
  const font = `font-family="-apple-system, BlinkMacSystemFont, 'Segoe UI', Helvetica, Arial, sans-serif"`;
  const out: string[] = [];
  out.push(`<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}" viewBox="0 0 ${W} ${H}" role="img" aria-labelledby="t d">`);
  out.push(`<title id="t">Context Hub: bytes kept out of the agent's context</title>`);
  out.push(`<desc id="d">${rows.length} days, ${total.calls} tool calls: ${fmt(total.src / MB)} MB of source data, ${fmt(total.sent / MB)} MB sent to agents (${fmt(savedPct)}% less).</desc>`);
  out.push(`<rect width="${W}" height="${H}" rx="12" fill="${t.surface}"/>`);
  out.push(`<g ${font}>`);
  // headline tiles
  const tiles = [
    [`${fmt(savedPct)}%`, "less data sent to the agent"],
    [`~${fmt(savedTokens / 1e6, 0)}M`, `tokens kept out of context*`],
    [`${fmt(total.calls, 0)}`, `tool calls · ${day(rows[0].d)} – ${day(rows[rows.length - 1].d)}`],
  ];
  tiles.forEach(([big, small], i) => {
    const x = 32 + i * 280;
    out.push(`<text x="${x}" y="64" font-size="40" font-weight="700" fill="${t.text}">${esc(big)}</text>`);
    out.push(`<text x="${x}" y="90" font-size="14" fill="${t.text2}">${esc(small)}</text>`);
  });
  // chart title + legend
  out.push(`<text x="32" y="138" font-size="16" font-weight="600" fill="${t.text}">Per day, in MB: data the answers were drawn from vs. what the agent received</text>`);
  const lg = [[t.src, "Source data (what an agent would otherwise read)"], [t.sent, "Sent to the agent"]];
  let lx = 32;
  for (const [c, label] of lg) {
    out.push(`<rect x="${lx}" y="154" width="12" height="12" rx="3" fill="${c}"/>`);
    out.push(`<text x="${lx + 18}" y="165" font-size="13" fill="${t.text2}">${esc(label)}</text>`);
    lx += 18 + label.length * 6.6 + 24;
  }
  // grid + y axis
  for (let v = 0; v <= top; v += step) {
    const gy = y(v);
    out.push(`<line x1="${plot.x}" x2="${plot.x + plot.w}" y1="${gy}" y2="${gy}" stroke="${t.grid}" stroke-width="1"/>`);
    out.push(`<text x="${plot.x - 10}" y="${gy + 4}" font-size="12" text-anchor="end" fill="${t.text2}">${v}</text>`);
  }
  // bars: 4px rounded tops anchored to the baseline, 2px gap between the pair
  const bar = (x: number, mb: number, color: string) => {
    const h = Math.max(plot.y + plot.h - y(mb), 1.5);
    const r = Math.min(4, h / 2, barW / 2);
    const x2 = x + barW, yt = plot.y + plot.h - h, yb = plot.y + plot.h;
    return `<path d="M${x},${yb} V${yt + r} Q${x},${yt} ${x + r},${yt} H${x2 - r} Q${x2},${yt} ${x2},${yt + r} V${yb} Z" fill="${color}"/>`;
  };
  const biggest = rows.reduce((a, r) => (r.src > a.src ? r : a));
  rows.forEach((r, i) => {
    const cx = plot.x + slot * i + slot / 2;
    const xs = cx - barW - 1, xt = cx + 1;
    out.push(bar(xs, r.src / MB, t.src));
    out.push(bar(xt, r.sent / MB, t.sent));
    out.push(`<text x="${cx}" y="${plot.y + plot.h + 18}" font-size="12" text-anchor="middle" fill="${t.text2}">${day(r.d)}</text>`);
    if (r === biggest) {
      out.push(`<text x="${xs + barW / 2}" y="${y(r.src / MB) - 8}" font-size="12" text-anchor="middle" fill="${t.text}">${fmt(r.src / MB)} MB</text>`);
      out.push(`<text x="${xt + barW / 2 + 4}" y="${y(r.sent / MB) - 8}" font-size="12" text-anchor="start" fill="${t.text}">${fmt(r.sent / MB)} MB</text>`);
    }
  });
  out.push(`<line x1="${plot.x}" x2="${plot.x + plot.w}" y1="${plot.y + plot.h}" y2="${plot.y + plot.h}" stroke="${t.text2}" stroke-width="1"/>`);
  out.push(`<text x="32" y="${H - 18}" font-size="12" fill="${t.text2}">Measured by the hub's own usage log on one personal hub (hub_stats), real work, not a benchmark. *≈${BYTES_PER_TOKEN} bytes per token.</text>`);
  out.push(`</g></svg>`);
  return out.join("\n");
}

const dir = join(import.meta.dir, "..", "docs", "assets");
mkdirSync(dir, { recursive: true });
writeFileSync(join(dir, "token-savings-light.svg"), svg(themes.light));
writeFileSync(join(dir, "token-savings-dark.svg"), svg(themes.dark));
const table = rows.map((r) => `| ${r.d} | ${r.calls} | ${fmt(r.src / MB, 2)} | ${fmt(r.sent / MB, 2)} | ${fmt((1 - r.sent / r.src) * 100)}% |`);
writeFileSync(join(dir, "token-savings.md"), [
  "| Day | Tool calls | Source data (MB) | Sent to agent (MB) | Saved |",
  "|---|---|---|---|---|",
  ...table,
  `| **Total** | **${total.calls}** | **${fmt(total.src / MB, 2)}** | **${fmt(total.sent / MB, 2)}** | **${fmt(savedPct)}%** |`,
  "",
].join("\n"));
console.log(JSON.stringify({ days: rows.length, calls: total.calls, srcMB: +(total.src / MB).toFixed(1), sentMB: +(total.sent / MB).toFixed(1), savedPct: +savedPct.toFixed(1), savedTokensM: +(savedTokens / 1e6).toFixed(1) }));
