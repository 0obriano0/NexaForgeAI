# 0.3.1 提交交接

現在適合提交和上傳。以 main 的 `54c1928` 為基準，由使用者親手提交至 Private 倉庫。

## 提交說明草稿

`feat: 加速 MoE 分載、固定側欄並加入對話匯出及備份還原（v0.3.1）`

## 更新說明

MoE 會自動建議 CPU 專家比例，仍可手動調整。側欄只捲動專案和聊天清單。單一聊天可匯出 Markdown，每日首次啟動及還原前自動備份，保留最近 7 份。[更新內容](../../CHANGELOG.md) · [實測與未測項目](../testing/0.3.1/README.md)

## 檔案清單

| 類別 | 檔案 |
|---|---|
| 根目錄 | ARCHITECTURE.md、CHANGELOG.md、PROJECT_STATUS.md、README.md、SECURITY.md、TODO.md、package.json、package-lock.json |
| 設定與後端 | src-tauri/ 的 Cargo.toml、Cargo.lock、tauri.conf.json，以及 src/ 下的 lib.rs、conversations.rs、library_tools.rs、backup.rs、backup/{paths,tests,validate}.rs、engines/{catalog,mod,runtime}.rs、engines/runtime/log.rs |
| 介面 | src/ 下 App.vue、chat.css、chats.ts、tree.css、components/{BackupPanel,ChatDialogs,ExportChat}.vue、pages/{ChatPage,InferencePage,SettingsPage}.vue、stores/{chats,inference}.ts |
| 文件及測試 | tests/chats.test.ts、docs/planning/PRODUCT-SPEC.md、docs/planning/archive/2026-12.md、docs/testing/README.md、本文件 |
| 證據 | docs/testing/0.3.0/ 的 README.md、installed.json、installed-reopen.png、upgrade.json 及 docs/testing/0.3.1/ 內的 Markdown、JSON、PNG |

不加入模型、資料庫、備份、匯出文字、快取、日誌及安裝檔。
