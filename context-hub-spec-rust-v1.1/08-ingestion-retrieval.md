# 08 — Ingestion & Retrieval

## 1. Ingestion pipeline

```mermaid
flowchart TD
  A[Source registered] --> B[Upload / fetch]
  B --> C[Validate size, MIME, checksum, malware]
  C --> D[Store raw object]
  D --> E[Extract text and metadata]
  E --> F[Normalize and redact]
  F --> G[Chunk with locators]
  G --> H[Generate embeddings]
  H --> I[Persist chunks and search index]
  I --> J[Create reviewable context]
  J --> K[Human approval if policy requires]
  K --> L[Active context]
```

## 2. Ingestion requirements

- File type/size allowlist.
- Checksum for deduplication.
- Raw original immutable; derived output versioned.
- Preserve page, heading, paragraph and offsets where available.
- Parser failure must retain source and report structured error.
- Retry transient provider/network failures with exponential backoff + jitter.
- Poison jobs move to dead-letter state after configured attempts.
- Never mark source complete before all required indexing work succeeds.

## 3. Parsing strategy

Rust worker owns orchestration, validation and persistence. Parsing can be:
1. Native Rust libraries for supported formats.
2. External parser provider/service behind `DocumentParser` trait.
3. Separate Python parser service if format coverage (PDF/DOCX/XLSX/PPTX/OCR) is materially better.

Do not couple core domain model to a specific parser. Parser output should be normalized into:
`Document { title, blocks[], metadata, source_locator }`.

## 4. Chunking

- Chunk by semantic boundaries (heading/paragraph/table), not fixed characters only.
- Configurable target token count and overlap.
- Keep chunk parent `context_version_id`.
- Tables should preserve header context.
- Store locator metadata such as page, section, row range, offsets.
- Avoid chunking across unrelated sections.

## 5. Embeddings

Define port:
```rust
#[async_trait]
pub trait EmbeddingProvider: Send + Sync {
    async fn embed_documents(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbeddingError>;
    async fn embed_query(&self, text: &str) -> Result<Vec<f32>, EmbeddingError>;
}
```

- Store provider, model, dimension and preprocessing version in `embedding_profiles`.
- Do not mix vectors from different dimensions/models in the same index without explicit profile filtering.
- Re-embedding is a background migration, not an in-place silent replacement.
- Embedding outage must not lose source content.

## 6. Hybrid retrieval

1. Authenticate and resolve tenant scope.
2. Apply hard authorization/classification filters.
3. Generate query embedding.
4. Run PostgreSQL FTS and vector similarity search.
5. Merge with weighted reciprocal rank fusion (or calibrated scoring).
6. Apply freshness, active status, project and type weighting.
7. Deduplicate chunks by context version.
8. Optionally traverse allowed relations.
9. Rerank if enabled.
10. Return snippets with provenance and scores.

Example score:
`score = alpha * vector_score + beta * lexical_score + freshness_bonus + authority_bonus`

Weights must be tuned against a test dataset; do not assume generic values are optimal.

## 7. Context bundle builder

Inputs:
- task/query
- workspace/project scope
- allowed context types
- token budget
- max items
- include related flag

Selection:
- relevance
- authority/approval status
- freshness
- diversity (avoid many chunks from same source)
- token cost
- provenance availability

Output:
- compact context text
- item/version IDs
- citations/locators
- token estimate
- omitted items/reasons
- warnings for conflicts/stale context

## 8. Evaluation dataset

Build a small gold set:
- 30–100 realistic questions.
- expected relevant context IDs.
- expected answer facts and citations.
- adversarial cross-project queries.
Measure Recall@5/10, MRR/nDCG, citation correctness, unauthorized leakage (must be zero), latency p50/p95 and token cost.

## 9. Freshness and contradictions

- `expires_at` and `review_at` for volatile facts.
- New decision can `supersede` old decision.
- Conflicting active facts should be surfaced as conflict, not silently merged.
- Retrieval response can include `conflict_group` and `stale_warning`.
