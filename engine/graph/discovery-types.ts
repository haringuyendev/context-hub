export type DiscoveryNodeKind =
  | "code"
  | "document"
  | "section"
  | "endpoint"
  | "entity"
  | "external";

export type DiscoveryEdgeRelation =
  | "calls"
  | "imports"
  | "extends"
  | "implements"
  | "injects"
  | "handles_route"
  | "uses_entity"
  | "links_to"
  | "defines"
  | "documents"
  | "semantically_similar_to";

export type DiscoveryConfidence = "EXTRACTED" | "INFERRED" | "AMBIGUOUS";

export interface DiscoveryNode {
  id: string;
  label: string;
  file?: string;
  line?: number;
  kind?: DiscoveryNodeKind;
  community: number;
  degree?: number;
}

export interface DiscoveryEdge {
  src: string;
  dst: string;
  relation: string;
  confidence?: DiscoveryConfidence;
  weight?: number;
}

export interface DiscoveryCommunity {
  id: number;
  label: string;
  cohesion: number;
  node_count: number;
  top_nodes: string[];
}

export interface DiscoveryGraph {
  version: 1;
  producer: "ctxhub-louvain" | "graphify-v1";
  hub_threshold: number;
  nodes: DiscoveryNode[];
  edges: DiscoveryEdge[];
  communities: DiscoveryCommunity[];
}
