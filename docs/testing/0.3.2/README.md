# 0.3.2 分片 GGUF、模型對照與備份驗收

2026-12-24 · Windows 11 Pro、Core Ultra 7 265KF、63.52 GiB RAM、RTX 5080 15.92 GiB、llama.cpp b13368。以隔離桌面及獨立測試庫操作，未更換引擎。安裝版仍為 [0.3.1](../0.3.1/README.md#已安裝版本升級)。

## 定版主程式對照

四款使用同一份新版內建提示，先停上個引擎，依序啟動下一款。上下文 4,096，回覆最多 512 Token，溫度 0.3，思考關閉，單模型、單並行，一般模型全 GPU，MoE 自動專家分載。自擬「晨光讀書會」五題，依序寫邀請、提醒雨具、英文觀鳥建議、日文禮儀、繁中指定英文集合提醒。未採用 Claude 的考題。各列連結包含問題、原始正式回答、設備證據及測量值。

| 模型 | 載入秒數 | 平均 Tokens/s | VRAM 增量 GiB | RAM 增量 GiB | 全機 VRAM / RAM 最高 GiB | CPU 專家層 |
|---|---:|---:|---:|---:|---:|---|
| [Qwen3-8B](release-q8.json) | 5.02 | 125.66 | 5.29 | 4.94 | 11.57 / 36.30 | 不適用 |
| [Qwen3-30B-A3B-Instruct-2507](release-q30.json) | 12.19 | 43.78 | 7.25 | 15.39 | 13.45 / 46.80 | 32 / 48 |
| [Gemma 4 12B IT QAT Q4_0](release-gemma.json) | 6.98 | 86.84 | 7.27 | 7.80 | 13.57 / 39.21 | 不適用 |
| [Qwen4-35B-A3B Q4_K_M](release-q4.json) | 16.98 | 45.79 | 7.05 | 16.99 | 13.24 / 48.15 | 31 / 40 |

載入時間涵蓋引擎與模型雜湊、程序啟動及健康檢查。速度為前五題引擎 predicted_per_second 的算術平均。記憶體取就緒時與前五題生成中及結束時的最高全機讀數，增量扣掉啟動前基準。短回答可能漏掉瞬間尖峰。每款一次載入，檔案快取、其他程式與回覆長度都會影響結果。

Qwen4 實測啟動前可用 RAM 32.37 GiB、VRAM 9.73 GiB。三片共 32,897,838,496 bytes，包含 11,520,258,048 bytes 的 [PLE 按需讀取資料](https://huggingface.co/ggml-org/Qwen4-35B-A3B-GGUF/blob/main/README.md)。專家權重共 18,119,393,280 bytes。估算 RAM 18.4 GiB，另保留 4 GiB，顯示記憶體預留 1.5 GiB。啟動前後核對 CUDA0 緩衝區、41/41 層 GPU 卸載與前 31 層的 CPU 專家權重。引擎另提示一項深度卷積在 CPU 執行。繼續到第十輪再測思考時，全機 RAM 讀到 50.97 GiB。停止後 VRAM / RAM 回到 6.23 / 31.08 GiB。未觸發替代模型條件。

## 語言、思考及持久性

- 定版正式回答逐題檢查。前五題預期為繁、繁、英、日、英。Qwen3-8B 第 3 題用繁中回答英文問題，4/5。Qwen3-30B 為 5/5。兩款新模型再依序測繁、英、日、繁、繁，均為 10/10。繁中回答未見簡體字混入。未轉換或修飾模型原文。語言符合不代表內容全對，Qwen4 將「週六」延伸為「明天」及「每週六」。
- [Gemma 10 輪](release-gemma-chat.png)與 [Qwen4 10 輪](release-q4-chat.png)關閉思考時，思考欄皆為空。另開聊天用相同棋子題、上限 2,048，兩者都回答剩 14 枚。開啟後分別有 515、80 字元的獨立思考，預設收合。[Gemma 思考](release-gemma-thinking.png) · [Qwen4 思考](release-q4-thinking.png)。Qwen3-30B 不顯示開關。
- [首次開啟](compatibility.json)對照 0.3.1 隔離庫，節點、偏好及各聊天雜湊相同。[定版重開](release-reopen.json)逐筆核對原 45 個聊天共 84 則訊息、四組新對照共 60 則訊息及兩組思考題。整段訊息含思考欄位的雜湊一致。偏好已還原，關閉後 nexaforge-ai、llama-server 都是 0 個。
- 開發過程保留舊提示對照。[8B](q8.json) 第 3 題回答繁中，[30B](q30.json) 前五題符合。[Gemma](gemma.json) 第 9 題額外附英文，[Qwen4](q4.json) 第 6、9 題答英文。[開發版重開](reopen.json) · [Gemma 補測](gemma-language.json) · [Qwen4 補測](q4-language.json)。補測將每輪語言規則寫到單一聊天，確認後採為新版內建提示。已存提示原樣保留，可在「對話設定」按「還原內建提示」再儲存。以上為本次樣本，不能保證每次皆符合。

## 匯入與錯誤處理

兩款新增模型逐檔對照 Hugging Face 的固定版本、大小及 SHA-256，合計 39,873,717,792 bytes。[來源與授權](../../../THIRD_PARTY_LICENSES.md#032-驗收用模型)。共用庫維持原結構，新增兩筆，未下載 mmproj。三片張量數為 0、118、764，第一片只有中繼資料。

- 實際用 Windows 選檔視窗選 Qwen4 第一片，在已登記的模型庫內只顯示一筆。[三片、總大小與指紋](shards.png) · [720 × 520](minimum.png) · [檢查紀錄](import.json)
- 在隔離目錄放第一片的副本，第二片先缺少再放入損毀的檔頭。兩次均指出 00002，未啟動引擎。[缺片](missing.png) · [損毀](broken.png)
- [Rust 測試](../../../src-tauri/src/engines/catalog/shard_tests.rs)另涵蓋大小錯誤、混入不同組、片號不符、選錯第一片、同尺寸修改一個位元組以及缺少雜湊。只動隔離測試檔。沒有可信來源雜湊的手選組，首次匯入的辨識限制見[安全說明](../../../SECURITY.md)。

## 備份、測試及打包

[備份測試](../../../src-tauri/src/backup/tests.rs)模擬十個日期，穿插還原並追加連續五次還原。每次核對最新 7 份每日與 3 份還原前備份，還原最近一份可取回先前聊天。兩組損毀的新備份都無法取代可用的舊備份。SQLite FULL 模擬通過，實體磁碟填滿未測。

- Start.cmd、[桌面回歸](desktop.json)、vue-tsc、Vitest 14/14、cargo check --locked、cargo test --locked --lib -- --include-ignored 44/44、Build.cmd 通過。
- Windows x64 NSIS 未簽章安裝檔 `src-tauri\target\release\bundle\nsis\NexaForge AI_0.3.2_x64-setup.exe`，4,437,847 bytes，SHA-256 `a80625a0323c641f23ccb0b199cc72682b6d338fad5d9398bcaf06f531446e52`。
- 已直接開啟 release 執行檔並重開驗證。0.3.2 安裝與覆蓋升級未測，需另獲使用者同意。[提交交接](../../development/VERSION-0.3.2.md)
