# Chạy end-to-end local trên his-server

Ghi lại lần chạy thử Context Hub trên repo thật `his-server` (C# .NET) ngày 2026-10-28: dựng server local, index và nộp code, nộp tài liệu, hỏi 5 câu chuẩn qua đúng đường của BA (cầu nối Claude Desktop `mcp-remote`), rồi thử hook sau commit.

Lần chạy này làm trên một **bản clone dùng một lần** của his-server (`git clone --local`), không đụng tới checkout thật. Token chỉ nằm trong file tạm; tài liệu này dùng `<token>`, `<port>`, `<đường dẫn>` thay cho giá trị thật.

> **Từ plugin 1.0.0** hub chạy bằng binary Rust `ctxhub` (xem README): các lệnh bên dưới đã viết lại theo `ctxhub serve|admin|index|install`. Các mục đo Codex và Antigravity ở cuối file (và `docs/hook-contract.md`) là ghi lại lần đo thời bản Bun (0.6.x, tag `v0.6.0-bun`): các script `scripts/hook-probe/` vẫn nằm trong cây nguồn (công cụ đo cũ, chạy riêng bằng `bun`, không import code đã gỡ), còn đường dẫn `plugin/bin/mcp-bridge.ts`, `plugin/hooks/*.ts` nhắc trong đó đã gỡ khỏi cây nguồn (ở tag `v0.6.0-bun`).

## a. Các bước lặp lại được

Quy ước: `<ctxhub>` là checkout context_hub, `<his>` là repo his-server cần index, `<tmp>` là thư mục tạm.

```bash
# 0. Bản clone dùng một lần (bỏ qua nếu chạy thẳng trên checkout thật, xem mục d)
git clone --local <đường dẫn his-server> <tmp>/his-server
cd <tmp>/his-server
git config user.name dev1 && git config user.email dev1@example.invalid
git remote set-head origin stable/main     # cho giống origin/HEAD của checkout thật

# 1. Server: chạy ở một terminal riêng (hoặc chạy nền), để nguyên cho tới cuối
cd <ctxhub>
CTXHUB_DATA=<tmp>/data PORT=<port> ctxhub serve
#    -> context-hub listening on http://0.0.0.0:<port>  data=<tmp>/data

# 2. Project và tài khoản (terminal khác, cùng CTXHUB_DATA). Mỗi lệnh user in token một lần.
cd <ctxhub>
CTXHUB_DATA=<tmp>/data ctxhub admin project add his-server "HIS Server" --default-branch main
CTXHUB_DATA=<tmp>/data ctxhub admin user add hai --role admin
CTXHUB_DATA=<tmp>/data ctxhub admin user add dev1 --role dev
CTXHUB_DATA=<tmp>/data ctxhub admin user add linh --role ba

# 3. Setup, index toàn bộ, nộp (token của dev1)
cd <his>                                   # trong lần chạy này: <tmp>/his-server
export CTXHUB_CONFIG_DIR=<tmp>/config      # token lưu ở đây, không ghi vào ~/.config/ctxhub
ctxhub index setup --project his-server --server http://localhost:<port> --token <token>
ctxhub index run --full
ctxhub index submit           # -> submitted #1 (replaced)

# 4 + 5. BA: cầu nối Claude Desktop, chạy đúng như desktop/manifest.json khai báo
#   (sh desktop/build.sh nếu desktop/node_modules chưa có)
AUTH_HEADER="Bearer <token>" node <ctxhub>/desktop/node_modules/mcp-remote/dist/proxy.js \
  http://localhost:<port>/mcp --header 'Authorization:${AUTH_HEADER}'
#   Nói MCP qua stdio: initialize -> tools/list -> tools/call ...
#   Nộp tài liệu: hub_submit_document {project, filename, content, note}

# 6. Hook: commit rỗng rồi xem log. Phải commit trong shell vẫn còn export CTXHUB_CONFIG_DIR
#    (hook kế thừa biến này; thiếu nó hook đọc ~/.config/ctxhub/token và báo thiếu token)
cd <his>
export CTXHUB_CONFIG_DIR=<tmp>/config
git commit --allow-empty -m "chore(M02F00720): test ctxhub hook"
tail -f "$(git rev-parse --absolute-git-dir)/ctxhub.log"   # -> submitted #<n> (replaced)
```

Trong lần chạy này, bước 4-6 do một script Bun nhỏ thay vai agent của BA: script đọc `desktop/manifest.json`, thay `${__dirname}`, `server_url` và token, mở cầu nối, rồi gửi lần lượt các lệnh gọi tool.

## b. Số đo

| Mục | Kết quả | Ngưỡng R11 |
|-----|---------|------------|
| Index toàn bộ (`run --full`) | 937 file (690 file `.cs`), **4 593 ms** (wall 4,7 s) | < 60 s |
| Kích thước `index.json.gz` | **1 251 750 byte (1 222 KB)** | < 20 MB |
| Cảnh báo | 23 = 22 dòng bị che secret (`password_assign`, 8 file) + 1 lỗi parse (`HIS.Server/Service/M06/M06F00220Service.cs`) | |
| Nộp (`submit`) | `submitted #1 (replaced)`, wall 838 ms | |
| Nội dung index | 79 tính năng, 517 endpoint, 132 handler, 483 service, 197 entity, 119 migration, 92 test, 14 660 symbol, 11 577 lời gọi, 200 commit, 131 đoạn tài liệu | |
| Tài liệu đặc tả `M02F40010-LaborChart-Integration.md` | `{"id":2,"chunks":23}` | chunks ≥ 1 |
| Tài liệu wiki `02-function-and-code-reference-catalog.md` (chưa commit trong his-server) | `{"id":3,"chunks":6}` | |
| `git commit` có hook | 1,18 s (hook chạy nền) | |
| Hook: commit tới dòng `submitted #4 (replaced)` | **3,9 s** (index lại 1 521 ms) | < 10 s |
| `hub_timeline(author: dev1)` sau hook | 2 lần nộp code-index (#4 commit `2cff01a7`, #1 commit `3fff6710`) | 2 gói |

Số submission của hook là #4 chứ không phải #2 như kế hoạch dự kiến, vì hai tài liệu ở bước 4 đã lấy #2 và #3 (cùng một dãy số).

## c. Năm câu hỏi chuẩn

Mọi lệnh gọi đi qua cầu nối `mcp-remote` với token `linh` (vai `ba`). Lúc `initialize`, server trả `instructions` gồm 8 quy tắc cộng dòng "Người đang hỏi có vai: ba." và 10 tool. Index đang dùng: repo `his-server`, nhánh `fix/PROJ-2498-swroleid-null`, commit `3fff6710` (2026-10-24), submission #1. Project khai báo nhánh mặc định `main`, nhưng hub chưa có index của nhánh này nên hub đọc nhánh được nộp gần nhất.

### Câu 1. "Tính năng chỉ định thuốc có cảnh báo tương tác chưa?"

Lệnh gọi:
1. `hub_projects {}`
2. `hub_features {project:"his-server", query:"chỉ định thuốc"}`, rồi `{query:"thuoc"}`, rồi `{}` (đủ 79 mã)
3. `hub_search {query:"tương tác thuốc"}`, `{query:"chỉ định thuốc"}`, `{query:"DrugInteraction"}`, `{query:"interaction"}`, `{query:"tuong tac thuoc", kinds:[doc,feature,commit,note]}`, `{query:"cảnh báo tương tác"}`, `{query:"tương tác", kinds:[doc]}`, `{query:"kê đơn thuốc"}`
4. `hub_feature {code:"M02F01000"}`, `hub_feature {code:"M02F00720"}`
5. `hub_get` (catalog #3 dòng 9; `M02F01000Service.cs` 34-79; `M02F00720Controller.cs` 97-114), `hub_search {query:"DrugInteractionAlert"}`, `hub_symbol {name:"M02F01000Service.CUDrugUtilizationAnalysis"}`, `hub_symbol {name:"CheckDuplicateMedication"}`, `hub_timeline {feature:"M02F01000"}`

Kết quả thô (rút gọn):
```
hub_features query "chỉ định thuốc" / "thuoc"  -> {"items":[],"reason":"no_match"}
hub_search "DrugInteraction" / "interaction"   -> {"items":[],"reason":"no_match"}
hub_search "tuong tac thuoc" -> doc | 02-function-and-code-reference-catalog.md:9 [#3]
   "| **M02F01000** | Phân tích sử dụng thuốc / Cảnh báo tương tác | ... | `M02_DrugInteractionAlert` |"
hub_get #3 dòng 9 -> "| **M02F00720** | Chỉ định thuốc, dịch truyền, y lệnh | ... | `M02_Prescription`, `M02_PrescriptionDetail` |"
hub_search "DrugInteractionAlert" -> chỉ 1 kết quả: tài liệu #3 dòng 9 (không có code)
hub_feature M02F01000:
  endpoints: POST api/M02F01000/CUDrugUtilizationAnalysis  HIS.API/Controllers/M02/M02F01000Controller.cs:24
  entities:  M02_DrugUtilizationAnalysis {ID,TPID,PresID,Status,Reason,...}  .../M02_DrugUtilizationAnalysis.cs:6
  docs: 02-function-and-code-reference-catalog.md:9 [#3]   commits: 0
hub_get M02F01000Service.cs:34-79 -> lưu/sửa M02_DrugUtilizationAnalysis theo TPID,
   "Tờ điều trị đã được phân tích", "Vui lòng nhập lý do"; không có kiểm tra tương tác
hub_symbol CUDrugUtilizationAnalysis -> callers: []  (chỉ được gọi qua endpoint)
hub_feature M02F00720: 17 endpoint, gồm POST api/M02F00720/CheckDuplicateMedication
   (M02F00720Controller.cs:97) -> M02F00720Commands.CheckDuplicateMedication (M02F00720Commands.cs:70)
   -> ResultData<DuplicateMedicationCheckResult>
```

Câu trả lời:

> **Kết luận**
> Hiện hub **không thấy** chức năng tự động cảnh báo tương tác giữa các thuốc khi bác sĩ chỉ định thuốc.
> - Màn chỉ định thuốc, dịch truyền, y lệnh là M02F00720 (theo danh mục chức năng). Màn này có bước **kiểm tra trùng thuốc** trong đơn, nhưng hub không có bước nào kiểm tra tương tác thuốc.
> - Danh mục chức năng ghi M02F01000 là "Phân tích sử dụng thuốc / Cảnh báo tương tác", kèm bảng dữ liệu `M02_DrugInteractionAlert`. Code thực tế không khớp với mô tả đó: M02F01000 chỉ cho **ghi nhận một lần phân tích sử dụng thuốc cho mỗi tờ điều trị** (trạng thái duyệt và lý do). Code không tính tương tác, và hub không thấy bảng `M02_DrugInteractionAlert` ở đâu ngoài tài liệu danh mục.
> - `hub_timeline` không có commit nào cho M02F01000.
>
> Index lấy từ commit `3fff6710`, nhánh `fix/PROJ-2498-swroleid-null`, nộp lúc 2026-10-27 17:40 (UTC).
>
> **Nguồn**
> - Danh mục chức năng: submission #3 `02-function-and-code-reference-catalog.md` dòng 9 (M02F00720 và M02F01000)
> - Kiểm tra trùng thuốc: `HIS.API/Controllers/M02/M02F00720Controller.cs:97-114`, `HIS.Server/Features/Command/M02/M02F00720Commands.cs:70` (#1, commit `3fff6710`)
> - Phân tích sử dụng thuốc: `HIS.API/Controllers/M02/M02F01000Controller.cs:24-40`, `HIS.Server/Service/M02/M02F01000Service.cs:34-79`, `HIS.Core/EntityFramework/Entity/M02/M02_DrugUtilizationAnalysis.cs:6-18` (#1, commit `3fff6710`)
> - `hub_search "DrugInteraction"`, `"interaction"`: không có kết quả. `hub_timeline feature M02F01000`: không có commit.
>
> **Gợi ý task cho dev**
> 1. Xác nhận với dược lâm sàng: cảnh báo tương tác có nằm ở hệ thống khác (dược, FE) hay chưa làm.
> 2. Nếu chưa làm: đặc tả "Cảnh báo tương tác thuốc khi chỉ định" ở M02F00720, gồm nguồn dữ liệu tương tác, mức cảnh báo, chặn hay chỉ nhắc, và cách dùng chung với kiểm tra trùng thuốc.
> 3. Sửa danh mục chức năng (wiki) cho đúng thực tế của M02F01000 (không có `M02_DrugInteractionAlert`).

### Câu 2. "Bug ký tablet ở M02F30000 có thể do đâu?"

Lệnh gọi: `hub_features {query:"M02F30000"}` → `hub_search {query:"ký tablet", kinds:[commit], limit:15}` → `hub_search {query:"ký tablet lỗi", kinds:[doc,note], limit:10}` → `hub_feature {code:"M02F30000"}` → `hub_timeline {feature:"M02F30000"}` → `hub_get` ×5 (commit `3fff6710`, `18214837`, `a1853780`, `e492dfba`, `48a8332d`) → `hub_get` ×2 (spec dòng 53 và 150) → `hub_search {query:"TabletSigner", kinds:[symbol]}`

Kết quả thô (rút gọn):
```
hub_features M02F30000 -> counts {endpoints:12, handlers:33, entities:40, docs:22}
hub_timeline feature M02F30000 (commits, mới nhất trước):
  3fff6710 2026-10-24 fix: huỷ ký tablet ghi nhận ở bước người bệnh, không đụng bước bác sĩ
  18214837 2026-10-24 fix: SWRoleID nullable — chứng từ người bệnh không còn 400 'Column SWRoleID is null'
  48a8332d 2026-10-16 fix: ký tablet bỏ dấu nháy bao ngoài lỗi sign-server
  e492dfba 2026-10-16 fix: luồng ký tablet hiển thị lỗi ảnh chữ ký từ sign-server bằng tiếng Việt
  a1853780 2026-10-16 fix: luồng ký tablet không chuyển cardID từ client sang sign-server
  13158a60 / a1371e9a / b48fffca / 5d905f54 2026-10-16 feat: ký bằng chứng thư người ký (Signer, signerLines, SWTDetail)
hub_get 3fff6710 -> M02F30000Commands.cs, HIS.Tests/M02/SignCancelPatientFileTests.cs
hub_get 18214837 -> M02_SignWorkflowTransactionDetail.cs, M02F30000Commands.cs, SignWorkflowDetailNullableRoleTests.cs
hub_get a1853780 / 48a8332d -> HIS.Server/Service/M02/TabletSigner.cs, TabletSignerTests.cs
hub_get spec :53 -> bảng 10 điều kiện lỗi: SignType != 2, SignerType, thiếu chữ ký tay, chưa có người thân,
   thiếu giấy tờ, SSM SIGNER_NOT_REGISTERED / CERT_INVALID / BLOCKED / DOC_INVALID / AMBIGUOUS,
   sign-server SS400_INVALID_SIGN_IMAGE
hub_get spec :150 -> rủi ro: chỉ 1 người đại diện; trùng số giấy tờ giữa hai loại -> SIGNER_AMBIGUOUS
hub_search TabletSigner -> M02F30000Commands.SignFileHandler.Handle  M02F30000Commands.cs:850-1218
```

Câu trả lời:

> **Kết luận** (hub không có mô tả bug cụ thể, nên đây là những chỗ **có thể** gây lỗi, xếp theo mức gần đây)
> 1. **Huỷ ký ở bước người bệnh**: ngày 24/10 có bản sửa để huỷ ký tablet chỉ ghi nhận ở bước người bệnh, không đụng bước bác sĩ. Nếu bug liên quan tới huỷ ký, cần kiểm tra bản đang chạy đã có bản sửa này chưa.
> 2. **Chứng từ của người bệnh bị lỗi 400 "Column SWRoleID is null"**: cũng sửa ngày 24/10 (theo tiêu đề commit: cho cột SWRoleID được để trống).
> 3. **Lỗi giữa HIS và sign-server**: các bản sửa ngày 16/10 gồm luồng ký tablet không chuyển `cardID` từ phía client sang sign-server, hiển thị lỗi ảnh chữ ký từ sign-server bằng tiếng Việt, và bỏ dấu nháy bao ngoài lỗi sign-server.
> 4. **Các lỗi nghiệp vụ đã thiết kế sẵn**, khi người ký chưa đủ điều kiện: hồ sơ thiếu giấy tờ tuỳ thân hoặc thông tin người thân, người ký chưa đăng ký hoặc đã hết hạn chứng thư số, chữ ký số đang bị khoá, giấy tờ không hợp lệ, không xác định được chứng thư (trùng số giấy tờ giữa hai loại), ảnh chữ ký không hợp lệ.
> 5. Rủi ro đã được chấp nhận: mỗi lượt khám chỉ có một người đại diện, nên người thân khác người đại diện không ký được qua tablet.
>
> Index từ commit `3fff6710` (2026-10-24), nhánh `fix/PROJ-2498-swroleid-null`.
>
> **Nguồn**
> - Commit `3fff6710`, `18214837` (2026-10-24), `a1853780`, `e492dfba`, `48a8332d` (2026-10-16): hub_timeline feature M02F30000, submission #1
> - `docs/superpowers/specs/2026-10-14-ky-tablet-signer-info-design.md` dòng 53 (bảng lỗi) và dòng 150 (rủi ro), #1 commit `3fff6710`
> - `HIS.Server/Features/Command/M02/M02F30000Commands.cs:850-1218` (xử lý ký file), `HIS.Server/Service/M02/TabletSigner.cs`
>
> **Gợi ý task cho dev**
> 1. Lấy thông báo lỗi chính xác mà người dùng thấy, rồi đối chiếu với bảng lỗi ở dòng 53 của đặc tả để biết lỗi do dữ liệu hồ sơ hay do code.
> 2. Kiểm tra môi trường đang lỗi đã có hai commit sửa ngày 24/10 (`3fff6710`, `18214837`) chưa. Hub thấy hai commit này trong lịch sử của nhánh `fix/PROJ-2498-swroleid-null`, nhưng không biết chúng đã được merge vào `stable/main` hay chưa.
> 3. Nếu lỗi là "không xác định được chứng thư", xem log trả về từ SSM/sign-server (trường hợp trùng số giấy tờ).

### Câu 3. "Sửa M02F00720Service ảnh hưởng gì?"

Lệnh gọi: `hub_features {query:"M02F00720"}` → `hub_search {query:"M02F00720Service"}` → `hub_symbol {name:"M02F00720Service"}` → `hub_impact {target:"M02F00720Service"}` → `hub_symbol {name:"M02F00720Commands"}` → `hub_impact {target:"M02F00720Commands"}` → `hub_search {query:"M02F00720Commands", kinds:[symbol], limit:40}` → `hub_get {source:{submission_id:3, file:"02-function-and-code-reference-catalog.md", line:9, kind:"doc"}}` (chạy bổ sung ở vòng sửa 1, cùng dữ liệu, cùng cầu nối)

Kết quả thô (rút gọn):
```
hub_features M02F00720 -> counts {endpoints:17, handlers:27, entities:13, docs:7}
hub_get #3 dòng 9 -> M02F00700 "Quá trình điều trị tổng thể"; M02F00710 "Chỉ định Cận Lâm Sàng (CLS, XN, CĐHA)";
   M02F00720 "Chỉ định thuốc, dịch truyền, y lệnh" (service ghi là `IM02F00720Service`);
   M02F30000 "Hệ thống ký số điện tử (Bác sĩ, Y tá, Trưởng khoa)"
hub_symbol  M02F00720Service -> {"items":[],"reason":"symbol_not_found"}
hub_impact  M02F00720Service -> {"items":[],"reason":"symbol_not_found"}
hub_search  M02F00720Service -> chỉ thấy chuỗi ví dụ trong HIS.MCP/Tools/*.cs (không phải class)
hub_symbol  M02F00720Commands -> class, HIS.Server/Features/Command/M02/M02F00720Commands.cs:26-2530
hub_impact  M02F00720Commands -> resolution: "by-name"
  depth 1: features [M02F00720, M02F00700, M02F30000, M02F00710]; 17 endpoint api/M02F00720/*:
     GetListUnitofMeasure, GetListMedUsage, GetListInventory, GetListPrescription, GetPrescriptionInfo,
     GetInheritancePrescription, GetHistoryPrescriptionDetail, AddPrescription, DeletePrescription,
     CheckDuplicateMedication, SignPrescription, SignDischargePrescription, SignSurgeryPrescription,
     SignMedicalSupplies, PreviewSignMedicalSupplies, SignCancelDischargePrescription, SignCancelSurgeryPrescription
     callers ngoài M02F00720: DataTypeController.GetListMedUsage (IAM/DataTypeController.cs:130),
     M02F00700Service.CUCommandTreatmentProcess (:93), .RTreatmentProcessByID (:1382),
     .PreviewTreatmentProcess (:2366), .SignTreatmentProcess (:2620),
     M02F30000Commands.UpdateStatusTableHandler.HandleTreatmentProcessAsync (:2241), .RunPostSignFormsAsync (:2480),
     M02F00710Commands.UpdateCommandTreatmentProcess (:27)
  depth 2: features [M02F00700, M02F30000]; endpoint GET api/M02F00700/PreviewTreatmentProcess (M02F00700Controller.cs:304)
     HL7Service.SyncTreatmentProcess (Util/HL7Service.cs:380), M02F30000Commands.UpdateStatusTableHandler.Handle (:2025)
  depth 3: M02F00700Commands.PreviewTreatmentProcess, M02F30000Commands.UpdateStatusTable
```

Câu trả lời:

> **Kết luận**
> Hub **không có** class tên `M02F00720Service`. Phần xử lý của màn chỉ định thuốc (M02F00720) nằm ở nhóm lệnh xử lý `M02F00720Commands`. Tài liệu danh mục có nhắc `IM02F00720Service`, nhưng code hiện tại không có. Nếu ý là "sửa phần xử lý chỉ định thuốc", phân tích ảnh hưởng (ghép theo tên, nên chỉ là **có thể**) như sau:
> - **Có thể ảnh hưởng trực tiếp**: cả 17 endpoint (API) của màn chỉ định thuốc, gồm: tra cứu thuốc, đơn vị, cách dùng; xem danh sách, thông tin, lịch sử và kế thừa đơn; thêm và xoá đơn; kiểm tra trùng thuốc; ký đơn thường, đơn ra viện, đơn phẫu thuật và vật tư (kèm xem trước vật tư); huỷ ký đơn ra viện và đơn phẫu thuật. Ngoài ra còn một API lấy danh sách cách dùng thuốc nằm ở thư mục IAM của code.
> - **Có thể ảnh hưởng gián tiếp**: M02F00700 "Quá trình điều trị tổng thể" (các xử lý thêm/sửa, đọc, xem trước và ký, theo tên hàm trong nguồn), M02F00710 "Chỉ định Cận Lâm Sàng", M02F30000 "Hệ thống ký số điện tử" (cập nhật trạng thái và biểu mẫu sau ký, theo tên hàm), và đồng bộ HL7.
>
> Index từ commit `3fff6710`.
>
> **Nguồn**
> - `hub_symbol` / `hub_impact` "M02F00720Service": `symbol_not_found`
> - Tên chức năng và `IM02F00720Service`: submission #3 `02-function-and-code-reference-catalog.md` dòng 9
> - `HIS.Server/Features/Command/M02/M02F00720Commands.cs:26-2530`; `HIS.API/Controllers/M02/M02F00720Controller.cs` (17 endpoint, dòng 35-378); `HIS.API/Controllers/IAM/DataTypeController.cs:130`
> - `HIS.Server/Service/M02/M02F00700Service.cs:93, 1382, 2366, 2620`; `HIS.Server/Features/Command/M02/M02F30000Commands.cs:2025, 2241, 2480`; `HIS.Server/Features/Command/M02/M02F00710Commands.cs:27`; `HIS.Server/Service/Util/HL7Service.cs:380`; `HIS.API/Controllers/M02/M02F00700Controller.cs:304` (#1, commit `3fff6710`, resolution by-name)
>
> **Gợi ý task cho dev**
> 1. Xác nhận thay đổi nằm ở handler nào trong `M02F00720Commands`, rồi chạy `hub_impact` cho đúng handler đó để thu hẹp phạm vi.
> 2. Kiểm thử hồi quy: quá trình điều trị (M02F00700: lưu, xem trước, ký), ký số (M02F30000), chỉ định CLS (M02F00710), đồng bộ HL7.
> 3. Cập nhật danh mục chức năng: bỏ `IM02F00720Service`, ghi đúng là `M02F00720Commands`.

### Câu 4. "dev1 đang làm tới đâu?"

Lệnh gọi: `hub_projects {}` → `hub_timeline {project:"his-server", author:"dev1"}` → `hub_search {query:"dev1", kinds:[note,commit]}`

Kết quả thô (lúc hỏi, trước bước 6):
```
hub_timeline author dev1 -> submissions:
  #1 code-index, branch fix/PROJ-2498-swroleid-null, commit 3fff6710, 2026-10-27T17:40:26Z
     summary: "fix(M02F30000): huỷ ký tablet ghi nhận ở bước người bệnh, không đụng bước bác sĩ
               Mã chức năng: M02F30000"
  commits: []
hub_search "dev1" (note, commit) -> {"items":[],"reason":"no_match"}
```

Câu trả lời:

> **Kết luận**
> - dev1 đã nộp **một** lần index code, lúc 2026-10-27 17:40 (UTC), trên nhánh `fix/PROJ-2498-swroleid-null`, commit `3fff6710`. Tóm tắt của lần nộp: "huỷ ký tablet ghi nhận ở bước người bệnh, không đụng bước bác sĩ", mã chức năng M02F30000.
> - Hub **chưa có ghi chú cuối phiên** nào của dev1, cũng không có commit nào mang tên tác giả dev1, nên hub chưa có thông tin về việc dev1 đã làm xong hay còn dở phần nào.
>
> **Nguồn**: `hub_timeline` submission #1 (`summary.md` dòng 1, commit `3fff6710`); `hub_search "dev1"`: không có kết quả.
>
> **Gợi ý task cho dev**: nhờ dev1 nộp ghi chú cuối phiên (`session-note`) để BA thấy được tiến độ bằng lời.

Sau bước 6, cùng câu hỏi trả thêm submission #4 (commit `2cff01a7`, "chore(M02F00720): test ctxhub hook", Mã chức năng M02F00720) và commit `2cff01a7` tác giả `dev1` (do bản clone đặt `user.name dev1`).

### Câu 5. "Dự án có những gì?"

Lệnh gọi: `hub_projects {}` → `hub_features {project:"his-server"}` → `hub_search {query:"Phân Hệ", kinds:[doc], limit:15}` → `hub_timeline {project:"his-server", since:"2026-10-20"}` → `hub_get {source:{submission_id:3, file:"02-function-and-code-reference-catalog.md", line:9, kind:"doc"}}` (chạy bổ sung ở vòng sửa 1, cùng dữ liệu, cùng cầu nối)

Kết quả thô (rút gọn):
```
hub_projects -> his-server "HIS Server": repo his-server, branch fix/PROJ-2498-swroleid-null,
   commit 3fff6710, submission #1, submitter dev1, warnings 23
hub_features -> 79 mã, theo module (số tính năng / endpoint / handler / entity / tài liệu):
   M02 23/228/121/206/91  IAM 23/139/0/34/22  SAM 11/38/0/10/96  M03 8/45/9/26/26  M06 5/46/0/15/4
   DWH 3/4/2/5/1  WFM 2/12/0/3/1  C01 2/0/0/0/0  M07 1/5/0/4/1  T01 1/0/0/0/0
hub_search "Phân Hệ" (doc #3) -> 1. M02 Khám Bệnh & Điều Trị Lâm Sàng (dòng 9);
   2. M03 Bệnh Án Điện Tử (EMR) & Biểu Mẫu Động (dòng 37); 3. IAM Danh Mục Dùng Chung, Thuốc, Vật Tư & Thư Viện Cá Nhân (dòng 52);
   4. SAM Quản Trị Hệ Thống, Tài Khoản & Phân Quyền (dòng 81); 5. Dược M06, Cận Lâm Sàng M07, Điều Phối WFM & Tích Hợp DW (dòng 98)
hub_timeline since 2026-10-20 -> submissions #3 document (linh, catalog), #2 document (linh,
   M02F40010-LaborChart-Integration.md, "Nguồn: FRD [FRD] Biểu đồ chuyển dạ"), #1 code-index (dev1);
   commits 3fff6710 + 18214837 (24/10, fix M02F30000 ký tablet / SWRoleID), 1635b111 (24/10, merge PROJ-2590),
   fc99a4c6 (23/10, fix M02 SignFileModal), 2f15b91d (21/10, fix M02 chặn ký khi huỷ, chứng thư tablet)
hub_get #3 dòng 9 -> M02F00000 Tiếp nhận Nội trú / Vào khoa; M02F00700 Quá trình điều trị tổng thể;
   M02F00710 Chỉ định Cận Lâm Sàng; M02F00720 Chỉ định thuốc, dịch truyền, y lệnh;
   M02F30000 Hệ thống ký số điện tử; M02F40010 Biểu đồ chuyển dạ (Sản khoa); ... (19 dòng M02)
```

Câu trả lời:

> **Kết luận**
> Hub có một dự án là **HIS Server** (`his-server`). Mã nguồn đã được index tới commit `3fff6710` (24/10/2026), gồm 79 mã chức năng thuộc 10 phân hệ:
> - **M02 Khám bệnh & điều trị lâm sàng**: lớn nhất, 23 chức năng, 228 endpoint (API). Theo danh mục chức năng, gồm: tiếp nhận nội trú, quá trình điều trị tổng thể, chỉ định cận lâm sàng, chỉ định thuốc, hệ thống ký số điện tử, biểu đồ chuyển dạ…
> - **IAM Danh mục dùng chung, thuốc, vật tư, thư viện cá nhân**: 23 chức năng.
> - **SAM Quản trị hệ thống, tài khoản, phân quyền**: 11 chức năng.
> - **M03 Bệnh án điện tử & biểu mẫu động**: 8 chức năng.
> - **M06 Dược, M07 Cận lâm sàng, WFM Điều phối** (tài liệu gộp chung với "Tích hợp DW"): lần lượt 5, 1, 2 chức năng; mã **DWH** có 3 chức năng. C01 và T01 có mã nhưng chưa có endpoint nào.
>
> Tài liệu: linh đã nộp đặc tả biểu đồ chuyển dạ M02F40010 (#2) và danh mục chức năng (#3). Trong các commit từ 21/10 tới 24/10, ba trên năm commit nói rõ về ký (`3fff6710` huỷ ký tablet, `fc99a4c6` SignFileModal, `2f15b91d` chặn ký khi huỷ và chứng thư tablet); hai commit ngày 24/10 gắn mã M02F30000.
>
> **Nguồn**: `hub_projects` (submission #1, commit `3fff6710`); `hub_features` (79 mục, mỗi mục có file controller/command); tài liệu #3 `02-function-and-code-reference-catalog.md` dòng 9, 37, 52, 81, 98; `hub_timeline since 2026-10-20` (submissions #2, #3; commit `3fff6710`, `18214837`, `fc99a4c6`, `2f15b91d`).
>
> **Gợi ý task cho dev**: bổ sung tên nghiệp vụ cho mã chức năng (hiện chỉ 6/79 mã có tên trong `hub_features`).

## d. Cài thật vào his-server

Dành cho Hai. Chạy **một lệnh** trong checkout thật, từ checkout chính của context_hub (không chạy từ worktree tạm, vì hook ghi đường dẫn tuyệt đối tới binary `ctxhub`):

```bash
cd /Users/nguyenhoanghai1502/MedViet/Backend/his-server
ctxhub index setup --project his-server --server http://<máy hub>:<port> --token <token>
```

Lệnh này thay đổi:
- **`ctxhub.json`** ở gốc repo: tạo mới, với `project: his-server`, `repo: his-server`, `conventions: his-server`, `default_branch: stable/main` (lấy từ `origin/HEAD`), `server_url`. File này **không** được thêm vào exclude, nên `git status` sẽ thấy nó là file chưa track. Hãy commit để cả team dùng chung, hoặc tự thêm vào `.git/info/exclude`.
- **`.git/hooks/post-commit`**: tạo mới (hiện his-server chưa có hook nào). Hook chạy nền `run` rồi `submit`, ghi log vào `.git/ctxhub.log`. Nếu đã có hook, lệnh không ghi đè mà chỉ in dòng cần thêm.
- **`.git/info/exclude`**: thêm dòng `.ctxhub/` (chỗ bản cũ để `index.json.gz` và cache; giờ nằm ở `~/.ctxhub/projects/<hash>/`).
- **`~/.config/ctxhub/token`**: lưu token, quyền 0600, không ghi vào repo.

Sau đó chạy `run --full` và `submit` một lần, như bước 3. Khi tạo project trên server thật, nên đặt `--default-branch stable/main` cho khớp với his-server.

## d1. Một lần khi chuyển từ bản Bun (0.6) sang 1.0.0: hook git đã cài

Hook `post-commit`, `post-merge`, `post-rewrite` do bản Bun cài gọi `bun <checkout>/engine/cli.ts`, file này đã gỡ nên repo ngừng tự index. Chạy một lần cho mỗi repo đã ghi danh: `ctxhub index enroll --project <slug> --all <thư-mục-chứa-các-repo> --git-hooks` (hoặc `ctxhub index setup --repo <repo>` cho từng repo). Chỉ hook đúng nguyên văn mẫu của bản Bun (9 dòng: ba dòng đầu và hai dòng cuối giống hệt, bốn dòng `BUN=`, `CLI=`, `REPO=`, `LOG=` mỗi dòng một giá trị trong nháy đơn) được viết lại bằng bản Rust (`ctxhub index run` rồi `submit`, log ở `.git/ctxhub.log`). Hook của người dùng, hoặc hook Bun có thêm hay sửa dù một dòng, được giữ nguyên. Hook chạy `$HOME/.local/bin/ctxhub` nếu file đó có và chạy được (chạy `ctxhub install plugin` trước để đặt binary ở đó), không thì binary đang chạy lệnh. `enroll` không có `--git-hooks` không đụng vào `.git`.

## d2. Hub trên máy mình: ghi danh, sao lưu, khôi phục

Thay cho `setup` từng repo (mục d) khi hub chạy ngay trên máy. Quy ước: `<ctxhub>` là checkout context_hub, `<repos>` là thư mục chứa nhiều repo, `<file>` là file sao lưu `.tar.gz`. Thử thì đặt `CTXHUB_CONFIG_DIR`, `CTXHUB_DATA` vào thư mục tạm để không đụng `~/.config/ctxhub`.

```bash
# 1. Cài lần đầu
(cd <ctxhub>/hub && cargo build --release)   # rồi đặt hub/target/release vào PATH
ctxhub admin init --owner hai --port 7777     # db + admin + config.json + token (0600, không in ra màn hình)
#   cũng cho phép sẵn 5 tool (hub_find_output, hub_resume, hub_stats, hub_doctor, hub_index; hub_exec, hub_batch, hub_fetch, hub_purge vẫn hỏi xác nhận như ctx_execute của context-mode) trong ~/.claude/settings.json (CLAUDE_SETTINGS_PATH ghi đè, rồi tới $CLAUDE_CONFIG_DIR/settings.json; bản cũ: settings.json.bak-ctxhub; chạy lại thì chỉ cập nhật quyền)
HOST=127.0.0.1 PORT=7777 ctxhub serve        # terminal khác, để chạy
#   hub_fetch từ chối địa chỉ nội bộ. Muốn tải trang nội bộ: thêm "fetch_allow": ["gitlab.medviet.local"] vào ~/.config/ctxhub/config.json
#   (tên host trần: không scheme, không cổng; mục có cổng hay scheme bị bỏ). Host đã cho phép thì được phép trên MỌI cổng;
#   cho phép một IP như 127.0.0.1 là mở loopback. init/restore giữ nguyên mảng fetch_allow đang có.
#   Script hub_exec (javascript/typescript) có sẵn `hub`: await hub.find(q) / hub.symbol(tên) / hub.impact(tên) (chỉ đọc hub),
#   hub.search(q), hub.read(path), await hub.fetch(url); await hub.save(tên, giá trị) / hub.load(tên) / hub.list() giữ kết quả
#   có tên (JSON <= 1 MB mỗi giá trị, 7 ngày, trên máy mình) và hub_resume liệt kê chúng ở mục "Đã lưu". Script không ghi lên hub.
ctxhub index enroll --project his --all <repos> --git-hooks
#   -> một dòng mỗi repo; mã thoát 1 nếu có repo lỗi (chưa có commit, không phải repo git)
#   repo không có remote được ghi danh theo đường dẫn tuyệt đối (tên mặc định là tên thư mục, đổi bằng --name)
ctxhub index enroll --project his --repo <đường dẫn mới> --name <tên cũ> --move   # sau khi dời thư mục, thêm/bỏ remote hay đổi remote: gắn trí nhớ cũ vào định danh hiện tại
ctxhub admin repo list

# 2. Sao lưu, server vẫn chạy
ctxhub admin backup <file>                    # quyền 0600; không đặt trong CTXHUB_DATA

# 3. Máy mới: cài plugin, khôi phục, clone repo
git clone <context_hub> && cd context_hub/hub && cargo build --release   # đặt hub/target/release vào PATH
ctxhub admin restore <file>                   # CTXHUB_DATA trống; in đường dẫn file token mới
git clone <repo>                                  # plugin nhận ra repo qua origin đã ghi danh trong hub
# Repo không có remote nhận diện bằng đường dẫn, chỉ đúng trên một máy và một vị trí: sau khi khôi phục
# trên máy mới, chạy enroll --repo <đường dẫn mới> --name <tên cũ> --move cho từng repo loại này.
```

File sao lưu chứa `hub.sqlite` (bản `VACUUM INTO`, nhất quán dù server đang ghi) và `submissions/`. **Không nằm trong file**: token (hub chỉ lưu hash, `restore` cấp token mới và token cũ hết hiệu lực), `~/.ctxhub/projects/` (index, cache, `repo.json` tạo lại khi dùng; nhật ký phiên thì không), hook git (cài lại bằng `enroll --git-hooks`), `config.json` (do `restore` ghi lại) và chính các checkout. `restore` từ chối thư mục dữ liệu không trống và không ghi gì; file sao lưu hỏng hoặc bị cắt cũng không để lại gì.

## e. Giới hạn và điểm bất thường đã thấy

1. **Chỉ 6/79 mã chức năng có tên**, đều ở SAM (`SAMF00010`…`SAMF00070`), và tên là tên hàm (`GetListFunction`, `GetListRole`…), không phải tên nghiệp vụ. Tên nghiệp vụ chỉ có trong tài liệu danh mục (#3), nhưng `hub_features query:"chỉ định thuốc"` vẫn trả `no_match`, vì tài liệu nộp lên không bổ sung tên cho tính năng. BA phải đi vòng qua `hub_search`.
2. **`hub_get` trên nguồn của class/enum chỉ trả dòng khai báo.** Ví dụ `M02F01000Service.cs` dòng 19-95 chỉ trả `"public class M02F01000Service : IM02F01000Service"`, `M02F01000Service.cs` dòng 82-87 chỉ trả `"public enum M02F01000STATUS"`. Nguồn của method thì trả đủ thân hàm.
3. **Tài liệu bị trùng trong kết quả tìm kiếm.** Đặc tả `M02F40010-LaborChart-Integration.md` đã được index cùng code (#1, `docs/specs/...`) lại được nộp qua `hub_submit_document` (#2), nên mỗi đoạn xuất hiện hai lần trong `hub_search`.
4. **Migration và entity bị gắn rộng.** `hub_feature M02F00720` có 41 migration, gồm nhiều `Migrations/archived/*_BackendConfig.sql` và `Deploy/Task/refactor/script2.sql`. Entity của nó có cả các enum không liên quan như `ParaClinStatus`, `SWTStatus` của M06. `hub_feature M02F01000` có migration `Deploy/Task/refactor/script2.sql` với 371 câu lệnh, phần lớn về DWH.
5. **Một file không parse được**: `HIS.Server/Service/M06/M06F00220Service.cs` (3 543 dòng). Symbol của file này không có trong hub.
6. **22 dòng bị che secret** (`password_assign`) trong 8 file (`AuthController`, `UseController`, `M02F00700Service`, `AuthService`, `PasswordHasher`, `SAMF00001Service`, `SAMF00060Service`, `UtilService`). Chưa kiểm từng dòng xem có báo nhầm không.
7. **Tìm kiếm tiếng Việt không dấu bị nhiễu.** Ví dụ "tương tác thuốc" trả về tên test như `..._tuong_minh`, `..._thao_tac` trước các tài liệu liên quan.
8. **Nhánh mặc định.** Project được tạo với `main` theo kế hoạch, nhưng his-server dùng `stable/main`, còn index nộp từ nhánh `fix/PROJ-2498-swroleid-null`. Hub tự đọc nhánh nộp gần nhất nên vẫn trả lời được, nhưng mọi nguồn đều mang nhánh fix. Lúc chưa sửa `origin/HEAD`, bản clone cho ra `default_branch` là nhánh fix.
9. **Tài liệu danh mục (wiki) không khớp code** ở hai chỗ: `M02_DrugInteractionAlert` và `IM02F00720Service` không có trong code. Tài liệu này còn chứa link `file:///Users/nguyenhoanghai1502/...` (đường dẫn máy cá nhân), và link này đã vào hub.
10. **Nguồn kiểu commit**: `source.commit` là commit của index (HEAD), còn mã commit thật nằm ở `source.file`. `hub_get` vẫn đọc đúng, nhưng dễ trích nhầm commit khi dẫn nguồn.
11. **Nguồn của endpoint** bắt đầu từ dòng attribute (ví dụ `M02F00720Controller.cs:97` là `[Produces(...)]`), không phải dòng khai báo hàm.

Đối chiếu với bản clone, những kết quả sau là đúng: không có file `M02F00720Service.cs` (chỉ có `M02F00720Commands`); không có `DrugInteraction` trong file `.cs` nào; route `PreviewTreatmentProcess` đúng là của hàm `PreviewSignClinicalRequest` (`M02F00700Controller.cs:308-309`); `CUDrugUtilizationAnalysis` ở dòng 34.

## f. Codex

**Đo với provider model giả cục bộ** (`scripts/hook-probe/codex/fake-provider.ts`), Codex CLI 0.169.0, `codex exec` (không phải TUI), ngày 2026-11-17. Không đăng nhập, không dùng `~/.codex`, `~/.config/ctxhub`, `~/.ctxhub` thật. Mọi lệnh `codex` chạy trong `sandbox-exec -f scripts/hook-probe/codex/no-external-network.sb` (chặn mọi kết nối ra ngoài trừ loopback); nhật ký provider giả chỉ có `POST /v1/responses`. `<E>` là thư mục tạm, `<ctxhub>` là checkout này, `<SB>` là file sandbox trên.

```bash
# hub tạm trên cổng trống (không phải 7777), repo git tạm ghi danh theo đường dẫn
export CTXHUB_CONFIG_DIR=<E>/cfg CTXHUB_DATA=<E>/data
ctxhub admin init --owner <tên> --port 47391
HOST=127.0.0.1 PORT=47391 ctxhub serve &               # chạy nền tới cuối
ctxhub index enroll --project demo --repo <E>/repo     # -> demo/repo (mới, generic)
# một ghi chú như Claude Code nộp: POST /api/note với agent "claude-code", doing "CLAUDE-E2E-NOTE: ..." -> 200

# provider giả + CODEX_HOME tạm (config.toml: model_provider = "fake", approval_policy = "never")
CODEX_HOME=<E>/ch bun scripts/hook-probe/codex/fake-provider.ts <E>/fp scripts/hook-probe/codex/scenarios/e2e-note.json &
CODEX_HOME=<E>/ch sandbox-exec -f <SB> ctxhub install codex install    # hai lần
#   -> Đã cài Context Hub cho Codex vào <E>/ch: 6 hook (6 đã tin cậy), MCP "ctxhub", skill "ctxhub".
#   lần hai: config.toml và hooks.json giống từng byte lần một

# phiên A (kịch bản e2e-note.json: apply_patch sửa notes.txt, dừng, viết file ghi chú qua shell, dừng)
cd <E>/repo && CODEX_HOME=<E>/ch sandbox-exec -f <SB> codex exec --json "sửa notes.txt" < /dev/null
# phiên B (e2e-auto.json: tool MCP hub_state, apply_patch <<EOF qua shell, apply_patch hai file, dừng, không viết ghi chú)
cd <E>/repo && CODEX_HOME=<E>/ch sandbox-exec -f <SB> codex exec --json "tiếp tục" < /dev/null

# phiên Claude Code sau đó, cùng hub tạm
echo '{"session_id":"claude-after-codex","cwd":"<E>/repo","hook_event_name":"SessionStart","source":"startup"}' \
  | ctxhub hook --agent claude-code
CODEX_HOME=<E>/ch sandbox-exec -f <SB> ctxhub install codex uninstall
```

Kết quả (đọc từ body request mà Codex gửi provider giả, nhật ký phiên trong `<E>/repo/.ctxhub/sessions/` và bảng `work_notes` của hub tạm):

| kiểm | kết quả |
|---|---|
| khối trạng thái đầu phiên có ghi chú `agent: "claude-code"` | có: request 1 của phiên A, mục 6 của `input` (vai `developer`) là khối `# Context Hub: demo/repo nhánh main` chứa `CLAUDE-E2E-NOTE`; mục 8 (`developer`) là recall theo prompt, nêu lại ghi chú đó. Skill `ctxhub` có trong danh sách skill ở mục 2 (`<skills_instructions>`, vai `developer`) của request 1 cả hai phiên |
| `apply_patch` vào nhật ký | phiên A: `edited: ["notes.txt"]`; phiên B: `["heredoc.txt","notes.txt","sub/new.txt"]` (`heredoc.txt` đến từ `PreToolUse` của `apply_patch <<'EOF'` qua shell, hai file kia từ một sự kiện `PostToolUse` có hai đường dẫn). Đo trước bản sửa sau review: từ commit `fix(codex): a shell patch heredoc is a touch...`, `apply_patch` qua shell chỉ được ghi là đã chạm file (không vào `edited`, vì hook thấy lệnh trước khi chạy và lệnh có thể bị từ chối); file mà lệnh thật sự tạo/sửa vào ghi chú qua so sánh file thay đổi của git (chỉ repo git). Lần chạy này không được đo lại |
| gợi ý theo file khi sửa | phiên A request 2 có `# Context Hub: notes.txt` (file có ghi chú cũ). Một patch chạm nhiều file: quá 2.048 byte ngữ cảnh thì file còn lại không có gợi ý lần đó, chỉ có khi được chạm lại (theo test, không đo trong lần chạy này) |
| hỏi ghi chú khi dừng | request 3 (phiên A) có `<hook_prompt hook_run_id="stop:5:<E>/ch/hooks.json">Phiên này có việc chưa ghi chú (1 file, 0 commit)...`; phiên B: `(3 file, 0 commit)` |
| ghi chú nộp qua Codex mang `agent: "codex"` | `work_notes`: phiên A `auto=0, agent=codex, doing="CODEX-E2E-NOTE: ..."` (file ghi chú nộp ở lần dừng thứ hai); phiên B `auto=1, agent=codex, files=[heredoc.txt, notes.txt, sub/new.txt]` (ghi chú tự động cuối phiên: tiến trình tách rời vẫn chạy xong sau khi `codex exec` thoát) |
| ghi chú của Codex hiện ở phiên Claude Code | `hookEventName: "SessionStart"`, khối có `Đang làm dở: CODEX-E2E-NOTE: sửa notes.txt qua apply_patch` và dòng của Claude Code; khối đầu phiên B (Codex) cũng có ghi chú của phiên A |
| tool MCP qua cầu nối | phiên B gọi `mcp__ctxhub__hub_state({project:"demo",repo:"repo"})`, trả trạng thái `demo/repo` với commit index đúng HEAD của repo tạm: cầu nối đọc hub tạm nhờ `env_vars = ["CTXHUB_CONFIG_DIR"]` |
| gỡ cài | `config.toml` trở về đúng nội dung trước khi cài; `hooks.json` và skill `ctxhub` bị xoá (thư mục tạm không có `hooks.json` trước đó) |
| giữ cấu hình người dùng (thư mục tạm khác, `codex app-server` thật) | có sẵn `[mcp_servers.mine]`, một hook `Stop` của người dùng và grant tin cậy của nó: cài hai lần (giống từng byte), gỡ, `config.toml` và `hooks.json` giống từng byte bản gốc (`hooks.json` được ghi lại dạng JSON thụt 2 dấu cách; bản gốc thử đã ở dạng đó, file viết tay kiểu khác sẽ đổi định dạng nhưng không đổi nội dung) |
| hook người dùng thêm sau hook của gói (thư mục tạm khác, `codex app-server` thật) | `Stop` của người dùng ở `stop:1:0`, đã tin cậy; cài lại: vẫn `stop:1:0 trusted` (nhóm của gói được thay tại chỗ); gỡ: hook dời lên `stop:0:0` và vẫn `trusted` (grant được chuyển theo khoá mới) |
| lệnh cài có khởi động server MCP nào không | không: `config/read` và `hooks/list` với một mục MCP ghi file đánh dấu khi chạy, file không xuất hiện (chỉ `mcpServerStatus/list` khởi động server MCP) |

Sandbox của Codex và hook:
- `sandbox_mode` mặc định của `codex exec` (chỉ đọc): hook đầu phiên vẫn gọi được hub trên 127.0.0.1, ghi được nhật ký trong `<repo>/.ctxhub/sessions/` và danh sách phiên trong `<CTXHUB_CONFIG_DIR>/sessions/` (ngoài workspace). Hook không bị sandbox của tool giới hạn; chính `apply_patch` thì bị từ chối ("writing is blocked by read-only sandbox").
- `workspace-write`: không đo được ở đây, vì sandbox của Codex lồng trong `sandbox-exec` ngoài làm mọi lệnh ghi file thất bại. Phiên A và B chạy với `sandbox_mode = "danger-full-access"` như các phép đo của Task 25, bên trong sandbox mạng ngoài.
- Môi trường: hook nhận nguyên biến môi trường của `codex` (`CTXHUB_CONFIG_DIR` tới được hook). Server MCP thì không: Codex lọc biến môi trường, chỉ chuyển biến có tên trong `env_vars` của mục MCP (đã thử: không có `env_vars` thì biến không tới server).

Không có gì rời khỏi máy: mọi request model đi tới provider giả trên 127.0.0.1, mọi lệnh `codex` nằm trong sandbox chặn mạng ngoài, hub là hub tạm.

## g. Antigravity

### Cài và gỡ (dành cho chủ máy)

```bash
ctxhub install antigravity install      # dựng plugin vào thư mục tạm, agy plugin validate --strict, agy plugin install; thư mục tạm bị xoá
ctxhub install antigravity uninstall    # agy plugin uninstall ctxhub
agy plugin list                         # ctxhub (enabled, <version>)
```

Chạy lại lệnh `install` thì cài đè (nâng cấp). Cần hub đã chạy hoặc cấu hình hub ở `~/.config/ctxhub` (`ctxhub admin init`); không đặt biến môi trường nào và không sửa tay cấu hình của `agy`. Gói chép sẵn binary `ctxhub` và `plugin/templates` vào plugin (vì `agy plugin install` chép thư mục), nên đổi binary hay mẫu thì phải cài lại. Chế độ `ctxhub install antigravity build <thư mục tuyệt đối>` chỉ dựng thư mục plugin, không chạy `agy`; test chỉ dùng chế độ này. Lệnh `install` và `uninstall` chưa được chạy trong task này (xem "chưa kiểm" bên dưới): các bước tương đương đã chạy bằng tay trong sandbox.

### Tự động và dặn bằng hướng dẫn

| phần | trong Antigravity |
|---|---|
| khối trạng thái đầu phiên | tự động (`SessionStart`), chỉ ở hội thoại mới |
| tra cứu theo prompt | tự động (`PreInvocation` có `invocationNum` 0, tức lần gọi model đầu của mỗi tin nhắn) |
| nhật ký sửa file | tự động cho `edit_file`, `write_file` (lệnh thành công, `Path` tuyệt đối); `read_file` chỉ đánh dấu repo đã chạm |
| nhắc viết ghi chú khi dừng lượt | tự động (`Stop` trả `decision: "continue"`; lần dừng sau lần ép tiếp, `executionNum` > 0, nộp file ghi chú và không chặn nữa) |
| tool MCP của hub | cầu nối `ctxhub bridge` (bản Bun: `plugin/bin/mcp-bridge.ts`), gọi qua `call_mcp_tool` (`ServerName` `ctxhub_context-hub`) |
| gợi ý theo file | **không có**: hook sau tool không đưa được văn bản vào model. Bù bằng `rules/AGENTS.md` và skill `ctxhub` dặn gọi `hub_file` trước khi sửa file |
| ghi chú tự động cuối phiên | **không có**: `agy` không có hook cuối phiên. Bù bằng rules/skill dặn viết ghi chú (file mà hook dừng lượt nêu, hoặc `hub_note` với `agent: "antigravity"`) trước khi kết thúc |

Giới hạn: không có gợi ý theo file và ghi chú tự động cuối phiên (trên); file đổi bằng lệnh shell (`run_command`) không vào nhật ký, chỉ vào ghi chú qua so sánh file thay đổi của git ở repo git; chỉ ba tên tool `read_file`, `edit_file`, `write_file` được nhận (tên khác, như `view_file`, `multi_replace_file_content`, chưa từng thấy nên không xử lý); `SessionStart` không chạy khi tiếp tục hội thoại (`--continue`), khi đó khối trạng thái chỉ có nếu agent tự gọi `hub_state`; mọi hành vi hướng model (agent có theo rules, có gọi `hub_file`, `hub_note` hay không) chỉ kiểm với model giả.

Phiên bản: đo trên `agy` **1.5.10** (macOS). `agy` tự cập nhật, nên bản đang cài có thể đã khác; gói chỉ được kiểm trên 1.5.10. Mỗi lần gọi `agy` (kể cả `--help`, `--version`) tự gửi telemetry tới nhà cung cấp và khởi chạy tiến trình cập nhật nền; hub không thêm gì vào đó và không gửi gì ra ngoài. Chi tiết đo ở `docs/hook-contract.md` (mục "Hợp đồng hook Antigravity CLI").

### Chạy thử end-to-end (2026-11-17)

**Mọi dòng dưới đây là quan sát với model giả cục bộ** (`scripts/hook-probe/antigravity/fake-gemini.ts`, kịch bản `scenarios/hub-e2e.json`), không phải model thật. Mọi lệnh `agy` chạy trong `scripts/hook-probe/antigravity/sbx.sh` (HOME và thư mục cấu hình tạm, chặn mạng ngoài trừ loopback, chặn thư mục cấu hình thật). Hub là hub tạm (`CTXHUB_DATA`, cấu hình trong HOME tạm, cổng 47392), repo git tạm ghi danh bằng `engine/cli.ts enroll`, một ghi chú `claude-code` đã nộp từ trước.

```bash
E=/tmp/agy-e2e; bun scripts/hook-probe/antigravity/make-fixture.ts $E       # thư mục tạm có dấu .agy-probe-root, repo git giả
REAL_HOME=$HOME scripts/hook-probe/antigravity/sbx.sh $E/home bun scripts/hook-probe/antigravity/check-sandbox.ts
scripts/hook-probe/antigravity/sbx.sh $E/home bun scripts/hook-probe/antigravity/check-dns.ts
CTXHUB_CONFIG_DIR=$E/home/.config/ctxhub CTXHUB_DATA=$E/data ctxhub admin init --owner e2e --port 47392
HOST=127.0.0.1 PORT=47392 CTXHUB_DATA=$E/data ctxhub serve &                   # hub tạm
CTXHUB_CONFIG_DIR=$E/home/.config/ctxhub ctxhub index enroll --project demo --repo $E/repo
ctxhub install antigravity build $E/ctxhub                                           # chỉ dựng, không chạy agy
scripts/hook-probe/antigravity/sbx.sh $E/home agy plugin validate $E/ctxhub --strict
scripts/hook-probe/antigravity/sbx.sh $E/home agy plugin install $E/ctxhub
scripts/hook-probe/antigravity/run-scenario.sh $E scripts/hook-probe/antigravity/scenarios/hub-e2e.json "Sửa tiếp ABF12345 trong a.txt" --dangerously-skip-permissions
scripts/hook-probe/antigravity/sbx.sh $E/home agy plugin uninstall ctxhub
```

| mục | quan sát (agy 1.5.10, model giả) |
|---|---|
| sandbox | `check-sandbox.ts`: địa chỉ ngoài bị chặn sau 14 ms (`FailedToOpenSocket`), loopback 200, sáu thư mục thật `EPERM`. `check-dns.ts`: `localhost` phân giải được, `example.com` và `dns.google` thất bại (`ENOTFOUND`) sau vài ms |
| `agy plugin validate --strict` | đạt; một cảnh báo: plugin chưa có logo. In `skills 1 · rules 1 · hooks 1 · mcpServers 1` |
| `agy plugin install` | `skills: 1 installed (ctxhub)`, `rules: 1`, `mcpServers: 1 (context-hub)`, `hooks: 1`; `plugin list`: `ctxhub (enabled, 0.1.0)`; thư mục đã cài có `hooks/`, `core/`, `bin/`, `templates/` |
| khối trạng thái đầu phiên | request model đầu: message vai `user` bọc `<SYSTEM_MESSAGE> … injected by a SessionStart hook` ở vị trí 1, 625 byte (trần 4.096), có dòng `Đang làm dở: CLAUDE-E2E-NOTE: …` của ghi chú `claude-code` |
| tra cứu theo prompt | cùng request: message `PreInvocation` ở vị trí 2, 528 byte (trần 2.048), có ghi chú `CLAUDE-E2E-NOTE`; chỉ chèn một lần (các lần gọi model sau không chèn thêm; văn bản đã chèn nằm trong lịch sử các request sau) |
| MCP qua cầu nối | `call_mcp_tool` với `ServerName: "ctxhub_context-hub"`, `ToolName: "hub_state"` trả dữ liệu thật của hub tạm (có ghi chú `claude-code`). `args: ["./bin/mcp-bridge.ts"]` (đường dẫn tương đối, `command: "bun"`) chạy đúng trong plugin đã cài |
| nhật ký sửa file | sau `read_file`, `edit_file` (a.txt), `run_command` (`echo shell-edit > shell.txt`): nhật ký phiên có `edited: ["a.txt"]`; lệnh shell không được ghi |
| gợi ý theo file | không có (không có gì được in ở `PostToolUse`; không request nào chứa gợi ý) |
| nhắc ghi chú khi dừng | lần `Stop` đầu (`executionNum` 0) chặn bằng `decision: "continue"`; request kế tiếp có message `Stop hook blocked termination: Phiên này có việc chưa ghi chú (2 file, 0 commit)…`, nêu đường dẫn file ghi chú của phiên và mẫu `work-note.md` nằm trong plugin đã cài. 2 file là `a.txt` (nhật ký) và `shell.txt` (so sánh file thay đổi của git) |
| ghi chú nộp | model giả ghi file ghi chú bằng `write_file`; lần `Stop` thứ hai (`executionNum` 1) không chặn nữa và nộp ghi chú: bảng ghi chú của hub tạm có dòng mới `agent: "antigravity"`, `auto: false`, `refs.files: ["a.txt", "shell.txt"]`, `doing: "AGY-E2E-NOTE: đã sửa a.txt"`; ghi chú `claude-code` có từ trước vẫn còn; file ghi chú chờ và hộp thư đi (outbox) trống |
| quyền công cụ khi chạy `-p` | lần chạy đầu không có `--dangerously-skip-permissions` dừng ngay ở lần gọi MCP đầu tiên: `a tool required the "mcp" permission that headless mode cannot prompt for, so it was auto-denied`. Lần chạy đo dùng `--dangerously-skip-permissions` (HOME tạm). Giao diện TUI, nơi `agy` có thể hỏi quyền, chưa chạy |
| `agy plugin uninstall ctxhub` | `Uninstalled plugin "ctxhub"`; `plugin list`: `No plugins installed.` |
| mạng | log của `agy` trong HOME tạm ghi các lần POST telemetry thất bại (`no such host`); không có request nào ngoài loopback |

**Chưa kiểm:** model thật (agent có đọc rules, gọi `hub_file` trước khi sửa, viết ghi chú trước khi kết thúc hay không); giao diện TUI (hộp thoại quyền và tin cậy hook, hỏi quyền cho tool MCP); `--continue` (hook đầu phiên không chạy lại); nhiều lần ép tiếp liên tiếp ở `Stop`; tool sửa file mang tên khác; hai hội thoại song song trong một repo; `ctxhub install antigravity install` và `uninstall` (chế độ gọi `agy`, chỉ dành cho chủ máy), cài đè bản gói đã cài và `PATH` của `bun` khi `agy` mở từ ứng dụng GUI; hub chưa chạy lúc đầu phiên (server local tự bật) trong `agy`; độ trễ hook trong `agy` (hook `PreInvocation` chạy ở mỗi lần gọi model, thoát sớm khi `invocationNum` khác 0); Windows và Linux.
