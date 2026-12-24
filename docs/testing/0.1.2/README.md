# 0.1.2 側欄驗收 · 2026-12-24

從 Start.cmd 開啟隔離的靜音 Tauri WebView2，執行 [desktop-smoke.mjs](../../../scripts/desktop-smoke.mjs)。[操作與實測資料](checks.json)記錄頁面、兩次硬體取樣與設定按鈕邊界。

[平常](workspace.png) · [設定](settings.png) · [720 × 520](minimum.png)

- 對話三項經新對話進入，圖、影、音與工作流程從創作工作室進入。私人知識庫、任務管理分別從知識庫和執行中開啟。模型商店、已安裝模型、推理引擎、外掛中心均可到達。原首頁與硬體監控合併，系統設定拆為一般設定與儲存位置。共涵蓋原 16 項。另驗證搜尋、模型入口、返回與開發中提示。
- 側欄可收合展開。WebView2 原尺寸 1360 × 844、系統縮放 125%，最小圖由同一 WebView2 套用 720 × 520、100% 內容區擷取。選單捲動值 0，設定位於 y=450–482。三張皆無橫向溢位，無頁面例外。
- 實際切換取樣頻率、讀回 SQLite、還原並拒絕無效路徑。四項硬體讀數可用，確認 RTX 5080 與 nvidia-smi 一致。
- 型別、前端建置、Rust 編譯通過，Vitest 7/7、Rust 7/7。Build.cmd 完成 x64 NSIS，2.93 MiB，未簽章，SHA-256 `DAB35464B1CB3AA64BB6BE072751A2789B4F5E118B087704EB71111519929CC7`。
- 未測本人桌面手動縮放及 0.1.2 安裝。待本人同意後以最新版本驗證升級。

## 提交交接

- 程式為 src/ 的 App.vue、main.ts、navigation.ts、style.css、workspace.css 與 pages/ 的 Launchpad、ComingSoon、Dashboard、SettingsPage。更新 scripts/desktop-smoke.mjs。
- 版本為 package.json、package-lock.json、src-tauri/ 的 Cargo.toml、Cargo.lock、tauri.conf.json。
- 文件為 README、CHANGELOG、PROJECT_STATUS、TODO、docs/planning/ 的產品規格與封存、docs/testing/ 的索引及本目錄。
- 建議 `feat: 改用專案與對話側欄，固定設定入口並整合硬體監控`。[版本更新](../../../CHANGELOG.md)
