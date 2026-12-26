# 桌面架構

Vue 3 + TypeScript + Vite，以 Vue Router 雜湊路由切頁，Pinia 管理共享狀態。Tailwind CSS 與 CSS 變數統一版面，Lucide Vue 提供圖示，ECharts 繪製實測歷史。Tauri 2 封裝本機前端，Rust 管理系統取樣及 SQLite。部署版無須 Node、Python 或網路即可使用 Phase 1 功能。

## Phase 1 介面契約

- 前端 src/api/ 封裝 invoke。Rust src-tauri/src/lib.rs 註冊下列非同步命令，阻塞工作交給背景執行緒。失敗回傳繁中錯誤字串，記錄不含敏感值的診斷。前端分開處理設定與硬體錯誤。
- hardware_snapshot() → Snapshot。每次回傳一筆，時間由前端收到時記為毫秒。所有欄位都存在，讀不到為 null，磁碟沒有資料則空陣列。單位為百分比 0–100、GiB、攝氏度。以下是 JSON 對應的 TypeScript 形狀。

```ts
type Snapshot = {
  cpuName: string|null, cores: number|null, threads: number|null, cpuUsage: number|null,
  gpuName: string|null, gpuUsage: number|null, gpuTemp: number|null,
  vramTotal: number|null, vramFree: number|null, ramTotal: number|null, ramFree: number|null,
  os: string|null, cuda: boolean|null, vulkan: boolean|null,
  disks: {drive:string, free:number, total:number}[]
}
type Settings = { interval: 1|2|5, modelDir: string, cacheDir: string, collapsed: boolean }
```

- load_settings() → Settings。save_settings({settings: Settings}) → 寫入後的 Settings。初始每 2 秒，優先 E:\AI-Models 和 E:\NexaForgeData\cache，沒有 E 時選其他非系統固定磁碟或留空，導覽展開。保留既有設定，SQLite 以版本化交易升級。
- default_model_dir() 取得 Rust 依磁碟計算的預設模型位置。choose_folder({current}) 開啟有父視窗的原生目錄選擇器，取消回傳 null。兩者只供表單帶入，儲存時才驗證並寫入。
- Pinia 的 useStudioStore（src/stores/studio.ts）提供 snapshot、settings（未取得時 null）、history（{time:number, data:Snapshot}[]，最多 5 分鐘）、hardwareError、settingsError（空字串代表無）、saving、refreshing、start()、stop()、refresh()、save(settings): Promise<boolean>。輪詢不重疊，失敗清除即時值、保留有時間的歷史。停止後不再排程。

## 實作與限制

前端 src/main.ts 掛載路由，src/App.vue 管理殼層。src/pages/ 放頁面，src/components/HistoryChart.vue 管理圖表生命週期。讀取時保留暫時離線的舊路徑。儲存時檢查絕對路徑、本機磁碟與最近的既有上層目錄，不建立目錄、不搬檔、不保證後續寫入權限。正式設定在 `%LOCALAPPDATA%\studio.nexaforge.desktop\settings.sqlite3`。

Tauri 啟動先註冊 single-instance，由第一個程序還原、顯示與聚焦主視窗。開發腳本另用工作階段內的互斥鎖避免重開 Vite。自動驗證使用獨立應用程式識別碼與 `studio.nexaforge.desktop.smoke\smoke-tests` 資料夾，避免喚回一般視窗。

src-tauri/src/hardware.rs 用 Windows GetSystemTimes 的取樣差計算忙碌比例，多處理器群組回報無法取得。sysinfo 讀取 CPU 型號、記憶體及作業系統，固定磁碟使用 GetDiskFreeSpaceExW。GPU 獨立執行緒等待上限 750 毫秒，整次取樣上限 4 秒。使用系統目錄的 NVML 讀第一張 NVIDIA 卡，欠缺時退回 Vulkan 實體裝置或 PCI 顯示卡名稱。CUDA 以驅動初始化及裝置數檢查，Vulkan 以實體 GPU 列舉檢查。此處只驗驅動辨識，未跑推理。

## 本地推理 0.2.0

- 前端單一 Pinia store 接收 engine_info、model_list、engine_status 與 engine_logs。選取以 model_list 或 pick_gguf 返回的本機路徑為識別。engine_start 從後端重新核對清單、雜湊、即時可用 VRAM 及官方檔案。engine_stop 只回收本程式的子程序。engine_ask 回傳單次文字與伺服器的生成速率。
- 只匯入官方 Windows CUDA 13.5 b13368 解壓目錄。engine_import 驗證所有 DLL 與伺服器後記住位置。預設從本機的 NexaForgeData/engines/llama.cpp/b13368 探測，使用者另選位置優先。手選 GGUF 只供本次使用，不搬檔。正式設定與測試設定分開。
- 模型檢查、啟動、請求與日誌讀取使用背景執行緒。啟停序列化，測試訊息不阻塞停止。推理只經 Rust 存取 127.0.0.1，無需網路或 Python。

