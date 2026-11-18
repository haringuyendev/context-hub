# Review: Context Hub hợp nhất (lát 0–4)

## Lát 0–1 (điểm dừng Task 18, 2026-11-19)
Phạm vi: df49272..db00271. Reviewer độc lập (model mạnh nhất), theo REVIEW.md, spec R1–R18, plan.
- Important I1: `hub_feature` (không section) vượt trần 4.096 byte khi tính năng có nhiều tên gọi hoặc nhánh (đo 5.248 byte) — đã sửa ở db00271 (giữ 5 mới nhất + tổng; `pageObject` cắt phần nền khi gần chạm trần). Re-review: ADDRESSED.
- Minor M1: `versions` của mục tri thức không cắt được; câu truy vấn dài lặp lại trong `more.args` — đã sửa ở db00271 (10 phiên bản mới nhất + tổng; `hub_search` từ chối truy vấn > 500 ký tự, `hub_features` cắt bản lặp còn 500). Re-review: ADDRESSED; còn một Minor: trang 2 của `hub_features` với truy vấn > 500 ký tự dùng bản đã cắt.
- Minor M2–M4 (hoãn): hình dạng câu trả lời mảng trần/`{items, more}` khác nhau giữa trang; con trỏ theo tiến trình, `ref` không kiểm quyền (như `source` cũ); token hub của bộ đo có quyền ghi.
- Kiểm: chỉ ba file test cũ bị đổi, mọi khẳng định đổi đều nằm trong danh sách được phép; plugin/codex/antigravity/desktop không đọc hình dạng cũ.
- Test: 830 pass / 5 skip / 0 fail; `bunx tsc --noEmit` sạch.
Kết luận lát: sẵn sàng cho lát 3. Phần đo mốc (Task 18 Step 1–4) chờ anh Hai cho phép khởi động lại hub thật.
