# 目前工作

## 0.4.0 第一版 GGUF 對話模型商店｜候選版待 Claude 審查與升級同意

- 專案經理經使用者授權，以隔離設定及聊天實測，在共用 `E:\AI-Models` 新增指定的 `Qwen3-0.6B-Q8_0.gguf`。既有五款模型及正式版設定、聊天與備份比對一致。共用模型庫寫入僅限專案經理本次獲授權的驗收。
- Hugging Face 搜尋、暫停、續傳、取消、重開、下載連線中斷、離線、真實副本損毀隔離及從商店直接聊天均實測通過。分片、排隊與空間情境以模擬驗證。[0.4.0 驗收紀錄](docs/testing/0.4.0/README.md)
- 桌面與系統核心獨寫 `src-tauri/src/store/disk.rs`，推理引擎與模型獨寫 `src-tauri/src/store/hub.rs`。UI／UX 負責 `storeFit.ts` 與單元測試，前端程式實作負責 `StorePage` 頂列與接線。規則與文件維護產品規格、`ROADMAP.md`、每日紀錄及封存。專案經理負責其餘整合與驗收，總協調維護 `TODO.md`。
- 由專案經理交付 Claude 獨立審查並向使用者確認升級。候選版原地升級未測，待使用者明確同意後由專案經理執行。[0.4.0 版本交接](docs/development/VERSION-0.4.0.md)