## 本機對話 0.3.0

- Pinia 的 useChats 管理目前聊天、各聊天草稿及樹狀清單。模型與提示各自從當前節點往上解析。節點儲存 parent、model、prompt、thinking，SQLite 交易拒絕循環，刪除前要求確認，子節點提升一層。
- conversations.rs 透過 Tauri Channel 傳送階段與增量。先以交易新增問題與待答列，再按通道分批落盤。chat.rs 啟動時將未完列轉為中斷，保留已寫入文字。續寫沿用末列，僅傳正式歷史，不回送思考。若完全沒有正文，使用原問題關閉思考重試。
- runtime/stream.rs 解碼 SSE，分開處理 reasoning_content、reasoning 與 content。關閉上下文平移，超長時報錯。使用排他鎖讓模型啟動、測試與聊天互斥，模型、上下文或分載變更時於送出時重載。
- catalog.rs 有界讀取 GGUF 的 block_count 及聊天範本 enable_thinking。混合載入以 GPU 層數切分，仍檢查 CUDA 緩衝區與非零 GPU 層數。記憶體預估按量化檔大小、層數比例與上下文計算，快取與各層實際大小依模型而異。

## 0.3.1 分載與備份

- 從 GGUF 架構與 expert_count 辨識 MoE。一般模型繼續使用原來的全 GPU 或整層分載。MoE 自動模式在切換引擎後以最新可用 VRAM 重新計算，保留 1.5 GiB，盡量少移動專家。優先用 --n-gpu-layers all 和 --n-cpu-moe N。N 為 0 時不加後者。驗證 CUDA0、完整層數及逐層 CPU 專家張量證據，包含 CUDA_Host。
- src/chats.ts 與 engines/mod.rs 依權重大小、層數、專家比例與上下文估算記憶體。專家權重占比以 91% 估算，另預留系統記憶體緩衝。這是本機 30B 的近似值。實機數據見[比較](docs/testing/0.3.1/README.md)。
- 以本機日期判斷每日備份。SQLite Backup API 將完整資料寫到暫存檔，驗證後才發佈。還原與變更聊天互斥。先驗證選定備份的獨立副本，再備份目前庫，經 SQLite 交易還原，重新讀取節點及偏好。啟動錯誤會留在畫面，備份失敗不阻止使用。
- 匯出使用 Tauri 原生儲存視窗，只讀指定聊天，勾選後才寫入思考。備份與匯出均不包含模型檔案。

## 0.3.2 分片與備份輪替

- catalog/gguf.rs 有界讀取每片的中繼資料與張量目錄，支援不含權重的第一片。catalog.rs 依同目錄的標準分片檔名及 split 欄位核對編號、總片數、張量數、名稱與大小。models.json 維持 schemaVersion 1，同筆 files 依序列出 role 為 model 的分片。啟動逐片核對指紋，只把第一片路徑交給 llama.cpp。手選檔案的信任邊界見[安全說明](SECURITY.md)。
- Qwen4exp 從張量位移計算專家占用。只在確認 IQ4_NL 的逐層查表張量尺寸後，才自常駐預估扣除該區，b13368 採 lazy-mode auto。快取可能隨使用增加。雜湊前後各檢查一次可用記憶體，另預留 4 GiB RAM、1.5 GiB VRAM。Qwen3 保留原估法。
- 備份以檔名後綴分組。先驗證兩組可用快照，再輪替各組過量項目，避免損毀的新檔取代可用舊檔。

## 後續邊界

Python FastAPI 僅供需要它的擴充服務，版本待相容性驗證。後續模型、任務沿用 SQLite 遷移管理。

## 0.4.0 模型商店

[商店頁](src/pages/StorePage.vue)透過 [Pinia](src/stores/store.ts) 維護下載狀態，並以[本機估算](src/storeFit.ts)排列同一模型的壓縮版本。搜尋、確認與下載共用[資料合約](src/api/store.ts)。可用記憶體會隨負載變化，估算不取代推理引擎啟動檢查。

