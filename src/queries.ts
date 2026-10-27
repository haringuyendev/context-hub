// Read queries behind the MCP tools. Every answer cites a `Source`; "no data" is an `Empty`
// with a reason, never an exception. Split by concern under ./queries/.
export { type Empty, type Source, type SourceKind, type SymbolInfo } from "./queries/common.ts";
export { search, type SearchHit, type SearchKind, type SearchOptions } from "./queries/search.ts";
export {
  getFeature, getSymbol, impact, listFeatures,
  type Ambiguous, type FeatureSummary, type ImpactLevel, type SymbolAnswer,
} from "./queries/code.ts";
export { listProjects, logTool, timeline, type TimelineCommit, type TimelineFilter, type TimelineSubmission } from "./queries/history.ts";
export { getSource, type SourceText } from "./queries/source.ts";
