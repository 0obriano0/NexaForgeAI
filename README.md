# NexaForge AI

以繁體中文操作的 Windows 本地 AI 工作室。可在本機查看硬體、管理偏好設定，使用 NVIDIA 顯示卡執行單一 GGUF 模型並測試回覆。開發進度見[階段狀態](PROJECT_STATUS.md)。

## 在這台電腦開啟

在檔案總管開啟 `E:\NexaForgeAI-Preview`，雙擊 `nexaforge-ai.exe`。預覽版使用電腦既有的 WebView2。若開啟仍是舊版首頁總覽，可用下節的開發入口預覽新版。

新版開啟後會看到「新對話」。左上角可收合導覽，左下角「設定」可切換至管理選單。點「硬體監控」查看即時數值與啟動後累積的圖表，點「一般設定」可更改更新間隔。「返回」會回到先前的工作頁。

## 測試一個本機模型

1. 這台電腦已備妥官方引擎和 Qwen。點頂部「未載入模型」，或依序點「設定 → 已安裝模型」。程式會檢查自訂位置及預設共用庫的 `models.json`，不改動原有偏好。選擇 Qwen2.5-0.5B-Instruct，查看預估與可用 VRAM。
2. 等待「llama.cpp b13368 已驗證」，按「啟動」。顯示「CUDA · 運作中」後，在「測試訊息」輸入一句話並送出。看到回覆與 Tokens/s 就表示成功。回覆不會寫入對話紀錄。
3. 按「停止」卸載，或按「重新啟動」重載。若異常結束，可展開「引擎日誌」查看原因，再按「啟動」。關閉程式也會回收引擎。
4. 另選本機檔案時按「匯入 GGUF」。僅限可信任的單檔 GGUF，手選項目只在本次執行有效。此版限定 CUDA0、單模型、2,048 上下文，不自動改用 CPU。

其他電腦請在 [llama.cpp 官方 b13368](https://github.com/ggml-org/llama.cpp/releases/tag/b13368) 取得 `llama-b13368-bin-win-cuda-13.5-x64.zip` 和 `cudart-llama-bin-win-cuda-13.5-x64.zip`。兩個 ZIP 解壓至同一個乾淨資料夾，在「設定 → 推理引擎 → 匯入引擎」選取並確認。版本與檔案必須符合內建校驗清單。模型另備，參見[授權與來源](THIRD_PARTY_LICENSES.md)。

## 從原始碼啟動

1. 先備妥 Node.js、npm、[Tauri Windows 開發環境](https://v2.tauri.app/start/prerequisites/)與本專案相依套件。開發機首次還原套件可在專案根目錄執行 `npm ci`。首次建置需要連線取得 Rust 套件。
2. 在檔案總管開啟 `E:\NexaForgeAI`，雙擊 `Start.cmd`。第一次編譯時間較長。看到「新對話」與硬體數字更新就表示已啟動。開發期間保持命令視窗開啟。
3. 點「設定 → 一般設定」，調整更新間隔並儲存，關閉後重開核對。打包開發版請雙擊 `Build.cmd`，完成後查看 `src-tauri\target\release\bundle\nsis`。安裝與實測另行確認。

## 更換模型資料夾

開啟「設定」的「儲存位置」。如果先前存過其他位置，點「套用預設位置」會帶入本機的 `E:\AI-Models`。也可以點「選擇資料夾」自行挑選。按「儲存設定」並看到「設定已儲存」才算完成。更改偏好不會搬移檔案。

## 文件

[產品規格](docs/planning/PRODUCT-SPEC.md) · [規劃](ROADMAP.md) · [架構](ARCHITECTURE.md) · [安全](SECURITY.md) · [待辦](TODO.md) · [驗收](docs/testing/README.md) · [版本更新](CHANGELOG.md) · [授權](THIRD_PARTY_LICENSES.md)
