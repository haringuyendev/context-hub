import type { Graph } from "./graph/types.ts";

export type Loc = { file: string; line: number; end_line?: number };

export type Symbol = {
  id: string; // <file>#<container>.<name>
  kind: "class" | "interface" | "method" | "ctor" | "property" | "function";
  name: string;
  container?: string;
  signature: string;
  body?: string;
  attributes: string[];
  attr_args?: Record<string, string>;
  feature?: string;
  module?: string;
  loc: Loc;
};

export type Call = { from: string; to: string; resolution: "by-name" };

export type Feature = { code: string; module: string; name?: string; files: string[] };

export type Endpoint = {
  verb: string;
  route: string;
  controller: string;
  method: string;
  sends?: string;
  feature: string;
  loc: Loc;
};

export type Handler = {
  request: string;
  handler: string;
  kind: "command" | "query";
  feature: string;
  loc: Loc;
  body?: string;
};

export type Service = {
  interface?: string;
  class: string;
  deps: string[];
  methods: string[];
  module: string;
  feature?: string;
  loc: Loc;
};

export type Entity = {
  table: string;
  module: string;
  props: { name: string; type: string }[];
  loc: Loc;
};

export type Migration = {
  date: string;
  feature?: string;
  module?: string;
  name: string;
  statements: string[];
  loc: Loc;
};

export type Report = { code: string; file: string };

export type TestFile = { file: string; module: string; feature?: string };

export type Commit = {
  hash: string;
  date: string;
  author: string;
  message: string;
  features: string[];
  jira: string[];
  files: string[];
};

export type DocChunk = { file: string; heading: string; text: string; features: string[]; loc: Loc };

export type Warning = { file: string; reason: string };

export type IndexJson = {
  engine_version: string;
  repo: string;
  branch: string;
  commit: string;
  ancestors: string[]; // at most 50
  indexed_at: string;
  conventions: string;
  files: string[]; // committed, non-excluded files, ascending
  features: Feature[];
  endpoints: Endpoint[];
  handlers: Handler[];
  services: Service[];
  entities: Entity[];
  migrations: Migration[];
  reports: Report[];
  tests: TestFile[];
  symbols: Symbol[];
  calls: Call[];
  commits: Commit[];
  docs: DocChunk[];
  warnings: Warning[];
  /** Code graph (symbols, edges, routes, entities, flows, contracts); absent in indexes from older engines. */
  graph?: Graph;
  /** Discovery graph (communities, normalized nodes/edges across code + docs); optional in older engines. */
  discovery_graph?: import("./graph/discovery-types.ts").DiscoveryGraph;
};
