# 0.1.0 本機預覽版提交交接

現在適合提交和上傳。這次是能重現安裝的開發里程碑，使用者驗收與正式發布分開進行。

建議提交說明為 `feat: 建立 NexaForge AI Windows 桌面骨架、即時硬體監控與 SQLite 設定`。這版更新說明見 [CHANGELOG](../../CHANGELOG.md)。[驗收結果與限制](../testing/README.md)。

## 建議檔案清單

- 根目錄設定與入口為 .gitignore、.npmrc、package.json、package-lock.json、tsconfig.json、vite.config.ts、index.html、Start.cmd、Build.cmd。
- 前端與驗證工具為 src/、tests/、scripts/ 的來源檔。
- 桌面為 src-tauri/Cargo.toml、Cargo.lock、build.rs、tauri.conf.json、src/、capabilities/、icons/。
- 根文件為 README.md、ARCHITECTURE.md、ROADMAP.md、SECURITY.md、PROJECT_STATUS.md、TODO.md、THIRD_PARTY_LICENSES.md、CHANGELOG.md、AI_CHANGELOG.md。後者只索引本機紀錄。
- docs/development/、docs/planning/、docs/testing/ 包含規格、封存、驗收資料與畫面。提交前請本人確認可在私人倉庫保留硬體型號、磁碟空間及測試路徑。
- 依[發布政策](PUBLICATION-POLICY.md)排除本機資料、所有編譯產物和安裝檔。可執行檔留在本機。

在 GitHub Desktop 由本人選擇 `E:\NexaForgeAI` 作為倉庫根目錄，避免多套一層同名資料夾。建立後先確認分支是 main，變更清單只出現上述來源，再自行提交。發布時勾選 Keep this code private，在 GitHub 頁面看到 Private 且檔案清單正確即完成。是否建立版本標籤由本人決定。
