# 0.1.1 提交交接

現在適合提交和上傳。這台電腦尚未初始化本專案 Git，第一次提交應保留完整可重建的專案。所有 Git 操作由本人親手執行。

## 建議檔案清單

| 類別 | 納入 |
|---|---|
| 建置 | .gitignore、.npmrc、package.json、package-lock.json、tsconfig.json、vite.config.ts、index.html、Start.cmd、Build.cmd |
| 前端與工具 | src/、scripts/、tests/ 的來源檔 |
| 桌面 | src-tauri/ 內的 Cargo.toml、Cargo.lock、build.rs、tauri.conf.json、capabilities/、icons/、src/ |
| 根文件 | README.md、ARCHITECTURE.md、ROADMAP.md、SECURITY.md、PROJECT_STATUS.md、TODO.md、THIRD_PARTY_LICENSES.md、CHANGELOG.md、AI_CHANGELOG.md |
| 規格與證據 | docs/development/、docs/planning/、docs/testing/，含本次兩張設定截圖和忽略規則實測。提交前確認願意將硬體資料及測試路徑留在私人倉庫。 |

[發布政策](PUBLICATION-POLICY.md)列出排除項。請確認變更清單沒有本機 AI 指引、Claude 資料、每日紀錄、角色入口、模型、金鑰、資料庫、node_modules、.cache、dist、target、安裝檔。AI_CHANGELOG.md 的每日連結僅在本機有效。

## 提交說明草稿

`feat: 建立 NexaForge AI Windows 工作室基礎，支援單一視窗、即時監控與共用模型庫設定`

[這版更新說明](../../CHANGELOG.md) · [驗收證據](../testing/0.1.1/README.md)

在慣用的 Git 工具確認根目錄是 `E:\NexaForgeAI`，建立本機倉庫後確認分支為 main。核對來源清單，手動暫存、提交。上傳前確認 GitHub 倉庫為 Private，完成後在私人倉庫的 main 分支核對提交說明和檔案。版本標籤由本人決定。
