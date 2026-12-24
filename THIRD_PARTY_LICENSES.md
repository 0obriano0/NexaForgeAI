# 第三方來源與授權

直接依賴依套件版本及其 LICENSE 核對，版本以 package-lock.json 與 Cargo.lock 為準。發布前補核轉遞依賴。未內含推理引擎、模型或第三方產品素材。

| 用途 | 來源 | 授權 |
|---|---|---|
| 介面 | [Vue](https://github.com/vuejs/core)、[Pinia](https://github.com/vuejs/pinia)、[Vue Router](https://github.com/vuejs/router)、[Tailwind](https://github.com/tailwindlabs/tailwindcss) | MIT |
| 建置 | [Vite](https://github.com/vitejs/vite)、[Vue Language Tools](https://github.com/vuejs/language-tools) | MIT |
| 語言與圖表 | [TypeScript](https://github.com/microsoft/TypeScript)、[ECharts](https://github.com/apache/echarts) | Apache-2.0 |
| 圖示 | [Lucide](https://github.com/lucide-icons/lucide) | ISC，含 Feather 的 MIT 聲明 |
| 桌面與 CLI | [Tauri](https://github.com/tauri-apps/tauri) | MIT 或 Apache-2.0 |
| 單一執行個體與原生資料夾對話框 | Tauri 官方 [single-instance 2.5.5](https://github.com/tauri-apps/plugins-workspace/tree/v2/plugins/single-instance)、[dialog 2.9.0](https://github.com/tauri-apps/plugins-workspace/tree/v2/plugins/dialog) | MIT 或 Apache-2.0 |
| 資料庫 | [rusqlite](https://github.com/rusqlite/rusqlite)、[SQLite](https://sqlite.org/copyright.html) | MIT、公共領域 |
| 安裝工具 | [NSIS](https://nsis.sourceforge.io/License) | zlib/libpng 等，依元件而定 |
| 系統資料 | [sysinfo](https://github.com/GuillaumeGomez/sysinfo)、[libloading](https://github.com/nagisa/rust_libloading) | MIT、ISC |
| 序列化 | [Serde](https://github.com/serde-rs/serde)、[serde_json](https://github.com/serde-rs/json) | MIT 或 Apache-2.0 |
| 測試及型別 | [Vitest](https://github.com/vitest-dev/vitest)、[Playwright Core](https://github.com/microsoft/playwright)、[Node 型別](https://github.com/DefinitelyTyped/DefinitelyTyped) | MIT、Apache-2.0、MIT |
| 作業系統提供 | [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/)、[NVIDIA 驅動與 NVML](https://developer.nvidia.com/management-library-nvml)、[Vulkan Loader](https://github.com/KhronosGroup/Vulkan-Loader) | 依本機安裝版本的原廠條款，未重新散布這些執行環境 |

本專案自製 N 圖標，製作腳本見 [make-icon.ps1](scripts/make-icon.ps1)。目前 lucide-vue-next 0.577.0 的 npm 安裝訊息已標示棄用，後續維護時應驗證同專案的 @lucide/vue。此版尚未進行正式對外發布的完整授權稽核。
