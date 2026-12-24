# 0.1.1 小修驗收

2026-12-24（Asia/Taipei），Windows 11 x64，沿用[開發機環境](../README.md)。從 Start.cmd 進入開發版。靜音，使用隔離設定，沒有更改正式設定、共用模型清單或已安裝的 0.1.0。

## Git 忽略範圍

[28 個路徑的實測輸出](ignore-check.txt)中，前 12 個路徑的 `::` 表示未命中忽略規則，後 16 個命中本專案 .gitignore 的預期規則。涵蓋 src-tauri/src/engines/mod.rs、src/pages/models/List.vue、前後端 logs 和 build 同名模組，以及根目錄資料和產物。調窄日誌副檔名比對，避免連 model.logic.ts 都被排除。

驗證時本專案尚無 Git 倉庫。用既有本機倉庫提供唯讀 Git 環境，工作樹指定為 E:\NexaForgeAI，以 `git --no-optional-locks`、`core.fsmonitor=false` 和 `check-ignore --no-index -v -n` 查詢本專案規則。沒有建立倉庫、變更索引或連線遠端。本人建立倉庫後，可在本專案根目錄執行下列唯讀查詢，前兩項應為 `::`，後兩項應列出忽略規則。

```powershell
git --no-optional-locks check-ignore --no-index -v -n -- src-tauri/src/engines/mod.rs src/pages/models/List.vue engines/test.txt models/test.txt
```

## 重複啟動與設定

- 在未切換至前景的獨立 Windows 桌面，用 Start.cmd 開啟測試版並在該桌面顯示視窗。最小化後再執行 Start.cmd，第二次退出碼 0。測試前後主程序 PID 均為 17480，原視窗控制代碼 1579884，IsIconic 從 true 變 false。只有一個 NexaForge 主程序，127.0.0.1:1420 只有一個監聽程序。未實測使用者桌面前景焦點。
- 新測試設定讀到 `E:\AI-Models`。原生選擇視窗由同一程序開啟。模型欄位以 `E:/AI-Models/` 開啟並按確定，回填 Windows 路徑。快取欄位按取消，保留輸入值。未建立或搬移任何模型。
- 在隔離資料庫保存舊路徑 `E:\NexaForgeData\models`，正常關閉、重開後讀值相同。[設定畫面](settings.png)的「套用預設位置」只更新表單。另查 SQLite 仍為舊值，按「儲存設定」後才變更為共用庫。
- 先確認 Q 槽不存在，分別於模型與快取輸入 `Q:\`、`Q:\cache`，均顯示對應欄位和磁碟錯誤，未覆寫成功值。[錯誤畫面](invalid-drive.png)。720 × 520 模擬下，兩個路徑欄、表單與按鈕列均無水平溢位。側欄底部可見性改版留第二部分。
- 開發版測試使用 NEXA_AUTOMATION=1，資料目錄、單一執行個體名稱與一般啟動隔離。系統資料夾對話框及最小化還原在測試桌面實際操作，未使用使用者的滑鼠或鍵盤。已關閉測試程式。

## 建置

| 檢查 | 結果 |
|---|---|
| npm run typecheck、npm run build | 通過 |
| npm run test | 7/7 |
| cargo check --locked --offline | 通過 |
| cargo test --locked --offline | 7/7，含預設值、磁碟失效保留舊值、拒絕檔案路徑及既有回歸測試 |
| Build.cmd | 退出碼 0，產出 x64 NSIS 安裝檔 |

檔案為 `src-tauri/target/release/bundle/nsis/NexaForge AI_0.1.1_x64-setup.exe`，3,011,792 bytes（2.87 MiB）。SHA-256 為 `05D4A381F67008D0A1CB931261A36178C32C788D973BDD9269CCA893AFF5780D`。

未測 0.1.1 安裝、覆蓋升級、安裝後啟動與舊版並行。安裝檔未簽章，本次依交辦停在重新打包。
