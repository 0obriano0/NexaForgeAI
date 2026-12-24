# 0.3.2 提交交接

現在適合提交和上傳。由使用者在 main 親手提交並上傳至 Private 倉庫。基準為 `467f56e`。

## 提交說明草稿

`feat: 支援分片 GGUF、驗證新模型並分開輪替對話備份（v0.3.2）`

## 這版更新說明

選第一片即可讀取整組 GGUF。可查看總大小與每片指紋，出錯時會指出檔名。沿用 b13368，實測 Gemma 4 12B 與 Qwen4 35B。內建提示改為每輪判斷語言，原有提示保留。每日備份保留 7 份，還原前備份另留 3 份。[使用者更新](../../CHANGELOG.md) · [驗收證據與限制](../testing/0.3.2/README.md)

## 檔案清單

| 類別 | 檔案 |
|---|---|
| 根目錄 | ARCHITECTURE.md、CHANGELOG.md、PROJECT_STATUS.md、README.md、SECURITY.md、THIRD_PARTY_LICENSES.md、TODO.md、package.json、package-lock.json |
| 設定 | src-tauri/ 下的 Cargo.toml、Cargo.lock、tauri.conf.json |
| 後端 | src-tauri/src/ 下的 backup.rs、backup/{tests,validate}.rs、engines/{catalog,mod,runtime}.rs、engines/catalog/{gguf,shard_tests}.rs |
| 前端 | src/ 下的 chats.ts、components/{BackupPanel,ChatDialogs}.vue、pages/InferencePage.vue、stores/inference.ts |
| 測試與文件 | tests/{chats,inference}.test.ts、docs/planning/PRODUCT-SPEC.md、docs/planning/archive/2026-12.md、docs/testing/README.md、本文件 |
| 上版升級 | docs/testing/0.3.1/ 下的 README.md、installed-backup.png、installed-chats.json、installed-models.json、upgrade.json |
| 本版證據 | docs/testing/0.3.2/ 內的 Markdown、JSON、PNG |

共用模型庫的 README.md、models.json 與 GGUF 留在 E:\AI-Models。安裝檔、引擎、快取、對話資料庫、備份、日誌與本機工作紀錄都不提交。
