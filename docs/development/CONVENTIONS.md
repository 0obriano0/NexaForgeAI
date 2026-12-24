# 開發與驗證

一件工作對應一組[驗收條件](../planning/PRODUCT-SPEC.md)。從[目前工作](../../TODO.md)確認負責人與寫入邊界。介面契約先記在[架構](../../ARCHITECTURE.md)。按領域拆模組，統一 API、錯誤、日誌與設定。SQLite 以交易遷移，阻塞操作離開 UI 執行緒，長任務支援取消。保留既有功能。

## 改什麼測什麼

- 實驗只交指定成果。文件檢查連結與發布分類。
- 日常只測改動路徑，由正常入口啟動一次。TypeScript 用 npm run typecheck，Rust 在 src-tauri 執行 cargo check，依範圍跑對應測試。介面改動要看實際畫面。
- 打包發布前才跑全套，確認鎖檔、授權、正式建置、安裝檔與離線啟動。實際安裝另取同意。測試全程靜音，不改系統音量，不搶鍵鼠焦點。
- 驗收記環境、步驟、實測值、結果和未測原因，放在 [docs/testing](../testing/README.md)。不拿瀏覽器結果替代桌面驗收。

一事一處。規格記成功條件，狀態表記里程碑，待辦只記未結案工作，證據記實測，CHANGELOG 給使用者閱讀。AI_CHANGELOG 只連每日檔。台北日期的 changeLog/YYYY/MM/AI_CHANGELOG-YYYY-MM-DD.md 只記 Codex，分項附相對連結。
