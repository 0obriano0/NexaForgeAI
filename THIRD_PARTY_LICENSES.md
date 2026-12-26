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
| 本機 HTTP、Windows 程序、雜湊、敏感資訊遮蔽 | [reqwest](https://crates.io/crates/reqwest)、[windows-sys](https://crates.io/crates/windows-sys)、[sha2](https://crates.io/crates/sha2)、[regex](https://crates.io/crates/regex) | MIT 或 Apache-2.0 |
| Markdown 與型別 | [markdown-it](https://github.com/markdown-it/markdown-it)、[@types/markdown-it](https://www.npmjs.com/package/@types/markdown-it) | MIT |
| 離線 PDF 與 DOCX 文字擷取 | [lopdf](https://crates.io/crates/lopdf)、[quick-xml](https://crates.io/crates/quick-xml)、[zip](https://crates.io/crates/zip) | MIT |

## 本機另備，不隨安裝檔散布

- [llama.cpp b13368](https://github.com/ggml-org/llama.cpp/releases/tag/b13368) 為 [MIT](https://github.com/ggml-org/llama.cpp/blob/b13368/LICENSE)。配套的 NVIDIA CUDA 13.5 執行階段依 [NVIDIA 授權](https://docs.nvidia.com/cuda/eula/index.html) 使用，其他元件依官方套件隨附聲明。
- 共用庫測試模型 ID 為 `qwen2.5-0.5b-instruct-q8_0`，來自 [Qwen 官方 GGUF](https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF/blob/9217f5db79a29953eb74d5343926648285ec7e67/qwen2.5-0.5b-instruct-q8_0.gguf)，[Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0)，允許商用，重新散布須依條款保留授權及適用聲明。

### 0.3.0 驗收用模型

兩款檔案採 [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0)，可商用，重新散布須遵循條款。兩者皆留在共用模型庫。模型與量化發布日可能不同，見 [Qwen 發布紀錄](https://github.com/QwenLM/Qwen3)。

- [Qwen3-8B Q4_K_M](https://huggingface.co/Qwen/Qwen3-8B-GGUF/blob/7c41481f57cb95916b40956ab2f0b139b296d974/Qwen3-8B-Q4_K_M.gguf) · 原模型公告 2025-04-29，官方 GGUF 2025-05-03 · 5027783488 bytes · SHA-256 `d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785`
- [Qwen3-30B-A3B-Instruct-2507 Q4_K_M](https://huggingface.co/unsloth/Qwen3-30B-A3B-Instruct-2507-GGUF/blob/eea7b2be5805a5f151f8847ede8e5f9a9284bf77/Qwen3-30B-A3B-Instruct-2507-Q4_K_M.gguf) · 原模型公告 2025-07-30，Unsloth GGUF 2025-07-29 · 18556686752 bytes · SHA-256 `6c997b8af17debdfb01d890214400ccbab00db6acc0ba8da5de1cc906c4774d0`

### 0.3.2 驗收用模型

兩款來源均標示 [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0)，模型留於共用庫，未下載 mmproj。各檔大小和實測 SHA-256 見以下驗收資料的 model.parts。

- `gemma-4-12b-it-qat-q4_0` · [Google Gemma 4 12B IT QAT Q4_0](https://huggingface.co/google/gemma-4-12B-it-qat-q4_0-gguf/tree/29d097773436b69ff9feafd636ab4cf873786537) · [單檔](docs/testing/0.3.2/gemma.json)
- `qwen4-35b-a3b-q4_k_m` · [ggml-org Qwen4 35B A3B Q4_K_M](https://huggingface.co/ggml-org/Qwen4-35B-A3B-GGUF/tree/3491e7cd686ae33d406931faf76db98fc6cb9c06) · [三片](docs/testing/0.3.2/q4.json)

本專案自製 N 圖標，製作腳本見 [make-icon.ps1](scripts/make-icon.ps1)。目前 lucide-vue-next 0.577.0 的 npm 安裝訊息已標示棄用，後續維護時應驗證同專案的 @lucide/vue。此版尚未進行正式對外發布的完整授權稽核。

## 0.4.0 商店

- Windows HTTPS 使用 [native-tls](https://crates.io/crates/native-tls) 和 [hyper-tls](https://crates.io/crates/hyper-tls)（MIT 或 Apache-2.0）、[tokio-native-tls](https://crates.io/crates/tokio-native-tls) 和 [schannel](https://crates.io/crates/schannel)（MIT）。模型資料來自 [Hugging Face Hub](https://huggingface.co/docs/hub/en/api)。[內建快照](src-tauri/src/store/recommended.json)保留來源、版本及檔案指紋，介紹由專案撰寫。
- [Qwen 官方 Qwen3 0.6B Q8_0](https://huggingface.co/Qwen/Qwen3-0.6B-GGUF/blob/23749fefcc72300e3a2ad315e1317431b06b590a/Qwen3-0.6B-Q8_0.gguf) 採 [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0)。實測模型留在共用庫，不隨應用程式散布。

## 0.4.1 下載驗收

[Qwen 原廠模型](https://huggingface.co/Qwen/Qwen3.5-9B)和 [Unsloth Qwen3.5-9B Q4_K_M 轉檔](https://huggingface.co/unsloth/Qwen3.5-9B-GGUF/blob/3885219b6810b007914f3a7950a8d1b469d598a5/Qwen3.5-9B-Q4_K_M.gguf)均標示 Apache-2.0。實際下載的對話 GGUF 留在共用庫，未下載 mmproj，不隨應用程式散布。[模型 ID、固定版本、大小與指紋](docs/testing/0.4.1/model.json)

## 0.5.0 文件擷取

直接使用的 lopdf、zip、quick-xml 見上表。依本機 Cargo 套件清單核對本版新增的間接套件，來源為 crates.io，版本與校驗碼見 [Cargo.lock](src-tauri/Cargo.lock)。

- MIT 或 Apache-2.0 包括 aes、arbitrary、block-padding、cbc、cipher、core_detect、cpubits、derive_arbitrary、ecb、inout、md-5、multiversion_no_op、rangemap、simdutf8、stringprep、unicode-bidi、weezl。
- nom 採 MIT。tinyvec 可選 Zlib、Apache-2.0 或 MIT。
- alloc-no-stdlib、alloc-stdlib 採 BSD-3-Clause。brotli-decompressor 標為 BSD-3-Clause/MIT。
- encoding_rs 除 Apache-2.0 或 MIT 另含 BSD-3-Clause。unicode-normalization 和 unicode-properties 除 MIT 或 Apache-2.0 另含 Unicode-3.0。

此版沒有新增要隨程式分發的模型。Python、Windows PowerShell、npm、Cargo 執行檢查時使用本機已安裝的命令工具。

## v0.6.0 本機創作工作室

只由使用者選擇安裝。Windows 安裝檔不打包 Python、ComfyUI、第三方節點或模型。軟體以獨立程序及本機 API 溝通，模型以[固定來源、檔名、大小及 SHA-256 清單](src-tauri/studio/catalog.json)為準。

- [ComfyUI NVIDIA Portable 0.50.0](https://github.com/Comfy-Org/ComfyUI/releases/tag/v0.50.0) 與[前端](https://github.com/Comfy-Org/ComfyUI_frontend)依 GPL-3.0。使用者直接自官方取用。保留著作權與授權聲明，若改作或再散布須按[授權](https://www.gnu.org/licenses/gpl-3.0.html)提供相應原始碼及必要的建置安裝資訊，不能只附安裝包。本機使用既有 [7-Zip](https://www.7-zip.org/license.txt) 解壓。
- [專用 Python](https://docs.python.org/3.13/license.html) 與[實際套件清單](docs/testing/0.6.0/runtime-licenses.md)獨立安裝。[PyTorch](https://github.com/pytorch/pytorch/blob/main/LICENSE) 保留各組件授權，[NVIDIA CUDA](https://docs.nvidia.com/cuda/eula/index.html) 依 NVIDIA 條款，未安裝驅動或重散布工具組。PyAV 19.0.2 依 BSD-3-Clause。實測 avcodec 回報 LGPL v3 or later，含 libx264 的建置另按 [FFmpeg 授權說明](https://ffmpeg.org/legal.html)與 [x264](https://www.videolan.org/developers/x264.html) 的 GPL 條件檢視，不把編碼器併入安裝檔。商用發行影片前需另核實當地 AVC 專利及發行條件。
- [FLUX.2 klein 4B](https://huggingface.co/black-forest-labs/FLUX.2-klein-4B) 及其 [Comfy-Org 版本](https://huggingface.co/Comfy-Org/Flux-2-Klein-4B)、[Qwen3 4B](https://huggingface.co/Qwen/Qwen3-4B) 與 VAE 採 Apache-2.0。共用識別碼為 `flux-2-klein-4b`、`qwen-3-4b`、`flux2-vae`。
- [Wan 2.2 TI2V 5B](https://huggingface.co/Wan-AI/Wan2.2-TI2V-5B)、[UMT5 XXL](https://huggingface.co/google/umt5-xxl)、[Comfy-Org 權重與 VAE](https://huggingface.co/Comfy-Org/Wan-2.2) 採 Apache-2.0。識別碼為 `wan2.2-ti2v-5b-fp16`、`umt5-xxl-fp8-e4m3fn-scaled`、`wan2.2-vae`。Apache-2.0 再散布須保留授權、著作權與適用的 NOTICE，標明修改。
- [TRELLIS.2](https://huggingface.co/microsoft/TRELLIS.2-4B) 的 [Comfy-Org 轉檔](https://huggingface.co/Comfy-Org/TRELLIS.2)主模型 `trellis-2-int8-convrot`、`trellis-2-shape-vae-bf16` 和 `trellis-2-texture-vae-bf16` 採 MIT，保留授權及著作權。影像編碼器 `dino-v3-vit-l` 適用 [Meta DINOv3 條款](https://github.com/facebookresearch/dinov3/blob/main/LICENSE.md)，使用者已同意本次使用。遵守用途與貿易限制、再散布附約及研究發表致謝。未取用 MoGe、Pixal3D、額外去背模型或騰訊權重。

## 0.7.0 本機驗收權重

以下均為 Apache-2.0，允許商用。權重留在共用模型庫，不隨安裝檔發布。若另行散布須保留適用的授權、歸屬及 NOTICE，修改時標示變更。逐檔來源、固定修訂、大小、相依項與 SHA-256 見[下載登記](docs/testing/0.7.0/downloads.json)。

- [Google Gemma 4 12B QAT](https://huggingface.co/google/gemma-4-12B-it-qat-q4_0-gguf) 的官方視覺投影檔，搭配原有文字模型。
- [Wan 2.2 I2V A14B](https://huggingface.co/Wan-AI/Wan2.2-I2V-A14B) 的高、低噪聲權重、Wan 2.1 VAE 及 [LightX2V](https://huggingface.co/lightx2v/Wan2.2-Lightning) 對應加速權重，採 [Comfy-Org 版本](https://huggingface.co/Comfy-Org/Wan-2.2)，共用既有 UMT5。
- [Qwen Image Edit 2511](https://huggingface.co/Qwen/Qwen-Image-Edit-2511) 的 [FP8 混合權重](https://huggingface.co/Comfy-Org/Qwen-Image-Edit)，搭配 [Qwen2.5 VL 與 VAE](https://huggingface.co/Comfy-Org/Qwen-Image)。沿用獨立 ComfyUI，沒有新增節點或散布其程式碼。
