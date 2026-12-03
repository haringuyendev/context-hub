//! The `instructions` of the MCP `initialize` answer (src/mcp.ts): the shared product rules, then the caller's role.
use ctxhub_store::auth::Role;

pub const INSTRUCTIONS: &str = concat!(
    "Với câu hỏi về code hay việc cũ của repo đã ghi danh, gọi `hub` trước khi tự tìm. Khám phá diện rộng/cộng đồng/đa nguồn: `fast_search`; chi tiết tính năng/tác động: mode feature, mode overview; gọi một lần, đừng tự nối mode hay grep.",
    "\n",
    "Dẫn nguồn (repo, file, dòng, commit) từ kết quả hub; có more thì gọi lại đúng cursor; hub_get mở ref; branch bỏ trống là nhánh mặc định.",
    "\n",
    "Rỗng thì nói \"hub chưa có thông tin này\", không đoán.",
    "\n",
    "Nêu index lấy từ commit nào, ngày nào (xem hub_state).",
    "\n",
    "Tính năng là cụm file gọi nhau, tên theo thư mục; gọi hub_features lấy tên, đừng đoán.",
    "\n",
    "BA hoặc PO: kết thúc bằng mục \"Gợi ý task cho dev\".",
    "\n",
    "resolution: by-name nghĩa là \"có thể\", không phải \"chắc chắn\".",
    "\n",
    "Trả lời tiếng Việt; BA/PO dùng ngôn ngữ nghiệp vụ, tên file và hàm chỉ ghi ở phần nguồn; dev được nêu trực tiếp.",
    "\n",
    "Vào repo: hub_state (ghi chú làm dở, tri thức đang hiệu lực).",
    "\n",
    "Trước khi sửa file: `hub` mode find với đường dẫn file (hoặc hub_file).",
    "\n",
    "Cuối phiên có thay đổi: hub_note; quyết định lâu dài: hub_submit kind \"knowledge\"."
);

/// The shared instructions plus the caller's role, so the BA/PO-only rules can be applied.
pub fn instructions_for(role: Role) -> String {
    format!("{INSTRUCTIONS}\nNgười đang hỏi có vai: {role}.")
}
