//! The 15 tools as `tools/list` lists them: name, description, input schema and annotations of src/mcp.ts. The input schemas are the JSON
//! Schema the TypeScript SDK derives from the zod schemas (tests/fixtures/mcp-tools-list.json is its `tools/list` answer, and
//! tests/mcp_transport.rs checks this table against it), kept as text so the key order and wording stay exactly as they are there.
use super::hub_tool::HUB_DESCRIPTION;
use ctxhub_store::queries::fast_search::FAST_SEARCH_DESCRIPTION;
use serde_json::{json, Value};

/// Appended to every read tool's description (not to `hub`, whose description is its own).
pub const EMPTY_HINT: &str = " Rỗng: \"hub chưa có thông tin này\".";

pub struct ToolDef {
    pub name: &'static str,
    /// The description before [EMPTY_HINT].
    pub description: &'static str,
    /// Whether the description ends with [EMPTY_HINT].
    pub empty_hint: bool,
    /// An agent with nobody at the keyboard refuses a tool that needs approval and lets a read-only one through.
    pub read_only: bool,
    /// The JSON Schema of the arguments, as JSON text.
    pub input_schema: &'static str,
}

impl ToolDef {
    pub fn full_description(&self) -> String {
        if self.empty_hint {
            format!("{}{EMPTY_HINT}", self.description)
        } else {
            self.description.to_string()
        }
    }

    pub fn schema(&self) -> Value {
        serde_json::from_str(self.input_schema).expect("the input schema of a tool is valid JSON")
    }

    /// The entry of `tools/list`.
    pub fn listed(&self) -> Value {
        json!({
            "name": self.name,
            "description": self.full_description(),
            "inputSchema": self.schema(),
            "annotations": { "readOnlyHint": self.read_only, "destructiveHint": false, "openWorldHint": false },
            "execution": { "taskSupport": "forbidden" },
        })
    }
}

pub fn tool(name: &str) -> Option<&'static ToolDef> {
    TOOLS.iter().find(|t| t.name == name)
}

