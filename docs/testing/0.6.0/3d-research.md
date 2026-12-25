# v0.6.0 本機單圖轉 3D 網格

## 最終選型

使用者同意 DINOv3 條款後，選定 TRELLIS.2 原生路徑。已完成帶貼圖的 GLB 和轉台，未下載騰訊模型。見[實機紀錄](README.md)與[使用條款](../../../THIRD_PARTY_LICENSES.md)。以下為下載前的候選比較。

## 前期評估

**初步建議先驗 Hunyuan3D 2.1 Shape。** ComfyUI 有完整的原生單圖轉 GLB 範本，影像編碼器、形狀模型及 VAE 藏在同一個公開 safetensors。騰訊原版公布約 10 GB VRAM 可做 shape，Windows 16 GB 有合理的驗收空間。若 2.1 遇到記憶體不足，先改用同樣是單檔及原生節點的 2.0 單視角。兩者均可在台灣按條件商用，產品與輸出若涉及歐盟、英國或南韓，改驗 TRELLIS.2。 [ComfyUI 官方流程](https://docs.comfy.org/tutorials/3d/hunyuan3D-2) · [騰訊 2.1 硬體需求](https://github.com/Tencent-Hunyuan/Hunyuan3D-2.1) · [2.1 授權](https://github.com/Tencent-Hunyuan/Hunyuan3D-2.1/blob/main/LICENSE)

**TRELLIS.2 INT8 為商用地域限制較少的原生候選。** 16 GB 優先驗收單圖、512 級、純網格路徑。ComfyUI 0.34.0 已加入核心支援，官方原生實作移除了上游的自訂 CUDA 編譯與非商用 NVIDIA 開發元件。第三方有 RTX 5080 16 GB 上執行原生 INT8 範本的紀錄，該次使用 64 GB 系統 RAM、單張杯子照片，峰值約 11.2 GB VRAM。這是單一外部樣本。Microsoft 原版的 24 GB 門檻適用其參考執行環境。 [ComfyUI 0.34.0 版本說明](https://github.com/Comfy-Org/ComfyUI/releases/tag/v0.34.0) · [ComfyUI 原生實作公告](https://blog.comfy.org/p/trellis2-and-pixal3d-are-now-native) · [Microsoft 原版需求](https://github.com/microsoft/TRELLIS.2#prerequisites) · [第三方 RTX 5080 實測](https://vram16.ullu-egg.com/en/16gb/)

## Hunyuan3D 2.x 的最少模型檔

| 用途 | Hugging Face repo / 檔名 | 放在 ComfyUI | 檔案大小 |
| --- | --- | --- | --- |
| **2.1 單圖首驗** | [Comfy-Org/Hunyuan-3D-2.1 · hunyuan_3d_v2.1.safetensors](https://huggingface.co/Comfy-Org/Hunyuan-3D-2.1/blob/main/hunyuan_3d_v2.1.safetensors) | `models/checkpoints/hunyuan_3d_v2.1.safetensors` | 7.37 GB |
| **2.0 單圖備案** | [Comfy-Org/Hunyuan-3D-2.0 · split_files/hunyuan3d-dit-v2_fp16.safetensors](https://huggingface.co/Comfy-Org/Hunyuan-3D-2.0/blob/main/split_files/hunyuan3d-dit-v2_fp16.safetensors) | `models/checkpoints/`，載入器選實際檔名 | 4.93 GB |
| 2.0 多視角備選 | [Comfy-Org/Hunyuan-3D-2.0 · split_files/hunyuan3d-dit-v2-mv-turbo_fp16.safetensors](https://huggingface.co/Comfy-Org/Hunyuan-3D-2.0/blob/main/split_files/hunyuan3d-dit-v2-mv-turbo_fp16.safetensors) | `models/checkpoints/`，載入器選實際檔名 | 4.93 GB |

2.1 公開檔案頁的 SHA-256 為 `5f21e98a6cb99b13b5e224abaee33929570fff7af2b6a0060001559a04ba9d72`。官方範本舊註解的 `Comfy-Org/hunyuan3D_2.1_repackaged` 是舊 repo 名稱，檔案目前可由上表的 repo 核對。2.0 的官方教學亦指向騰訊各子目錄中通稱 `model.fp16.safetensors` 的檔案，實作可固定使用上表的 Comfy-Org 打包，以免把單視角與多視角模型混用。公開檔案頁提供下載，未見登入同意頁。此輪只核對公開中繼資料。 [2.1 官方範本 JSON](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/3d_hunyuan3d-v2.1.json) · [2.0 打包檔案樹](https://huggingface.co/Comfy-Org/Hunyuan-3D-2.0/tree/main/split_files) · [ComfyUI 官方流程](https://docs.comfy.org/tutorials/3d/hunyuan3D-2)

**原生節點資料流。** 單圖走 `LoadImage`，checkpoint 由 `ImageOnlyCheckpointLoader` 拆出 MODEL、CLIP_VISION、VAE。影像經 `CLIPVisionEncode` 與 `Hunyuan3Dv2Conditioning`，再進採樣、`VAEDecodeHunyuan3D`、`VoxelToMesh` 與 `SaveGLB`。模型目錄只需表中一檔，影像編碼器無須另抓。使用已裁好、背景簡潔的自建樣本。可先保留範本的 256 解碼解析度，輸出位置以本地作業的實際回傳與 `filename_prefix` 為準。教學寫 `output/mesh`，目前 2.1 範本使用 `3d/ComfyUI` 前綴。騰訊參考實作公布 2.0 shape 約 6 GB、2.1 shape 約 10 GB VRAM，兩者在 NexaForge 的實際峰值未測。 [2.1 官方範本](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/3d_hunyuan3d-v2.1.json) · [2.0 騰訊原版](https://github.com/Tencent-Hunyuan/Hunyuan3D-2) · [2.1 騰訊原版](https://github.com/Tencent-Hunyuan/Hunyuan3D-2.1)

**商用條件。** 2.0、2.1 各依其 Tencent Hunyuan 3D Community License。歐盟、英國、南韓在授權地域之外，限制涵蓋權重、輸出及結果的使用、散布和展示。各版發布時，若授權人所有產品與服務在前一個月的合計月活超過 100 萬，需取得騰訊額外授權。須遵守 AUP、其他模型訓練限制與適用的散布義務。對第三方整合或提供功能時，檢查第 3 節的授權文本、Notice、實際供應者揭露與不背書聲明。文件頁可匿名取得與使用者須遵循模型條款是兩件事。 [2.0 官方授權](https://github.com/Tencent-Hunyuan/Hunyuan3D-2/blob/main/LICENSE) · [2.1 官方授權](https://github.com/Tencent-Hunyuan/Hunyuan3D-2.1/blob/main/LICENSE)

## TRELLIS.2 最少模型檔

三檔都來自公開的 `Comfy-Org/TRELLIS.2`。Hugging Face 公開 API 標示 `private:false`、`gated:false`。三檔約 7.56 GB 磁碟空間。 [公開 API 與固定 revision](https://huggingface.co/api/models/Comfy-Org/TRELLIS.2) · [Comfy-Org 模型卡](https://huggingface.co/Comfy-Org/TRELLIS.2)

| 用途 | repo 內的確切路徑，亦為 ComfyUI `models/` 下的路徑 | 大小 | 公開 SHA-256 |
| --- | --- | --- | --- |
| INT8 ConvRot 模型 | [diffusion_models/trellis_2_int8_convrot.safetensors](https://huggingface.co/Comfy-Org/TRELLIS.2/blob/main/diffusion_models/trellis_2_int8_convrot.safetensors) | 5.25 GB | `d01952ad137213f6a868f86b6b877026276f84af5eec23069217475a0bad3a31` |
| 結構與形狀 VAE | [vae/trellis_2_shape_vae_bf16.safetensors](https://huggingface.co/Comfy-Org/TRELLIS.2/blob/main/vae/trellis_2_shape_vae_bf16.safetensors) | 1.10 GB | `de0cb4949a76c59ee5c091a995a69bcc8c51d5aeda939f0c641a50d2a72341f4` |
| DINOv3 ViT-L 影像編碼器 | [clip_vision/dino_v3_vit_l.safetensors](https://huggingface.co/Comfy-Org/TRELLIS.2/blob/main/clip_vision/dino_v3_vit_l.safetensors) | 1.21 GB | `5cb785e458de7c460579082418af81f5c62380c181599344bdc60898c63468ee` |

**須裁切官方合併範本，製作單一路徑。** 官方完整範本也列出 Pixal3D、貼圖 VAE 和去背模型。只保留 `LoadImage`、`CLIPVisionLoader`、`Trellis2Conditioning`、INT8 `UNETLoader`、`VAELoader`，再走範本的結構採樣、`VaeDecodeStructureTrellis2`（32 級）、`Trellis2ShapeStage`、512 級形狀採樣與 `VaeDecodeShapeTrellis` 的 MESH 輸出。先驗 `SaveGLB` 直接接 MESH。先用已去背或背景簡單的輸入，避開 BiRefNet、MoGe、貼圖、Pixal3D 分支及 1024／1536 級串接。完整範本的簡化方式已核對原生節點介面，實際執行仍待驗。 [官方教學](https://docs.comfy.org/tutorials/3d/trellis2) · [官方合併範本](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/3d_pixal3d_trellis2_image_to_model.json) · [形狀階段原生節點](https://docs.comfy.org/built-in-nodes/Trellis2ShapeStage) · [解碼器原始碼](https://github.com/Comfy-Org/ComfyUI/blob/master/comfy_extras/nodes_trellis2.py)

**權重授權要分開列。** Microsoft 的 TRELLIS.2 主模型及 VAE 為 MIT。Comfy-Org repo 雖標 MIT，DINOv3 影像編碼器仍按 Meta DINOv3 License，可商用，使用即受條款約束，轉散布須附授權，提交使用研究的出版物須致謝，另須遵循貿易管制及用途限制。Comfy-Org 的 safetensors 可匿名取得。Meta 原始權重下載需登入同意，因此不要讓執行環境直接抓 Meta upstream。 [Microsoft 模型卡](https://huggingface.co/microsoft/TRELLIS.2-4B) · [Meta DINOv3 授權](https://github.com/facebookresearch/dinov3/blob/main/LICENSE.md) · [Meta 原始模型下載說明](https://huggingface.co/facebook/dinov3-vitl16-pretrain-sat493m/discussions/3)

## 此輪暫不選用

| 候選 | 可核對的權重 | 判斷 |
| --- | --- | --- |
| Pixal3D 原生 | [Comfy-Org/Pixal3D](https://huggingface.co/Comfy-Org/Pixal3D) 的 `diffusion_models/pixal3d_int8_convrot.safetensors`、`clip_vision/dino_v3_L_naf_fp32.safetensors`，共享 TRELLIS.2 shape VAE | ComfyUI 0.34.0 起有核心節點，主權重標 MIT，編碼器內的 DINOv3 及 NAF 分別適用 DINOv3 License、Apache-2.0。使用原生 Pixal3D conditioning 可提供已知相機水平 FOV。自動相機估計分支涉及 MoGe-2 權重，原版 pretrained 權重有非商用限制。另有 upstream 對歐盟下載的疑義，優先驗可省掉整套相機估計的 TRELLIS.2。 [官方合併範本](https://github.com/Comfy-Org/workflow_templates/blob/main/templates/3d_pixal3d_trellis2_image_to_model.json) · [MoGe-2 上游權重](https://huggingface.co/microsoft/moge-2-vitl-normal) · [上游合規疑義](https://github.com/Comfy-Org/ComfyUI/issues/18483) |
| Stable Fast 3D | [stabilityai/stable-fast-3d](https://huggingface.co/stabilityai/stable-fast-3d) 的 `model.safetensors` 與 `config.yaml` | 官方權重要求 HF 帳號、同意條款及分享帳號資料。年營收達 100 萬美元須企業商用授權。官方參考程式另依賴編譯元件，未找到可取代它的 ComfyUI 核心 shape 範本。 [Stability 官方程式與安裝規格](https://github.com/Stability-AI/stable-fast-3d) |
| Microsoft 原版 TRELLIS.2 | [microsoft/TRELLIS.2-4B](https://huggingface.co/microsoft/TRELLIS.2-4B) | 參考程式主打 Linux、至少 24 GB NVIDIA VRAM，並用額外原生擴充。Windows 16 GB 採上列 ComfyUI 核心路徑。 [原版安裝需求](https://github.com/microsoft/TRELLIS.2#prerequisites) |

## 驗收順序

1. 用 Windows NVIDIA 預建 Portable 和相容的 NVIDIA 驅動，固定實測版本。確認本機節點清單包含所選工作流全部核心節點，且權重映射只含上表的 safetensors。ComfyUI 原始碼標 GPL-3.0，若交付時附帶引擎，另保留相應的授權與原始碼履行方式。 [Windows Portable 官方說明](https://docs.comfy.org/installation/comfyui_portable_windows) · [ComfyUI 授權](https://github.com/Comfy-Org/ComfyUI/blob/master/LICENSE)
2. 使用自建、主體完整且背景簡單的單圖。先用 Hunyuan3D 2.1 shape 範本固定種子，確認本機產生 GLB，再依目標散布地域決定是否複驗 TRELLIS.2。正式驗收時記錄 ComfyUI 版本、模型 SHA-256、各算子是否成功、耗時、系統 RAM／VRAM 峰值與當時其他 GPU 佔用。
3. 驗收 GLB 可旋轉預覽，含有效頂點與三角面，無空網格及外部資源依賴。模型就緒後在離線狀態重跑一次，並核對結果位置來自本次作業。貼圖獨立驗收。

以上前期建議取自公開資料。實際執行以最終選型為準。
