// Read queries behind the MCP tools. Every answer cites a `Source`; "no data" is an `Empty`
// with a reason, never an exception. Split by concern under ./queries/.
export { isEmpty, type Empty, type Source, type SourceKind, type SymbolInfo } from "./queries/common.ts";
export { search, type SearchHit, type SearchKind, type SearchOptions } from "./queries/search.ts";
export {
  FEATURE_SECTIONS, featureSection, featureSummary, getFeature, isFeatureSection, listFeatures, type FeatureSection, type FeatureSummary,
} from "./queries/code.ts";
export { fileHistory, recall, repoState, type FileView, type NoteView, type RecallItem, type RepoStateView, type Stale } from "./queries/memory.ts";
export { getSymbol, impact, type Ambiguous, type ImpactLevel, type SymbolAnswer } from "./queries/symbols.ts";
export { listProjects, logTool, timeline, type TimelineCommit, type TimelineFilter, type TimelineSubmission } from "./queries/history.ts";
export { getSource, getSourceLines, type SourceLines, type SourceText } from "./queries/source.ts";
