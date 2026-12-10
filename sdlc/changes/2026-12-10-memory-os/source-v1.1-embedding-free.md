# Memory OS v1.1 — Embedding-free (đề xuất, Hai dán vào phiên 2026-12-10)

Tóm tắt nguyên văn ý chính; bản đầy đủ nằm trong hội thoại ngày 2026-12-10.

- Bỏ embedding, vector DB, sqlite-vec khỏi phụ thuộc bắt buộc. Giữ interface `RetrievalProvider` để sau này thêm vector làm plugin tùy chọn.
- Truy xuất kết hợp 5 cơ chế: FTS5 + BM25 (nội dung), SQL (lọc metadata: phạm vi, thời gian), graph bằng recursive CTE (entities + relations), namespace phân cấp có summary và index (điều hướng), LLM + tools (hiểu ý định, chọn cách tìm).
- Agentic retrieval: hiểu ý định → chọn namespace và thực thể → FTS5/SQL/graph → đánh giá → tìm bổ sung nếu cần → ghép context. Giới hạn số bước.
- Atomic memory thêm title, summary, keywords, aliases, entities. LLM có thể tự sinh các trường này khi ghi.
- Knowledge graph trong SQLite: bảng entities (id, namespace_id, name, type, metadata) và relations (source_id, target_id, relation_type).
- Namespace phân cấp kiểu cây thư mục logic: global/, users/, projects/, agents/, episodes/ (daily, weekly, monthly). Mỗi namespace có summary và index. Progressive disclosure: chỉ đưa chi tiết khi agent cần.
- Tool MCP: remember, recall, search, update, forget, browse, get_index, get_summary, find_entity, get_relations, traverse, get_context, history, reflect.
- Nguyên tắc: SQLite-native, zero embedding dependency, graph-native, hierarchical knowledge, agentic retrieval, progressive disclosure, shared intelligence, MCP-first, local-first, model agnostic.
- Hạn chế tự nêu: yếu khi câu hỏi và nội dung không có từ chung; tiếng Việt cần chú ý tokenizer, dấu, đồng nghĩa, thuật ngữ song ngữ. Chưa benchmark.
- Bản đề xuất ghi stack Python; không áp dụng vì Hai đã chốt Rust ngày 2026-12-10.
