import { paramTypes } from "../extract/util.ts";
import type { GEdge, GSymbol } from "./types.ts";

export type MediatrCall = { from: string; callee: string; receiver?: string; receiverType?: string; arg0Type?: string };

const SENDS = new Set(["Send", "Publish"]);
const lastSegment = (name: string): string => name.split(".").pop() ?? name;

/**
 * MediatR dispatch: `x.Send(new Req(..))` / `x.Publish(new Outer.Req(..))` -> the `Handle` method of the class whose
 * first `Handle` parameter is `Req` (else the class named `<Req>Handler`). Zero or several candidates give no edge.
 */
export function mediatrEdges(input: { symbols: GSymbol[]; rawCalls: MediatrCall[]; read: (file: string) => string }): GEdge[] {
  const handles = input.symbols.filter((s) => s.kind === "method" && s.name === "Handle");
  const classes = input.symbols.filter((s) => s.kind === "class");
  const lines = new Map<string, string[]>();
  const signatureOf = (h: GSymbol): string => {
    let l = lines.get(h.file);
    if (!l) lines.set(h.file, (l = input.read(h.file).split("\n")));
    const text = l.slice(h.line - 1, h.end_line).join("\n");
    return text.slice(0, text.search(/\{|=>|;/) < 0 ? undefined : text.search(/\{|=>|;/));
  };
  const edges: GEdge[] = [];
  const seen = new Set<string>();
  for (const c of input.rawCalls) {
    if (!SENDS.has(c.callee) || !c.arg0Type) continue;
    const req = lastSegment(c.arg0Type);
    const qualifier = c.arg0Type.includes(".") ? c.arg0Type.slice(0, c.arg0Type.lastIndexOf(".")) : "";
    const fit = (typeName: string): boolean => {
      if (lastSegment(typeName) !== req) return false;
      return !qualifier || typeName === c.arg0Type || typeName.endsWith(`.${c.arg0Type}`) || !typeName.includes(".");
    };
    let hits = handles.filter((h) => fit(paramTypes(signatureOf(h))[0] ?? ""));
    if (hits.length === 0) {
      const owners = classes.filter((k) => k.name === `${req}Handler`);
      hits = owners.flatMap((k) => handles.filter((h) => h.file === k.file && h.qualified === `${k.qualified}.Handle`));
    }
    if (hits.length !== 1) continue;
    const key = `${c.from}\0${hits[0]!.id}`;
    if (seen.has(key)) continue;
    seen.add(key);
    edges.push({ src: c.from, dst: hits[0]!.id, kind: "calls", confidence: "high", reason: "convention" });
  }
  return edges;
}
