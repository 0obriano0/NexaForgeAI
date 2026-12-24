# 0.4.0 模型商店候選版交接

現在適合提交和上傳。請使用者在 main 親手操作，沿用 Private 倉庫。基準為 `d000672`。等待 Claude 審查與本人同意後才安裝升級。

## 提交說明草稿

`feat: 新增 GGUF 對話模型商店、驗證續傳與指定模型開聊（v0.4.0）`

## 這版更新說明

[給使用者的更新說明](../../CHANGELOG.md) · [實測、模擬、限制與安裝檔雜湊](../testing/0.4.0/README.md)

## 檔案清單

共 52 個檔案。下列路徑相對於專案根目錄。提交前僅勾選原始碼、設定、測試、文件和驗收證據。安裝檔、模型檔、佇列、資料庫、每日紀錄、考題和作答資料留在本機。

- `ARCHITECTURE.md`
- `CHANGELOG.md`
- `PROJECT_STATUS.md`
- `README.md`
- `ROADMAP.md`
- `SECURITY.md`
- `THIRD_PARTY_LICENSES.md`
- `TODO.md`
- `docs/development/VERSION-0.4.0.md`
- `docs/planning/PRODUCT-SPEC.md`
- `docs/planning/archive/2026-12.md`
- `docs/testing/0.4.0/README.md`
- `docs/testing/0.4.0/chat.png`
- `docs/testing/0.4.0/completed.png`
- `docs/testing/0.4.0/confirmation.png`
- `docs/testing/0.4.0/disconnected.png`
- `docs/testing/0.4.0/download.json`
- `docs/testing/0.4.0/normal.png`
- `docs/testing/0.4.0/offline.png`
- `docs/testing/0.4.0/pause.png`
- `docs/testing/0.4.0/progress.png`
- `docs/testing/0.4.0/release.json`
- `docs/testing/0.4.0/replay-status.png`
- `docs/testing/0.4.0/rust-store.txt`
- `docs/testing/0.4.0/search.png`
- `docs/testing/0.4.0/small-confirm.png`
- `docs/testing/0.4.0/small.png`
- `docs/testing/README.md`
- `package-lock.json`
- `package.json`
- `scripts/desktop-smoke.mjs`
- `scripts/store-smoke.mjs`
- `src-tauri/Cargo.lock`
- `src-tauri/Cargo.toml`
- `src-tauri/src/engines/mod.rs`
- `src-tauri/src/lib.rs`
- `src-tauri/src/store.rs`
- `src-tauri/src/store/disk.rs`
- `src-tauri/src/store/hub.rs`
- `src-tauri/src/store/queue.rs`
- `src-tauri/src/store/recommended.json`
- `src-tauri/tauri.conf.json`
- `src/App.vue`
- `src/api/store.ts`
- `src/main.ts`
- `src/pages/StorePage.vue`
- `src/store.css`
- `src/storeFit.ts`
- `src/stores/chats.ts`
- `src/stores/store.ts`
- `tests/storeConnection.test.ts`
- `tests/storeFit.test.ts`
