# NexaForge AI

以繁體中文操作的 Windows 本地 AI 工作室。第一階段聚焦硬體監控與系統設定，其他工作區只提供開發狀態。開發進度見[階段狀態](PROJECT_STATUS.md)。

## 在這台電腦開啟

目前已安裝的是 0.1.0。要使用 0.1.1 的小修，請依下節雙擊 `Start.cmd`。新安裝檔已產出，尚未覆蓋已安裝版本。

在檔案總管開啟 `E:\NexaForgeAI-Preview`，雙擊 `nexaforge-ai.exe`。進入「首頁總覽」後，右上角更新時間應持續改變。圖表只畫出啟動以來的實測值。要改頻率，點「系統設定」，選 1、2 或 5 秒後按「儲存設定」，看到「設定已儲存」即可關閉重開。窄視窗可用左下角圖示展開選單。

這是本機預覽版。預設使用電腦既有的 WebView2，安裝檔未附該執行環境。模型和快取位置目前僅保存偏好。

## 從原始碼啟動

1. 先備妥 Node.js、npm、[Tauri Windows 開發環境](https://v2.tauri.app/start/prerequisites/)與本專案相依套件。開發機首次還原套件可在專案根目錄執行 `npm ci`。首次建置需要連線取得 Rust 套件。
2. 在檔案總管開啟 `E:\NexaForgeAI`，雙擊 `Start.cmd`。第一次編譯時間較長。看到「首頁總覽」與硬體數字更新就表示已啟動。開發期間保持命令視窗開啟。
3. 點「系統設定」，調整更新間隔並儲存，關閉後重開核對。打包開發版請雙擊 `Build.cmd`，完成後查看 `src-tauri\target\release\bundle\nsis`。安裝與實測另行確認。

## 在 0.1.1 更換模型資料夾

開啟「系統設定」的「儲存位置」。如果先前存過其他位置，點「套用預設位置」會帶入本機的 `E:\AI-Models`。也可以點「選擇資料夾」自行挑選。按「儲存設定」並看到「設定已儲存」才算完成。更改偏好不會搬移檔案。

## 文件

[產品規格](docs/planning/PRODUCT-SPEC.md) · [規劃](ROADMAP.md) · [架構](ARCHITECTURE.md) · [安全](SECURITY.md) · [待辦](TODO.md) · [驗收](docs/testing/README.md) · [版本更新](CHANGELOG.md) · [授權](THIRD_PARTY_LICENSES.md)
