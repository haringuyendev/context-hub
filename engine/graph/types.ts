import type { Symbol } from "../types.ts";

export type EdgeKind = "calls" | "imports" | "extends" | "implements" | "injects" | "handles_route" | "uses_entity";
export type Confidence = "high" | "low";
export type EdgeReason =
  | "same-class"
  | "same-file"
  | "receiver-type"
  | "import-resolved"
  | "using-visible"
  | "interface-fanout"
  | "name-unique-guess"
  | "declared"
  | "di-registration"
  | "ctor-param"
  | "convention";

export type GFile = { path: string; language: "csharp" | "typescript"; hash: string };
export type GSymbol = {
  id: string;
  kind: Symbol["kind"];
  name: string;
  qualified: string;
  file: string;
  line: number;
  end_line: number;
  summary?: string;
  module: string;
};
export type GEdge = { src: string; dst: string; kind: EdgeKind; confidence: Confidence; reason: EdgeReason };
export type GRoute = { verb: string; path: string; handler: string; framework: string };
export type GEntity = { id: string; name: string; table?: string; file: string; line: number };
export type GFlow = { id: string; label: string; entry: string; terminal: string; kind: "data" | "http" | "queue" | "leaf"; steps: string[] };
export type GUnresolved = { symbol: string; cause: "unknown-receiver" | "dynamic" | "external"; count: number };
export type GContract = { role: "provider" | "consumer"; verb: string; path: string; symbol: string };
export type Graph = {
  files: GFile[];
  symbols: GSymbol[];
  edges: GEdge[];
  routes: GRoute[];
  entities: GEntity[];
  flows: GFlow[];
  unresolved: GUnresolved[];
  contracts: GContract[];
};
