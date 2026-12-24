# 0.2.0 提交交接

現在適合提交和上傳。確認本機 main 最近一筆為 `f15c318` 時，這批包括 [0.1.2 側欄](../testing/0.1.2/README.md) 與 [0.2.0 本機推理](../testing/0.2.0/README.md)。0.1.2 當時的來源快照另存本機 `.cache/0.1.2-sources.tar`，不納入 Git。所有 Git 寫入及上傳由使用者親手執行。

## 建議檔案清單

| 類別 | 檔案 |
|---|---|
| 前端 | src/ 的 App.vue、main.ts、navigation.ts、style.css、workspace.css、inference.css、stores/inference.ts，以及 pages/ 的 ComingSoon、Dashboard、SettingsPage、Launchpad、InferencePage |
| 桌面 | src-tauri/src/ 的 lib.rs、hardware.rs、engines/ 全部 Rust 原始碼與 b13368.json 校驗值 |
| 版本與依賴 | package.json、package-lock.json、src-tauri/ 的 Cargo.toml、Cargo.lock、tauri.conf.json |
| 測試 | scripts/desktop-smoke.mjs、tests/inference.test.ts、docs/testing/ 的索引與 0.1.2、0.2.0 證據 |
| 文件 | README、TODO、PROJECT_STATUS、ARCHITECTURE、SECURITY、CHANGELOG、THIRD_PARTY_LICENSES、docs/planning/ 的規格及封存、本交接文件 |

只納入以上來源與已核對的證據。勿加入引擎、GGUF、設定資料庫、日誌、快取、安裝檔、Claude 與 Codex 本機管理資料。

## 提交說明草稿

`feat: 更新工作區側欄，支援 RTX 5080 本機 GGUF 推理、引擎復原與日誌`

建議版本標籤為 `v0.2.0`。沿用 Private 倉庫與 main，提交後核對網站檔案清單包含 `src-tauri/src/engines/runtime.rs`。[這版更新說明](../../CHANGELOG.md)