[Rust 商店](src-tauri/src/store.rs)將[內建快照](src-tauri/src/store/recommended.json)及公開搜尋資料與本機清單依分片大小和 SHA-256 比對。[佇列](src-tauri/src/store/queue.rs)以單一工作執行緒依序處理，將確認的版本與任務保存在應用程式資料目錄的 `store.sqlite3`。重開從實際檔案長度復原，等使用者續傳。[檔案層](src-tauri/src/store/disk.rs)先驗證暫存檔，整組改名後再鎖檔核對，最後以原子替換更新清單。若清單尚未寫入就意外關閉，依目錄識別資料復原。連線與本機權限見[安全說明](SECURITY.md#模型商店)。

## 0.4.2 商店評估與取消下載

[推薦計算](src/storeFit.ts)使用整機容量及模型負載估算，推薦排序優先選可在保留顯示記憶體總量 37.5%（至少 1.5 GiB）後完整放入 GPU 的 Q4 以上版本。沒有符合的版本時沿用原排序，避免僅因增加餘量就降到 Q4 以下。實際執行評估保留原有顯示記憶體 1.5 GiB 與系統記憶體 2 GiB，另計按需載入的餘量。即時占用更新說明，不參與排序。額外的硬碟下載檢查仍以當下實際可用量與排隊工作為準。

[開發查詢工具](scripts/probe-b13368.ps1)先核對固定引擎檔案，再以 MSVC 查詢同版 llama.dll 匯出的 llama_arch_all 與 llama_arch_name。移除未知項目後產生[架構清單](src-tauri/src/engines/b13368-architectures.txt)。商店比對本機執行檔、伺服器實作與 llama.dll 的 SHA-256。無法核對時標未確認，另保留非對話用途的阻擋。架構支援無法保證每個檔案都能正常載入，啟動前仍需完整驗證。

佇列先寫入取消狀態，使用者當次明確選擇的清除意圖僅存在記憶體。若下載中的檔案仍開著，等工作執行緒釋放後才清理。已取消項目有清除錯誤時，`store_action` 的 `retry` 僅重新核對來源與大小。`clear` 限已確認有片段、沒有錯誤且未安裝的已取消項目，仍須再次驗證各檔。重啟時重新計算可清除的片段大小，未執行的清除意圖不會自動重播。[所有權檢查](src-tauri/src/store/disk/ownership.rs)

## 離線檔案工作

選檔與拖放由 Rust 接收，前端只消費已選資料。[文字擷取](src-tauri/src/documents.rs)由程式本機處理，不需 Python。聊天重產與編輯以同層分支保存，舊訊息不改寫。

[Agent](src-tauri/src/agent.rs)用另一個 agent.sqlite3 保存步驟與變更前後版本。常駐權限只在記憶體中持有，授權綁定 Windows 目錄身分。執行緒透過停止旗標中止，舊任務的回呼不能改到新任務。對既有檔案只能改已完整讀到的 UTF-8 內容。查詢與全文分開處理。[全文分析](src-tauri/src/agent/reading.rs)以可讀的文字為單位，按原檔行號及 UTF-8 位元組分段。遇到推理容量不足會再拆小。每段完成與未處理範圍由 Rust 記錄。彙整過長會保留各段結果並提示。CSV 逐行比對適用於列順序一致的兩份表格，不推定關聯鍵。

[局部修改](src-tauri/src/patches.rs)在完整原文上定位區段，只將相關行提供給模型。每個替換都須比對範圍、行號及唯一原文。原始換行和其餘位元組由 Rust 保留。[寫入與還原](src-tauri/src/agent/edits.rs)按檔案合併連續的變更紀錄，先比對全部目標，寫回前再核對。原始版視為已完成，最終版才可還原，第三種內容一律不覆蓋。跨檔寫入逐檔進行，部分失敗時保留清單並允許重試。沿用既有任務記錄，缺少的新欄位使用空值，沒有 SQLite 結構升級。

[執行器](src-tauri/src/runner.rs)逐一解析支援的參數，不把使用者的字串拼接成 Shell 命令。子程序先暫停，加入 Windows Job Object 後才繼續，逾時、取消及正常結束均終止餘下子程序。驗證與限制見[階段 4](docs/testing/0.5.0/stage-4.md)和[安全說明](SECURITY.md#檔案與-agent)。

## 私人知識庫

[匯入](src-tauri/src/knowledge/ingest.rs)以資料夾或單檔為授權單位。knowledge.sqlite3 獨立保存來源與索引，不寫回原始文件。「增量更新」仍需走訪來源及核對 SHA-256，只重新擷取和建立有變更的文件索引。讀取失敗會警告並保留舊索引。可確認已移除的來源檔會從索引移除，不會刪除原檔。

[檢索](src-tauri/src/knowledge/index.rs)以中文相鄰雙字和英數詞計算命中詞數與詞頻。選擇這個方式是為了離線立即使用，避免再占用顯示記憶體和切換推理模型。未下載 Embedding 模型。清單以庫識別碼隔離。每次取最多三段、總共不超過 1,600 字；關鍵字沒對上時可能漏掉同義說法。沒有命中直接回覆不知道，有命中仍須核對模型回答與來源。

[聊天](src-tauri/src/conversations.rs)使用選庫當輪的問題與來源，只在續寫時再帶入上次未完回答。聊天結構 v3 在訊息上保存當時的來源節錄，重開後可查看，無需原檔仍在線。v1、v2 升級前以 SQLite 快照建立並核對 before 備份，失敗則停止升級。舊備份還原時會先在暫存資料庫升級，確認有效再套用。

## 本機創作工作室

Vue 使用 Rust 核發的作品編號選來源。Rust 負責檢查輸入、固定路徑、磁碟預留及權重 SHA-256。各工作先保存排隊紀錄，單工消費佇列。聊天與創作共用 GPU 鎖；取得後才停止本程式的 llama.cpp，下一次訊息會自行載入指定聊天模型。CPU 接片及軟體渲染轉台影片不必先關聊天。提示改寫沿用本機文字推理，結果只進預覽。

每項生成有獨立 Windows Job Object。父程序固定本機 Python 與引擎入口，透過管線交付內建的 Python 用戶端。ComfyUI 只透過回環 HTTP 與 WebSocket 溝通。每次冷啟動讓取消、切換與離開程式可回收整組程序，代價是每張圖也要重新載入。網頁無法提供節點圖。圖片轉影片與接片輸出 1024 × 576，轉台 512 × 288、16 fps、無聲，從 81 幀取前 80 幀。接片只接受原始影片與轉台片段。原生 TRELLIS.2 流程先生成結構、幾何及材質，減面後展 UV 並烘焙顏色。白底前景用邊界連通區處理，複雜背景及透明物體容易出錯。WebGL 供互動預覽，轉台則讀相同 GLB 經 CPU 三角形光柵化輸出。

作品與設定分開。媒體及每件作品的 JSON 放在 E 槽 creations，驗收另用 creations-smoke。先產出工作檔，通過結束檢查才發布。新開程式不會自動重跑中斷任務。聊天資料庫不需升級。[安全邊界](SECURITY.md) · [權重與來源](src-tauri/studio/catalog.json)

## 本機團隊與交付

團隊控制器在 Rust 端處理三個指令 `team_create`、`team_list`、`team_action`。獨立的 `team.sqlite3` 保存步驟、來源、修改、提問與使用者核准的選擇。SQLite 交易同時建立 `chats.sqlite3` 的聊天節點。一般聊天還原先在暫存映像保留原團隊節點，舊備份不存在的父層回到頂層，若編號衝突則拒絕還原。既有聊天 schema 不變。

- 單隊最多 16 件工作，至多 8 層，最多 64 組。每次手動啟動只排一件工作，不自動重跑。暫停、停止或恢復中斷會扣回進行中的計次。手動重做不封頂，上游換稿會清掉相依工作的舊計數，改選同鏡另一張圖只重算該段影片與接片。每次有一次自動回問主聊天機會，之後交還使用者。同一隊一次只允許一件進行中，跨隊使用有界排隊，相同模型可提前一次。文字工作沿用既有推理程序，工作室仍以獨立程序執行，任務結束回收顯示記憶體。
- 主聊天先規劃，使用者核准才會排入第一步。後續步驟只接收已核准的成果。手動修改與重跑留下歷史，單鏡重做只讓對應影片及接片失效。恢復時不替使用者重新送出中斷的工作。
- `director.rs` 以通用說明要求設定表與四鏡 JSON，僅容許指定的欄名別字，提示詞值不自動翻譯。圖片以兩個獨立 VAE 編碼依序餵入 ReferenceLatent，逐鏡保留兩張候選圖和來源 ID。影片每段 80 幀、16 fps，沿用工作室接片。手動看圖只取得本次回答，採獨立短期程序，結束後下次聊天依設定重新載入。

### 分鏡核對與中斷

團隊紀錄沿用 SQLite 中的 JSON。舊步驟缺少核對欄位時視為沒有報告。分鏡交付前另外呼叫同一台電腦上的文字模型，對照原故事、設定與四鏡的中英文文字。Rust 驗證回傳欄位與鏡號，補上明示年齡、缺欄和鏡次密度檢查。報告連同對應草稿儲存，不進入製圖提示。報告失敗仍保留原稿。檢查中的草稿若中斷，恢復後回到審核。重做紀錄每步最多保留最近 20 筆，作品仍由工作室保存。
