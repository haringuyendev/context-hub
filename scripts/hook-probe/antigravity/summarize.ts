// Read-only summary of one scenario run (reads <temp-dir>/out and <temp-dir>/llm; the directory must carry the probe marker):
//   bun summarize.ts <temp-dir> [--sample <Event-n>...]
// Prints, per hook call in time order: the event, the field names present in its stdin, the numbers that matter
// (invocationNum, executionNum, continuationActive, terminationReason, stepIdx, error) and the toolCall;
// then, per request the fake model received, where each PROBE-<EVENT>-7391 marker sits in `contents`, the
// tool declarations of the first request (names and argument keys) and any tool error text sent back.
// With --sample, prints the named stdin files with paths and UUIDs replaced by dummies.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { requireTempDir } from "./guard.ts";

const t = requireTempDir(process.argv[2]);
const sample = process.argv.indexOf("--sample") > 0 ? process.argv.slice(process.argv.indexOf("--sample") + 1) : [];
const san = (s: string) =>
  s
    .split(t)
    .join("/tmp/probe")
    .replace(/\/private\/tmp\/probe/g, "/tmp/probe")
    .replace(/[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/g, "00000000-0000-0000-0000-000000000000");

const out = `${t}/out/`;
const rows = readdirSync(out)
  .filter((f) => /^[A-Za-z]+-\d+\.json$/.test(f))
  .map((f) => {
    const r = JSON.parse(readFileSync(out + f, "utf8"));
    return { f, at: r.at as number, s: JSON.parse(r.stdin) as Record<string, any> };
  })
  .sort((a, b) => a.at - b.at);
const t0 = rows[0]?.at ?? 0;
for (const { f, at, s } of rows) {
  const bits = ["invocationNum", "initialNumSteps", "executionNum", "continuationActive", "fullyIdle", "terminationReason", "stepIdx", "error", "lastUserInput"]
    .filter((k) => k in s)
    .map((k) => `${k}=${JSON.stringify(s[k])}`);
  const tc = s.toolCall ? ` toolCall=${san(JSON.stringify({ name: s.toolCall.name, args: s.toolCall.args }))}` : "";
  console.log(`${String(at - t0).padStart(5)}ms ${f.replace(".json", "").padEnd(16)} ${bits.join(" ")}${tc}`);
}
const keys = new Set<string>();
for (const { f, s } of rows) keys.add(f.split("-")[0] + ": " + Object.keys(s).sort().join(","));
console.log("--- stdin field names per event");
for (const k of [...keys].sort()) console.log(k);

const llm = `${t}/llm/`;
if (existsSync(llm)) {
  console.log("--- requests received by the fake model");
  const files = readdirSync(llm).filter((f) => f.startsWith("req-")).sort();
  files.forEach((f, idx) => {
    const r = JSON.parse(readFileSync(llm + f, "utf8"));
    const b = JSON.parse(r.body);
    const hits: string[] = [];
    (b.contents ?? []).forEach((c: any, i: number) => {
      const txt = JSON.stringify(c.parts);
      for (const m of txt.match(/PROBE-[A-Z]+-7391(-N\d+)?/g) ?? []) hits.push(`${i}:${c.role}:${m}`);
    });
    console.log(`${f} ${r.method} ${r.path}${r.query} contents=${b.contents?.length} ${[...new Set(hits)].join(" ")}`);
    if (idx === 0) {
      console.log("  tool declarations:");
      for (const fd of b.tools?.[0]?.functionDeclarations ?? []) {
        const p = fd.parameters ?? fd.parametersJsonSchema ?? {};
        console.log(`   ${fd.name}(${Object.keys(p.properties ?? {}).join(",")}) required=${(p.required ?? []).join(",")}`);
      }
    }
  });
  const last = files.at(-1);
  if (last) {
    const b = JSON.parse(JSON.parse(readFileSync(llm + last, "utf8")).body);
    console.log("--- tool responses in the last request (first 150 chars, markers cut)");
    for (const c of b.contents ?? []) {
      const fr = c.parts?.[0]?.functionResponse;
      if (fr) console.log(`  ${fr.name}: ${san(JSON.stringify(fr.response)).replace(/Created At.*?Completed At: \S+ ?/, "").slice(0, 150)}`);
    }
  }
}
for (const name of sample) {
  const f = `${out}${name}.json`;
  if (existsSync(f)) console.log(`--- ${name}\n${san(JSON.stringify(JSON.parse(JSON.parse(readFileSync(f, "utf8")).stdin)))}`);
}
