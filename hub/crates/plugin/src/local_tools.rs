//! plugin/core/local-tools.ts: the nine tools the bridge serves itself next to the hub's own: their catalogue (names, descriptions, JSON
//! schemas, annotations) and the routing of a `tools/call` to them. Task 26 wires `call` and `TOOLS` into the stdio bridge.
use crate::hub_client::call_hub_tool;
use crate::output_store::Store;
use crate::tools::{self, fetch::FetchDeps, ToolCtx, ToolResult, ToolStore};
use anyhow::Result;
use serde_json::{json, Value};
use std::cell::OnceCell;
use std::path::PathBuf;
use std::time::Duration;

/// A local tool never waits longer than this for the hub.
pub const HUB_CALL_TIMEOUT: Duration = Duration::from_millis(1200);

/// A tool of the catalogue. `schema` and `annotations` are JSON text, exactly what `tools/list` carries.
#[derive(Debug, Clone, Copy)]
pub struct ToolDef {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: &'static str,
    pub annotations: Option<&'static str>,
}

impl ToolDef {
    /// The `tools/list` entry: `{ name, description, inputSchema, annotations? }`.
    pub fn to_value(&self) -> Value {
        let mut v = json!({"name": self.name, "description": self.description, "inputSchema": serde_json::from_str::<Value>(self.schema).unwrap_or(Value::Null)});
        if let Some(a) = self.annotations {
            v["annotations"] = serde_json::from_str(a).unwrap_or(Value::Null);
        }
        v
    }
}