pub static TOOLS: [ToolDef; 15] = [
    ToolDef {
        name: "fast_search",
        description: FAST_SEARCH_DESCRIPTION,
        empty_hint: true,
        read_only: true,
        input_schema: r##"{
 "type": "object",
 "properties": {
  "query": {
   "type": "string",
   "description": "Từ khóa, khái niệm hoặc triệu chứng cần tra cứu diện rộng (≤500 ký tự)"
  },
  "project": {
   "type": "string"
  },
  "repo": {
   "type": "string"
  },
  "branch": {
   "type": "string"
  },
  "head": {
   "type": "string",
   "description": "HEAD git hiện tại ở máy người gọi để tính staleness"
  },
  "depth": {
   "type": "integer",
   "minimum": 0,
   "maximum": 2,
   "description": "Số bước mở rộng trên đồ thị (0..2, mặc định 1)"
  },
  "limit": {
   "type": "integer",
   "minimum": 1,
   "maximum": 30,
   "description": "Số seed tối đa mỗi lượt (mặc định 12)"
  },
  "include_external": {
   "type": "boolean",
   "description": "Có gồm node phụ thuộc ngoài hay không (mặc định false)"
  },
  "demote_tests": {
   "type": "boolean",
   "description": "Hạ bậc file test trong kết quả seed (mặc định true)"
  },
  "cursor": {
   "type": "string",
   "description": "Lấy từ `more.args.cursor` ở trang trước"
  }
 },
 "required": [
  "query"
 ],
 "additionalProperties": false,
 "$schema": "http://json-schema.org/draft-07/schema#"
}"##,
    },
    ToolDef {
        name: "hub_projects",
        description: "Project: slug, tên, nhánh mặc định, repo. Gọi đầu tiên. Có repo thì trả các nhánh; commit và ngày index ở hub_state.",
        empty_hint: true,
        read_only: true,
        input_schema: r##"{
 "type": "object",
 "properties": {
  "repo": {
   "type": "string"
  },
  "cursor": {
   "type": "string"
  }
 },
 "additionalProperties": false,
 "$schema": "http://json-schema.org/draft-07/schema#"
}"##,
    },
    ToolDef {
        name: "hub_features",
        description: "Tính năng là cụm file gọi nhau, tên theo thư mục (mã, repo, số file, endpoint, tài liệu). Gọi trước khi đoán mã.",
        empty_hint: true,
        read_only: true,
        input_schema: r##"{
 "type": "object",
 "properties": {
  "project": {
   "type": "string"
  },
  "module": {
   "type": "string"
  },
  "query": {
   "type": "string"
  },
  "branch": {
   "type": "string"
  },
  "cursor": {
   "type": "string"
  }
 },
 "required": [
  "project"
 ],
 "additionalProperties": false,
 "$schema": "http://json-schema.org/draft-07/schema#"
}"##,
    },
    ToolDef {
        name: "hub_search",
        description: "Tìm toàn văn tài liệu, tính năng, symbol, commit, ghi chú, tri thức; mỗi kết quả có ref (đọc bằng hub_get), at.",
        empty_hint: true,
        read_only: true,
        input_schema: r##"{
 "type": "object",
 "properties": {
  "query": {
   "type": "string"
  },
  "project": {
   "type": "string",
   "description": "trống = mọi project"
  },
  "kinds": {
   "type": "array",
   "items": {
    "type": "string",
    "enum": [
     "doc",
     "feature",
     "symbol",
     "commit",
     "note",
     "file",
     "knowledge"
    ]
   },
   "description": "thu hẹp loại kết quả; knowledge có status, kể cả đã nghỉ"
  },
  "limit": {
   "type": "integer",
   "exclusiveMinimum": 0,
   "description": "tối đa 20"
  },
  "branch": {
   "type": "string"
  },
  "cursor": {
   "type": "string"
  }
 },
 "required": [
  "query"
 ],
 "additionalProperties": false,
 "$schema": "http://json-schema.org/draft-07/schema#"
}"##,
    },
    ToolDef {
        name: "hub_feature",
        description: "Tóm tắt một tính năng kèm danh sách file; mã chưa có thì tìm như hub mode feature; gọi lại với section để xem chi tiết, mỗi dòng có ref, at.",
        empty_hint: true,
        read_only: true,
        input_schema: r##"{
 "type": "object",
 "properties": {
  "project": {
   "type": "string"
  },
  "code": {
   "type": "string"
  },
  "branch": {
   "type": "string",
   "description": "nhánh đã đọc; other_branches trong kết quả là nhánh khác"
  },
  "section": {
   "type": "string",
   "description": "endpoints, handlers, services, entities, migrations, tests, reports, docs, commits; trống = tóm tắt"
  },
  "cursor": {
   "type": "string"
  }
 },
 "required": [
  "project",
  "code"
 ],
 "additionalProperties": false,
 "$schema": "http://json-schema.org/draft-07/schema#"
}"##,
    },
    ToolDef {
        name: "hub_symbol",
        description: "Một class/hàm: vị trí, callers, callees, notes; reason \"ambiguous\" thì gọi lại bằng tên từ candidates.",
        empty_hint: true,
        read_only: true,
        input_schema: r##"{
 "type": "object",
 "properties": {
  "project": {
   "type": "string"
  },
  "name": {
   "type": "string",
   "description": "Container.Name, hoặc tên đầy đủ (qualified) từ candidates"
  },
  "branch": {
   "type": "string"
  },
  "cursor": {
   "type": "string"
  }
 },
 "required": [
  "project",
  "name"
 ],
 "additionalProperties": false,
 "$schema": "http://json-schema.org/draft-07/schema#"
}"##,
    },
    ToolDef {
        name: "hub_impact",
        description: "Ảnh hưởng khi sửa class/hàm; resolution: by-name nghĩa là \"có thể\".",
        empty_hint: true,
        read_only: true,
        input_schema: r##"{
 "type": "object",
 "properties": {
  "project": {
   "type": "string"
  },
  "target": {
   "type": "string",
   "description": "Container.Name"
  },
  "branch": {
   "type": "string"
  },
  "depth": {
   "type": "integer",
   "minimum": 0,
   "maximum": 10,
   "description": "mặc định 3"
  },
  "head": {
   "type": "string",
   "description": "commit đang làm"
  },
  "cursor": {
   "type": "string"
  }
 },
 "required": [
  "project",
  "target"
 ],
 "additionalProperties": false,
 "$schema": "http://json-schema.org/draft-07/schema#"
}"##,
    },
    ToolDef {
        name: "hub_timeline",
        description: "Lịch sử: các lần nộp và commit, mới nhất trước.",
        empty_hint: true,
        read_only: true,
        input_schema: r##"{
 "type": "object",
 "properties": {
  "project": {
   "type": "string"
  },
  "author": {
   "type": "string"
  },
  "feature": {
   "type": "string"
  },
  "since": {
   "type": "string",
   "description": "vd 2026-10-01"
  },
  "cursor": {
   "type": "string"
  }
 },
 "required": [
  "project"
 ],
 "additionalProperties": false,
 "$schema": "http://json-schema.org/draft-07/schema#"
}"##,
    },
    ToolDef {
        name: "hub_get",
        description: "Đọc nội dung gốc sau một ref (hoặc source); còn more thì gọi lại đúng more.",
        empty_hint: true,
        read_only: true,
        input_schema: r##"{
 "type": "object",
 "properties": {
  "ref": {
   "type": "string"
  },
  "source": {
   "type": "object",
   "properties": {
    "submission_id": {
     "type": "integer"
    },
    "repo": {
     "type": "string"
    },
    "branch": {
     "type": "string"
    },
    "file": {
     "type": "string"
    },
    "line": {
     "type": "integer"
    },
    "end_line": {
     "type": "integer"
    },
    "commit": {
     "type": "string"
    },
    "kind": {
     "type": "string",
     "enum": [
      "code",
      "doc",
      "note",
      "commit",
      "knowledge"
     ]
    }
   },
   "required": [
    "submission_id",
    "file",
    "kind"
   ],
   "additionalProperties": false
  },
  "from_line": {
   "type": "integer",
   "minimum": 1,
   "description": "đọc từ dòng này"
  },
  "cursor": {
   "type": "string"
  }
 },
 "additionalProperties": false,
 "$schema": "http://json-schema.org/draft-07/schema#"
}"##,
    },
    ToolDef {
        name: "hub_state",
        description: "Tình trạng một repo: index, ghi chú làm dở, tri thức. Gọi khi bắt đầu làm việc.",
        empty_hint: true,
        read_only: true,
        input_schema: r##"{
 "type": "object",
 "properties": {
  "project": {
   "type": "string"
  },
  "repo": {
   "type": "string"
  },
  "branch": {
   "type": "string"
  },
  "cursor": {
   "type": "string"
  }
 },
 "required": [
  "project",
  "repo"
 ],
 "additionalProperties": false,
 "$schema": "http://json-schema.org/draft-07/schema#"
}"##,
    },
    ToolDef {
        name: "hub_file",
        description: "Hub biết gì về file: ghi chú, tri thức, commit, tính năng. Gọi trước khi sửa file.",
        empty_hint: true,
        read_only: true,
        input_schema: r##"{
 "type": "object",
 "properties": {
  "project": {
   "type": "string"
  },
  "repo": {
   "type": "string"
  },
  "path": {
   "type": "string",
   "description": "mục knowledge của file có dấu stale"
  },
  "cursor": {
   "type": "string"
  }
 },
 "required": [
  "project",
  "repo",
  "path"
 ],
 "additionalProperties": false,
 "$schema": "http://json-schema.org/draft-07/schema#"
}"##,
    },
    ToolDef {
        name: "hub",
        description: HUB_DESCRIPTION,
        empty_hint: false,
        read_only: true,
        input_schema: r##"{
 "type": "object",
 "properties": {
  "mode": {
   "type": "string",
   "description": "find | symbol | impact | changes | recall | get"
  },
  "q": {
   "type": "string"
  },
  "ref": {
   "type": "string"
  },
  "head": {
   "type": "string",
   "description": "commit đang làm"
  },
  "project": {
   "type": "string"
  },
  "repo": {
   "type": "string"
  },
  "branch": {
   "type": "string"
  },
  "cursor": {
   "type": "string"
  }
 },
 "required": [
  "mode"
 ],
 "additionalProperties": false,
 "$schema": "http://json-schema.org/draft-07/schema#"
}"##,
    },
    ToolDef {
        name: "hub_note",
        description: "Chỉ dev/admin. Ghi chú cuối phiên làm việc. Không dán nguyên văn hội thoại; mật khẩu, khóa API bị che.",
        empty_hint: false,
        read_only: false,
        input_schema: r##"{
 "type": "object",
 "properties": {
  "project": {
   "type": "string"
  },
  "repo": {
   "type": "string"
  },
  "branch": {
   "type": "string"
  },
  "commit": {
   "type": "string"
  },
  "dirty": {
   "type": "boolean"
  },
  "session_id": {
   "type": "string"
  },
  "agent": {
   "type": "string"
  },
  "refs": {
   "type": "object",
   "properties": {
    "files": {
     "type": "array",
     "items": {
      "type": "string"
     },
     "default": []
    },
    "symbols": {
     "type": "array",
     "items": {
      "type": "string"
     },
     "default": []
    },
    "features": {
     "type": "array",
     "items": {
      "type": "string"
     },
     "default": []
    },
    "tickets": {
     "type": "array",
     "items": {
      "type": "string"
     },
     "default": []
    }
   },
   "additionalProperties": false
  },
  "sections": {
   "type": "object",
   "properties": {
    "doing": {
     "type": "string"
    },
    "done": {
     "type": "string"
    },
    "decisions": {
     "type": "string"
    },
    "abandoned": {
     "type": "string"
    },
    "pointers": {
     "type": "string"
    },
    "next": {
     "type": "string"
    }
   },
   "required": [
    "doing",
    "done",
    "decisions",
    "abandoned",
    "pointers",
    "next"
   ],
   "additionalProperties": false
  }
 },
 "required": [
  "project",
  "repo",
  "branch",
  "commit",
  "refs",
  "sections"
 ],
 "additionalProperties": false,
 "$schema": "http://json-schema.org/draft-07/schema#"
}"##,
    },
    ToolDef {
        name: "hub_submit_document",
        description: "Nộp tài liệu đặc tả (.md, .txt, .docx, .pdf) ≤10MB; nhị phân gửi encoding \"base64\". Mọi vai.",
        empty_hint: false,
        read_only: false,
        input_schema: r##"{
 "type": "object",
 "properties": {
  "project": {
   "type": "string"
  },
  "filename": {
   "type": "string"
  },
  "content": {
   "type": "string"
  },
  "encoding": {
   "type": "string",
   "enum": [
    "text",
    "base64"
   ],
   "default": "text"
  },
  "note": {
   "type": "string"
  }
 },
 "required": [
  "project",
  "filename",
  "content"
 ],
 "additionalProperties": false,
 "$schema": "http://json-schema.org/draft-07/schema#"
}"##,
    },
    ToolDef {
        name: "hub_submit",
        description: "Chỉ dev/admin. Nộp kind \"code-index\", \"session-note\", \"knowledge\" hoặc \"discovery-graph\"; mật khẩu, khóa API bị che.",
        empty_hint: false,
        read_only: false,
        input_schema: r##"{
 "type": "object",
 "properties": {
  "kind": {
   "type": "string",
   "enum": [
    "code-index",
    "session-note",
    "knowledge",
    "discovery-graph"
   ]
  },
  "project": {
   "type": "string"
  },
  "index_gz_base64": {
   "type": "string"
  },
  "summary": {
   "type": "string"
  },
  "repo": {
   "type": "string"
  },
  "branch": {
   "type": "string"
  },
  "commit": {
   "type": "string"
  },
  "text": {
   "type": "string"
  },
  "ancestors": {
   "type": "array",
   "items": {
    "type": "string"
   }
  },
  "discovery_graph_json": {
   "type": "string",
   "description": "kind discovery-graph: JSON DiscoveryGraph v1 hoặc Graphify graph.json"
  },
  "from_candidate": {
   "type": "integer",
   "description": "kind knowledge: id ứng viên được nhận (accept)"
  },
  "knowledge": {
   "type": "object",
   "properties": {
    "repo": {
     "type": "string"
    },
    "key": {
     "type": "string",
     "description": "trống = từ tiêu đề; cùng key = phiên bản mới; lỗi key_exists thì đặt key rõ ràng"
    },
    "kind": {
     "type": "string",
     "enum": [
      "decision",
      "convention",
      "fact",
      "guide"
     ],
     "description": "decision, convention, fact hoặc guide"
    },
    "title": {
     "type": "string",
     "description": "≤200 ký tự"
    },
    "body": {
     "type": "string",
     "description": "≤2.000 ký tự"
    },
    "refs": {
     "type": "object",
     "properties": {
      "files": {
       "type": "array",
       "items": {
        "type": "string"
       }
      },
      "features": {
       "type": "array",
       "items": {
        "type": "string"
       }
      },
      "tickets": {
       "type": "array",
       "items": {
        "type": "string"
       }
      }
     },
     "additionalProperties": false
    },
    "supersedes": {
     "type": "string"
    },
    "status": {
     "type": "string",
     "enum": [
      "active",
      "retired",
      "rejected"
     ]
    },
    "agent": {
     "type": "string"
    }
   },
   "required": [
    "kind",
    "title",
    "body"
   ],
   "additionalProperties": false
  }
 },
 "required": [
  "kind",
  "project"
 ],
 "additionalProperties": false,
 "$schema": "http://json-schema.org/draft-07/schema#"
}"##,
    },
];
