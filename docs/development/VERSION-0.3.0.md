# 0.3.0 提交交接

現在適合提交和上傳。使用者親自操作 Git，基準為 main 的 `dca322a`。請確認「變更」同時包含新增檔案和已修改檔案。

## 提交說明草稿

`feat: 加入本機多輪聊天、思考分欄、模型分載及中斷復原（v0.3.0）`

## 本版更新

可在專案內外使用單一 GGUF 模型連續對話。聊天會保存在本機，可搜尋、複製、停止及續寫。支援模型與提示繼承、可選思考和 RAM 混合載入。詳見[版本更新](../../CHANGELOG.md)及[實測與限制](../testing/0.3.0/README.md)。

## 檔案清單

| 類別 | 檔案 |
|---|---|
| 根目錄 | README.md、TODO.md、PROJECT_STATUS.md、ROADMAP.md、ARCHITECTURE.md、SECURITY.md、CHANGELOG.md、THIRD_PARTY_LICENSES.md、package.json、package-lock.json |
| src/ | App.vue、main.ts、chats.ts、chat.css、tree.css |
| src/components/ | ChatDialogs.vue、ChatTree.vue、MessageBody.vue |
| src/pages/ | ChatPage.vue、SearchPage.vue、InferencePage.vue、Launchpad.vue、SettingsPage.vue |
| src/stores/ | chats.ts、inference.ts |
| src-tauri/ | Cargo.lock、Cargo.toml、tauri.conf.json |
| src-tauri/src/ | lib.rs、hardware.rs、chat.rs、chat/tests.rs、conversations.rs |
| src-tauri/src/engines/ | catalog.rs、mod.rs、runtime.rs、runtime/log.rs、runtime/stream.rs |
| 測試 | tests/chats.test.ts、scripts/desktop-smoke.mjs、docs/testing/README.md、docs/testing/0.3.0/ 的 Markdown、JSON 及 PNG |
| 文件 | docs/planning/PRODUCT-SPEC.md、docs/planning/archive/2026-12.md、docs/reviews/eval-v1-changes.md、本交接文件 |

提交前請確認評測修正清單只供管理人員查閱，正式作答環境不讀該檔。請勿加入 GGUF、模型庫清單、程式資料庫、引擎、設定、日誌、快取、安裝檔與本機管理檔。
