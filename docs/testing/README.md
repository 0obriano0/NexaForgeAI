# 驗收紀錄

[0.5.1 Agent 完整性、局部修改與可重試還原](0.5.1/README.md)

[0.5.0 離線檔案里程碑](0.5.0/README.md)

[0.4.2 顯示記憶體預留與清除重試](0.4.2/README.md)

[0.4.1 商店推薦、片段清理、架構與大檔案](0.4.1/README.md)

[0.4.0 模型商店、續傳、實際對話與升級](0.4.0/README.md)

[0.3.2 分片 GGUF、四模型對照與備份](0.3.2/README.md)

[0.3.1 專家分載、固定側欄、匯出與備份](0.3.1/README.md)

[0.3.0 本機聊天與思考模式](0.3.0/README.md)

[0.2.0 本機推理](0.2.0/README.md)

[0.1.2 側欄驗收](0.1.2/README.md) ·  [0.1.1 小修驗收](0.1.1/README.md)，包含視窗還原、目錄挑選、舊設定、磁碟驗證與重新打包。

## 2026-12-24 開工重查（Asia/Taipei）

PowerShell CIM、登錄、工具版本與 nvidia-smi 實測。Windows 11 專業版 10.0.26300，Core Ultra 7 265KF 20 核心 20 執行緒，RAM 66,609,916 KiB。RTX 5080 驅動 621.40，VRAM 16,303 MiB，另有 Microsoft Remote Display Adapter。固定磁碟 C、D、E、G 分別剩 54.10、638.01、501.81、1061.34 GiB。
Node 24.16.0、npm 11.13.0、Git 2.49.0.windows.1、Python 3.15.2、WebView2 159.0.4402.78。開工前找不到 Rust、Cargo、vswhere、MSVC 和 Windows SDK。

## 0.1.0 本機預覽版驗收

經使用者同意安裝 VS Build Tools 2022 於 E:\DevTools\VSBuildTools，vswhere 找到 x64 C++ 工具，Windows SDK 10.0.26100.0。Rust 及 Cargo 1.100.1 位於 E:\DevTools\Rust。腳本只改當次環境。本次未建立 Python 服務。

| 項目 | 實測與結果 |
|---|---|
| 開發入口 | 由 Start.cmd 啟動 Vite、Rust 及 WebView2，正常關閉後再由同一路徑重啟。自動化使用隱藏靜音視窗，確認 is_visible 與 is_focused 都是 false。未測使用者在檔案總管親自雙擊。 |
| 操作 | [16 個導覽與重啟紀錄](phase-1/navigation.json)。逐一點擊並驗證標題、13 個開發中提示、圖表切換、手動更新及側欄收合與展開。初測發現 Tailwind collapse 隱藏按鈕，改名後複驗通過。 |
| 設定 | 相對路徑拒存且原值不變。由 2 秒改 1 秒，另存含繁中與空格的模型路徑。關閉程序重開後資料庫與表單相符，已還原測試值。 |
| 編譯與單元測試 | npm run typecheck、npm run build、cargo check --locked --offline 通過。Vitest 7/7、cargo test --locked --offline 4/4，涵蓋輪詢、錯誤恢復、讀寫順序、SQLite 遷移與硬體契約。Rust 命令在 src-tauri 執行。 |
| 打包安裝 | Build.cmd 產生 x64 NSIS，使用者另行同意後以 /S /NS 安裝至 E:\NexaForgeAI-Preview，退出碼 0。安裝後主程式與打包前檔案逐位元組比較，僅 3 個位元組差異，為 Tauri 安裝類型標記 UNK → NSS。 |
| 已安裝程式 | 由安裝位置開啟，讀到四項監控與設定。對該 WebView2 模擬離線後重新載入，navigator.onLine 為 false，首頁、硬體更新與設定讀取正常，未觀察到外部網頁請求。未切斷整台電腦網路。 |

### 硬體對照

- [三次 Rust、nvidia-smi 與 CIM 記錄](phase-1/hardware.json)。GPU 使用率依序 1%、1%、5%，與 nvidia-smi 各次一致。RTX 5080 總量 16,303 MiB 一致，可用量差約 0.1–28.9 MiB，採樣有先後。顯示用量是總量減可用量，包含驅動保留，與 nvidia-smi 的 memory.used 有約 325 MiB 口徑差。未列入遠端虛擬卡。
- CIM 與應用程式初次取樣時窗不同，CPU 差距較大。另取[四次同步讀值](phase-1/paired.json)，手動更新後約 1.1 秒再取 Rust 快照，同時以 Node os.cpus() 的各核心累計時間差及 os.freemem() 交叉比對。最大 CPU 差 0.203 個百分點，可用 RAM 差小於 0.001 GiB。此證據為 Windows 計數比對，未直接讀取工作管理員。

### 介面證據

[首頁](phase-1/home.png) · [設定](phase-1/settings.png) · [縮小視窗](phase-1/compact.png) · [高 DPI](phase-1/high-dpi.png) · [已安裝版](phase-1/installed.png)

均為桌面 WebView2 內容區。預設 1360 × 844 邏輯像素、系統 125%。縮小與高 DPI 透過 WebView2 裝置度量模擬 800 × 600（100%）、1280 × 850（200%）。檢查橫向溢位，修正側欄橫捲及首頁多餘捲動。未測多螢幕實際切換、非 NVIDIA 實機、全新環境安裝及解除安裝。

### 重現方式

僅限本機隔離驗證。為測試程序設 NEXA_AUTOMATION=1 與 WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=`--remote-debugging-port=19227 --remote-debugging-address=127.0.0.1 --mute-audio --disable-background-timer-throttling --disable-renderer-backgrounding --disable-backgrounding-occluded-windows`。啟動 Start.cmd 後執行當時版本（f15c318）的 desktop-smoke.mjs 的 capture，使用 [close-smoke.ps1](../../scripts/close-smoke.ps1) 指定測試程式完整路徑正常關閉。再啟動後跑 reopen。安裝版則在相同測試環境以 --smoke-test 啟動，執行 installed。完成後關閉測試程序，不將偵錯參數設為全域。

安裝檔位於 `src-tauri/target/release/bundle/nsis/NexaForge AI_0.1.0_x64-setup.exe`，2,879,547 bytes，未簽章。SHA-256 為 `4104792A74F7771999F6B25F16D9051448975A78D4256A18135D33337A3D620A`。