/// The catalogue, in the order `tools/list` shows it.
pub static TOOLS: [ToolDef; 9] = [
    ToolDef {
        name: "hub_exec",
        description: "Chạy mã (shell, javascript, typescript) trên máy. Dùng cho lệnh build/test, tải web, đọc log hoặc dữ liệu lớn: output đầy đủ được cất trên máy, chỉ trả phần cần; ghi `intent` là điều cần tìm. Script javascript/typescript có sẵn `hub` để làm trọn chuỗi tra cứu trong một bước (kết quả trung gian không vào ngữ cảnh, chỉ in điều cần): `await hub.find(q)`, `await hub.symbol(tên)`, `await hub.impact(tên)` (gọi tool hub), `hub.search(q, {id?})` (kho output cục bộ), `hub.read(path, {offset?, limit?})` (file trong dự án, theo dòng), `await hub.fetch(url)` ({text, status}), `await hub.save(tên, giá trị)` / `await hub.load(tên)` / `await hub.list()` (lưu và lấy lại kết quả có tên giữa các script trong dự án: JSON, tối đa 1 MB, secret bị che, giữ 7 ngày).",
        schema: r##"{"type":"object","properties":{"language":{"type":"string","enum":["shell","javascript","typescript"],"description":"Ngôn ngữ của code"},"code":{"type":"string","description":"Mã cần chạy"},"intent":{"type":"string","description":"Điều cần tìm trong output"},"cwd":{"type":"string","description":"Thư mục chạy (phải nằm trong thư mục dự án); mặc định là thư mục khởi động"},"timeout_ms":{"type":"number","description":"Giới hạn thời gian (ms); mặc định 120000, tối đa 600000"}},"required":["language","code"]}"##,
        annotations: None,
    },
    ToolDef {
        name: "hub_batch",
        description: "Chạy nhiều lệnh shell trong một lượt gọi (mặc định lần lượt; `parallel: true` chạy cùng lúc, chỉ cho lệnh không phụ thuộc nhau), cất output từng lệnh trên máy, trả các đoạn khớp `queries`; lệnh lỗi tự kèm `excerpt`. Tối đa 20 lệnh; một lệnh bị từ chối thì không lệnh nào chạy.",
        schema: r##"{"type":"object","properties":{"commands":{"type":"array","maxItems":20,"description":"Các lệnh, chạy theo thứ tự trừ khi parallel","items":{"type":"object","properties":{"label":{"type":"string","description":"Tên ngắn của lệnh"},"command":{"type":"string","description":"Lệnh shell"}},"required":["label","command"]}},"queries":{"type":"array","items":{"type":"string"},"description":"Điều cần tìm trong output của cả nhóm lệnh"},"cwd":{"type":"string","description":"Thư mục chạy (phải nằm trong thư mục dự án); mặc định là thư mục khởi động"},"timeout_ms":{"type":"number","description":"Giới hạn thời gian mỗi lệnh (ms); mặc định 120000, tối đa 600000"},"parallel":{"type":"boolean","description":"Chạy các lệnh cùng lúc (chỉ cho lệnh không phụ thuộc nhau); mặc định false"},"concurrency":{"type":"number","description":"Số lệnh chạy cùng lúc khi parallel; mặc định 4, tối đa 8"},"budget_ms":{"type":"number","description":"Quỹ thời gian cả lần gọi khi parallel (ms); mặc định và tối đa 600000; lệnh chưa kịp chạy có not_run"}},"required":["commands"]}"##,
        annotations: None,
    },
    ToolDef {
        name: "hub_index",
        description: "Cất một file trong dự án hoặc một đoạn văn bản vào kho output trên máy để tìm lại bằng hub_find_output mà không tốn ngữ cảnh. Truyền đúng một trong `path` hoặc `text`; không nhận file secret hay file nhị phân.",
        schema: r##"{"type":"object","properties":{"path":{"type":"string","description":"File trong thư mục dự án (tối đa 50 MB)"},"text":{"type":"string","description":"Văn bản cần cất, thay cho path"},"label":{"type":"string","description":"Tên gợi nhớ; cất lại cùng label thì thay bản cũ"}},"required":["label"]}"##,
        annotations: None,
    },
    ToolDef {
        name: "hub_fetch",
        description: "Tải một trang web (http/https) về máy, bỏ thẻ HTML, cất vào kho output rồi trả số đoạn; đọc bằng hub_find_output. Từ chối địa chỉ nội bộ trừ host nằm trong `fetch_allow` của config.",
        schema: r##"{"type":"object","properties":{"url":{"type":"string","description":"Địa chỉ http hoặc https"},"label":{"type":"string","description":"Tên gợi nhớ; mặc định là URL"}},"required":["url"]}"##,
        annotations: None,
    },
    ToolDef {
        name: "hub_find_output",
        description: "Tìm một lần trong output đã cất trên máy (hub_exec, hub_batch, hub_index, hub_fetch) và trong index code của hub (file, symbol, tính năng). Trả `output.hits` (đoạn khớp, xếp đoạn nhắc file/symbol của phần code lên trước) và `code` (mục từ hub, hoặc `reason` khi hub không trả lời kịp); `next` là con trỏ trang tiếp. Có `id` thì chỉ tìm trong output đó, không hỏi hub.",
        schema: r##"{"type":"object","properties":{"q":{"type":"string","description":"Từ khóa cần tìm"},"id":{"type":"string","description":"Giới hạn trong một output (id từ hub_exec)"},"cursor":{"type":"string","description":"Con trỏ trang tiếp"}},"required":["q"]}"##,
        annotations: Some(r##"{"readOnlyHint":true}"##),
    },
    ToolDef {
        name: "hub_resume",
        description: "Đọc lại trạng thái phiên đang chạy sau khi ngữ cảnh bị nén: việc đang làm, file đã sửa, lệnh gần nhất và lỗi chưa xử lý (khối tối đa 2.048 byte). Dòng dài ghi `(seq N)`; truyền `seq` để đọc nguyên bản ghi đó, `cursor` để đọc tiếp phần còn lại.",
        schema: r##"{"type":"object","properties":{"seq":{"type":"number","description":"Số thứ tự bản ghi trong sổ phiên, lấy từ khối trạng thái"},"cursor":{"type":"string","description":"Con trỏ đọc tiếp một bản ghi dài (đi kèm seq)"}}}"##,
        annotations: Some(r##"{"readOnlyHint":true}"##),
    },
    ToolDef {
        name: "hub_stats",
        description: "Xem các tool cục bộ đã tiết kiệm bao nhiêu: theo phiên này và 7 ngày (dữ liệu gốc, phần agent nhận, tỉ lệ giữ lại, theo từng tool) và dung lượng kho output trên máy. Số của máy này, không cộng với số của server.",
        schema: r##"{"type":"object","properties":{}}"##,
        annotations: Some(r##"{"readOnlyHint":true}"##),
    },
    ToolDef {
        name: "hub_doctor",
        description: "Kiểm tra cài đặt hub trên máy này: cấu hình và token, hub tới được, kho output và FTS5, hook hub đã bật, context-mode, 5 tool được cho phép sẵn. Mỗi dòng ĐẠT, LỖI (kèm lệnh sửa) hoặc CHÚ Ý.",
        schema: r##"{"type":"object","properties":{}}"##,
        annotations: Some(r##"{"readOnlyHint":true}"##),
    },
    ToolDef {
        name: "hub_purge",
        description: "Xóa output đã cất trên máy. Cần `confirm: true` và đúng một phạm vi: `session` (id phiên, hoặc \"current\" cho phiên này; id hiện ở hub_stats), `label` (tên gợi nhớ) hoặc `all: true`. Trả số mục đã xóa.",
        schema: r##"{"type":"object","properties":{"confirm":{"type":"boolean","description":"Phải là true để xóa"},"session":{"type":"string","description":"Id phiên, hoặc \"current\" cho phiên này"},"label":{"type":"string","description":"Xóa output mang label này"},"all":{"type":"boolean","description":"Xóa toàn bộ output"}},"required":["confirm"]}"##,
        annotations: None,
    },
];

/// The catalogue as `tools/list` entries.
pub fn tool_list() -> Vec<Value> {
    TOOLS.iter().map(ToolDef::to_value).collect()
}

pub fn is_local_tool(name: &str) -> bool {
    TOOLS.iter().any(|t| t.name == name)
}

/// What every call gets: where it starts, the project root it must stay inside, the session, and how the output store is opened
/// (lazily, kept once it opened, with retention: the bridge's store is the one that sweeps what is past its keep time).
pub struct LocalCtx {
    pub cwd: PathBuf,
    pub project_dir: PathBuf,
    pub session: String,
    pub reply_limit: Option<usize>,
    /// The `hub` tool called from a local tool: the parsed result, None when unreachable, or `{"error": ...}`. None here means no hub.
    pub call_hub: Option<Box<tools::HubCall<'static>>>,
    store_dir: Option<PathBuf>,
    store: OnceCell<Store>,
}

impl LocalCtx {
    pub fn new(
        cwd: impl Into<PathBuf>,
        project_dir: impl Into<PathBuf>,
        session: impl Into<String>,
    ) -> Self {
        LocalCtx {
            cwd: cwd.into(),
            project_dir: project_dir.into(),
            session: session.into(),
            reply_limit: None,
            call_hub: None,
            store_dir: None,
            store: OnceCell::new(),
        }
    }

    /// Calls the hub of `CTXHUB_CONFIG_DIR` with `call_hub_tool` (never longer than 1.2 s).
    pub fn with_hub(mut self) -> Self {
        let project = self.project_dir.clone();
        self.call_hub = Some(Box::new(move |args| {
            call_hub_tool(&project, args, HUB_CALL_TIMEOUT)
        }));
        self
    }

    /// Opens the store in `dir` instead of `<CTXHUB_CONFIG_DIR>/sandbox`.
    pub fn with_store_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.store_dir = Some(dir.into());
        self
    }

    fn store(&self) -> Option<&Store> {
        // only a successful open is kept: a failed one is tried again on the next call (the TS getStore)
        if self.store.get().is_none() {
            let store = Store::open_with_retention(
                &self.store_dir.clone().unwrap_or_else(Store::default_dir),
            )
            .ok()?;
            let _ = self.store.set(store);
        }
        self.store.get()
    }
}

fn message(r: ToolResult) -> Value {
    r.to_value()
}

/// Runs a local tool and returns the MCP `tools/call` result (`{ content, isError? }`). A tool that is not local is an error result.
pub fn call(name: &str, args: &Value, ctx: &LocalCtx) -> Result<Value> {
    let empty = json!({});
    let args = if args.is_object() { args } else { &empty };
    let get = || ctx.store().map(|s| s as &dyn ToolStore);
    let hub_call = ctx.call_hub.as_deref();
    let mut tool = ToolCtx::new(&ctx.cwd, &ctx.project_dir, &ctx.session, &get);
    tool.reply_limit = ctx.reply_limit;
    tool.call_hub = hub_call;
    let result = match name {
        "hub_exec" => tools::exec::exec_tool(args, &tool),
        "hub_batch" => tools::batch::batch_tool(args, &tool),
        "hub_index" => tools::index::index_tool(args, &tool),
        "hub_fetch" => tools::fetch::fetch_tool(args, &tool, &FetchDeps::default()),
        "hub_find_output" => tools::find::find_tool(args, &tool),
        "hub_resume" => {
            let r = tools::resume::resume_tool(args, &tool);
            // resume reads the session journal, not stored output: served and source are the same bytes
            if !r.is_error {
                if let Some(s) = get() {
                    let _ = s.record_usage(
                        &ctx.session,
                        "hub_resume",
                        r.text.len() as i64,
                        r.text.len() as i64,
                    ); // best effort
                }
            }
            r
        }
        "hub_stats" => tools::ops::stats_tool(&tool),
        "hub_doctor" => tools::ops::doctor_tool(&tool),
        "hub_purge" => tools::ops::purge_tool(args, &tool),
        other => tools::fail(format!("không có tool {other}")),
    };
    Ok(message(result))
}
