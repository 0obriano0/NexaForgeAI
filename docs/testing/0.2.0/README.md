# 0.2.0 · 首次本機推理 · 2026-12-24

[從選模型到停止的原始讀數](inference.json) · [單次回覆](reply.png) · [強制結束](interrupted.png) · [引擎日誌](engine-log.png) · [退出回收](close.json)

## 執行環境與輸入

- Windows 11 x64，NVIDIA GeForce RTX 5080，驅動 621.40。Start.cmd 正常入口，Tauri WebView2 在隔離桌面靜音測試，未切換使用者桌面。模型和引擎均在本機，來源及授權見[第三方說明](../../../THIRD_PARTY_LICENSES.md)。
- 官方 [v1.2.0](https://github.com/ggml-org/llama.cpp/releases/tag/v1.2.0) 的 nightly-tag.txt 指向 [b13368](https://github.com/ggml-org/llama.cpp/releases/tag/b13368)。llama-server --version 實際回報 1.2.0-dev build 13368，commit 7b923e60a。使用者同意後下載兩個 ZIP 校驗，解壓到 `E:\NexaForgeData\engines\llama.cpp\b13368`。伺服器與 33 個 DLL 的[內建 SHA-256](../../../src-tauri/src/engines/b13368.json)來自已校驗的官方套件。程式以手動匯入方式使用，未實作線上安裝器。
- 測試模型 `qwen2.5-0.5b-instruct-q8_0` 分類在 `E:\AI-Models\llm\Qwen2.5-0.5B-Instruct`，依共用庫規格寫入 models.json。確認推理成功後才登記 llama.cpp。程式未改動既有模型資料夾設定。

| 來源檔案 | 位元組 | SHA-256 實測與官方一致 |
|---|---:|---|
| llama-b13368-bin-win-cuda-13.5-x64.zip | 229711961 | `587ec596e095bfdfa796197e47a8cd7116e580bf654d853f46fa5dd6e4efe70e` |
| cudart-llama-bin-win-cuda-13.5-x64.zip | 426314199 | `c2bf4cc202bfbaaa7a0b75f5082457c3811326947bb216059b72839d844e9cba` |
| qwen2.5-0.5b-instruct-q8_0.gguf | 675710816 | `ca59ca7f13d0e15a8cfa77bd17e65d24f6844b554a7b6c12e07a5f89ff76844e` |

## 桌面驗收

| 動作 | 結果 |
|---|---|
| 選擇與匯入 | 清單讀取及兩個 Windows 原生選擇視窗實測通過。指定同一 GGUF 不重複列出。720 × 520 檢查兩頁無橫向溢位。 |
| 預估 | 檔案 GiB × 1.15 + 1.5 GiB 保守預留，單一上下文 2048。本次預估 2.22 GiB，可用 10.2 GiB。前後端皆檢查，不足或無讀數時阻擋。單元測試涵蓋不足，未測以大型模型耗盡實體 VRAM。 |
| 啟動 | 先占用 8080，實際改用 50045，netstat 只見 127.0.0.1。/health 為 ok，未帶金鑰的 /v1/models 回應 401。解除占用後再次啟動使用 8080。 |
| GPU | 引擎確認使用 RTX 5080、CUDA0 分配模型緩衝區 500.84 MiB、25/25 層在 GPU。另有 CPU 映射 137.94 MiB，不代表所有記憶體操作都在顯示卡上。 |
| 送出 | 由介面送出「請只用一句繁體中文向我打招呼。」回覆「你好！」。伺服器回傳 169.43 Tokens/s，屬極短單次結果，不作持續效能基準。 |
| 停止 | nvidia-smi 整卡已用量依序為啟動前 5402、載入後 6330、停止後 5547 MiB，實測回落 783 MiB。整卡數值也受其他程式影響，非單一程序的精確用量。 |
| 重新啟動與復原 | 重新啟動由 PID 73460 換為 59960。核對 PID 與路徑後強制結束測試引擎，程式顯示 exit code 1，仍能操作並再啟動 PID 62792。關閉主程式後原程序確認退出，整卡 5299 MiB。 |
| 診斷 | 日誌頁呈現 GPU、層數、緩衝區、程序異常與退出碼。重開後實測讀回 35 筆。遮蔽、截斷、重開與檔案上限均有單元測試。 |
| 自動驗證 | TypeScript、Vite、cargo check --locked、Vitest 9/9、Rust 13/13、側欄回歸通過。Rust 最小工具鏈未附 rustfmt，未執行自動排版。 |

Build.cmd 產出 `NexaForge AI_0.2.0_x64-setup.exe`，未簽章，3,938,894 bytes，SHA-256 `8000030AB506AACF088BD8C82289551CB7510284EF7848B392AD086F8A8AAF23`。

## 升級驗收

使用者同意後，已在 `E:\NexaForgeAI-Preview` 由 0.1.0 直接升級至 0.2.0。安裝前比對上述安裝檔 SHA-256。NSIS 靜音安裝退出碼 0，主程式檔案版本及目前使用者的 Windows 解除安裝登記皆為 0.2.0。

1. 升級前以唯讀模式取出原有設定。升級後、第一次關閉後及第二次關閉後，SQLite 完整性檢查皆為 ok，資料庫 SHA-256 與升級前相同。[設定比對](upgrade.json)
2. 在隔離 Windows 桌面以正式設定啟動安裝目錄中的 EXE，未使用測試資料庫。兩次啟動（PID 25308、38384）都進入「新對話」，由表單及後端確認更新間隔為 2 秒、模型資料夾為 `E:\NexaForgeData\models`、快取資料夾為 `E:\NexaForgeData\cache`、側欄維持展開。[重開後的儲存位置](installed-settings.png)
3. 第一次開啟時從共用庫選取 Qwen，按「啟動」並送出「請用繁體中文說一句簡短的早安問候。」。模型回覆「早安！」，單次 194.79 Tokens/s。引擎 PID 47256 在 127.0.0.1:8080 就緒，確認 RTX 5080、CUDA0 和 25/25 層。按停止後程序與埠欄位清空。[安裝版推理畫面](installed-reply.png) · [引擎實測](installed.json)
4. 重開讀回 8 筆日誌，未見這次的提示詞。第二次正常關閉後確認無殘留 NexaForge 或 llama-server 程序，本次 WebView2 測試埠已關閉。

未測本人在日常桌面親手雙擊、互動式安裝精靈與其他起始版本的升級路徑。

[建議提交範圍與說明](../../development/VERSION-0.2.0.md)
