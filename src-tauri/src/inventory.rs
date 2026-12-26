use crate::{engines::Shared, settings, store::disk};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashMap, io::Read, path::Path};
use tauri::State;

const MANIFEST_LIMIT: u64 = 16 * 1024 * 1024;
const GROUPS: &[&[&str]] = &[
    &["flux-2-klein-4b", "qwen-3-4b", "flux2-vae"],
    &["wan2.2-ti2v-5b-fp16", "umt5-xxl-fp8-e4m3fn-scaled", "wan2.2-vae"],
    &["trellis-2-int8-convrot", "dino-v3-vit-l", "trellis-2-shape-vae-bf16", "trellis-2-texture-vae-bf16"],
];

#[derive(Deserialize)]
struct CatalogFile {
    id: String,
    path: String,
    size: u64,
    sha256: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Kind { Chat, Image, Video, ThreeD, Auxiliary, Other }

#[derive(PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Availability { ChatModel, StudioReady, StudioIncomplete, CompareOnly, Unavailable }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Entry {
    name: String,
    format: String,
    quantization: String,
    kind: Kind,
    purpose: &'static str,
    availability: Availability,
    size_bytes: Option<u64>,
    file_count: usize,
    problem: Option<&'static str>,
}

fn field<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("").trim()
}

fn display(value: &str, max_chars: usize) -> String {
    value.chars().filter(|c| !c.is_control()).take(max_chars).collect()
}

fn projector(label: &str) -> bool {
    let label = label.to_ascii_lowercase();
    label.contains("mmproj") || label.contains("projector") || label.contains("投影器")
        || matches!(label.as_str(), "vision_projection" | "image_projection" | "multimodal_projection")
}

fn file_is_projector(file: &Value) -> bool {
    projector(field(file, "role")) || projector(field(file, "path").rsplit(['/', '\\']).next().unwrap_or(""))
}

fn auxiliary_role(role: &str) -> bool {
    matches!(role, "text_encoder" | "image_encoder" | "vision_encoder" | "clip_vision" | "vae"
        | "adapter" | "lora" | "controlnet" | "tokenizer" | "auxiliary")
}

fn classify(row: &Value, files: &[Value], label: &str) -> (Kind, &'static str) {
    let id = field(row, "id").to_ascii_lowercase();
    let category = field(row, "category").to_ascii_lowercase();
    let has_capability = |expected: &[&str]| row["capabilities"].as_array().into_iter().flatten()
        .filter_map(Value::as_str).any(|name| expected.iter().any(|v| name.eq_ignore_ascii_case(v)));

    match id.as_str() {
        "flux-2-klein-4b" => return (Kind::Image, "從文字生成圖片，也可依文字指示修改參考圖片。"),
        "wan2.2-ti2v-5b-fp16" => return (Kind::Video, "把一張圖片做成短片，適合讓畫面中的主體動起來。"),
        "trellis-2-int8-convrot" => return (Kind::ThreeD, "從單張物品圖片建立可旋轉查看的 3D 模型。"),
        "qwen-3-4b" => return (Kind::Auxiliary, "幫 FLUX 理解生圖或修圖的文字要求。"),
        "flux2-vae" => return (Kind::Auxiliary, "把 FLUX 的生成結果轉成可查看的圖片。"),
        "umt5-xxl-fp8-e4m3fn-scaled" => return (Kind::Auxiliary, "幫 Wan 理解短片的文字要求。"),
        "wan2.2-vae" => return (Kind::Auxiliary, "把 Wan 的生成結果轉成短片畫面。"),
        "dino-v3-vit-l" => return (Kind::Auxiliary, "幫 TRELLIS 辨識物品圖片中的形狀與細節。"),
        "trellis-2-shape-vae-bf16" => return (Kind::Auxiliary, "幫 TRELLIS 還原物品的立體形狀。"),
        "trellis-2-texture-vae-bf16" => return (Kind::Auxiliary, "幫 TRELLIS 還原物品表面的顏色與紋理。"),
        "wan22-i2v-high-14b" => return (Kind::Video, "搭配 Wan 2.2 的低噪聲版本，把圖片轉成影片；這個版本負責建立動作與畫面的大致輪廓。"),
        "wan22-i2v-low-14b" => return (Kind::Video, "搭配 Wan 2.2 的高噪聲版本，把圖片轉成影片；這個版本負責補足畫面細節。"),
        "wan22-light-high" => return (Kind::Auxiliary, "用於加速形塑 Wan 2.2 影片的動作與輪廓，需搭配高噪聲模型。"),
        "wan22-light-low" => return (Kind::Auxiliary, "用於加速補足 Wan 2.2 影片的畫面細節，需搭配低噪聲模型。"),
        "wan21-vae" => return (Kind::Auxiliary, "把相容的 Wan 模型生成結果轉成可播放的影片畫面。"),
        "qwen-image-edit-2511" => return (Kind::Image, "依文字指示編修現有圖片，例如替換物品或調整畫面。"),
        "qwen25-vl-7b" => return (Kind::Auxiliary, "幫 Qwen 圖片編修流程理解圖片與文字指示。"),
        "qwen-image-vae" => return (Kind::Auxiliary, "把 Qwen 圖片模型的生成結果轉成可查看的圖片。"),
        _ => {}
    }
    if projector(label) || projector(&id) || projector(&category) || files.iter().any(file_is_projector) {
        return (Kind::Auxiliary, "讓相容的視覺模型讀取圖片。需要搭配指定模型，無法單獨使用。");
    }
    if matches!(category.as_str(), "auxiliary" | "component") || has_capability(&["vision-projector"])
        || (!files.is_empty() && files.iter().all(|f| auxiliary_role(&field(f, "role").to_ascii_lowercase())))
    {
        return (Kind::Auxiliary, "搭配指定模型處理文字、圖片或生成結果，不能單獨使用。");
    }
    if matches!(category.as_str(), "llm" | "chat") || has_capability(&["chat", "text-generation"]) {
        let name = format!("{label} {id}").to_ascii_lowercase();
        return (Kind::Chat, if name.contains("0.6b") || name.contains("0.5b") {
            "適合快速測試本機對話及簡短問答。"
        } else {
            "適合文字問答、整理重點或起草文字。"
        });
    }
    if matches!(category.as_str(), "3d" | "mesh") || has_capability(&["image-to-3d", "text-to-3d", "3d-generation"]) {
        return (Kind::ThreeD, "用於生成立體模型，可比較適用的輸入方式與格式。");
    }
    if category == "video" || has_capability(&["image-to-video", "text-to-video", "video-generation"]) {
        return (Kind::Video, "用於生成影片，可比較適用的輸入方式與格式。");
    }
    if matches!(category.as_str(), "image" | "image-edit")
        || has_capability(&["text-to-image", "image-to-image", "image-edit", "image-generation"])
    {
        return (Kind::Image, "用於生成或編修圖片，實際用途依模型版本而定。");
    }
    (Kind::Other, "清單裡的資訊不足，無法確認適用情境。")
}

fn relative(path: &str) -> Option<std::path::PathBuf> {
    let parts: Vec<_> = path.split(['/', '\\']).collect();
    if path.len() > 2048 || parts.len() > 32 || parts.iter().any(|part| {
        !disk::normal(part) || part.contains('~') || part.encode_utf16().count() > 255
    }) {
        return None;
    }
    Some(parts.into_iter().collect())
}

fn inspect_file(root: &Path, file: &Value) -> Result<u64, &'static str> {
    let path = file["path"].as_str().and_then(relative).ok_or("登記的檔案路徑不安全或無效。")?;
    let path = root.join(path);
    let parent = path.parent().ok_or("登記的檔案路徑無效。")?;
    let mut dirs = disk::Dirs::new();
    if dirs.walk(parent, false).map_err(|_| "無法安全確認檔案所在的資料夾。")? != parent {
        return Err("找不到檔案所在的資料夾。");
    }
    // Keep the checked ancestors open until the file's metadata has been read.
    let handle = disk::existing(&path, 1).map_err(|_| "檔案忙碌、無法讀取或為連結。")?
        .ok_or("找不到登記的檔案。")?;
    let bytes = handle.metadata().map_err(|_| "無法取得檔案大小。")?.len();
    if bytes == 0 || file["sizeBytes"].as_u64().is_some_and(|expected| expected != 0 && expected != bytes) {
        return Err("檔案為空或大小與登記不符。");
    }
    Ok(bytes)
}

fn catalog_match(row: &Value, item: &CatalogFile) -> bool {
    row["files"].as_array().is_some_and(|files| files.len() == 1 && {
        let file = &files[0];
        file["path"].as_str().is_some_and(|path| path.replace('\\', "/").eq_ignore_ascii_case(&item.path))
            && file["sizeBytes"].as_u64() == Some(item.size)
            && field(file, "sha256").eq_ignore_ascii_case(&item.sha256)
    }) && field(row, "format").eq_ignore_ascii_case("safetensors")
}

fn build_inventory(
    rows: &[Value],
    catalog: &[CatalogFile],
    check: impl Fn(&Value) -> Result<u64, &'static str>,
) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut verified = HashMap::new();
    let mut studio = Vec::new();
    let mut id_counts = HashMap::new();
    for row in rows {
        *id_counts.entry(field(row, "id").to_ascii_lowercase()).or_insert(0) += 1;
    }
    for row in rows {
        let id = field(row, "id").to_ascii_lowercase();
        let name = [field(row, "name"), field(row, "id")].into_iter()
            .find(|value| !value.is_empty()).unwrap_or("未命名模型");
        let files = row["files"].as_array().map(Vec::as_slice).unwrap_or_default();
        let (projectors, primary): (Vec<_>, Vec<_>) = files.iter().cloned().partition(file_is_projector);
        let mut add = |files: &[Value], label: &str, kind: Kind, purpose: &'static str, catalog_id: Option<&str>| {
            let size = files.iter().try_fold(0u64, |sum, file| {
                sum.checked_add(check(file)?).ok_or("檔案大小超出可列出的範圍。")
            });
            let size = if files.is_empty() { Err("清單缺少檔案登記。") } else { size };
            let availability = match size {
                Err(_) => Availability::Unavailable,
                Ok(_) if catalog_id.is_some() => Availability::StudioIncomplete,
                Ok(_) if kind == Kind::Chat && field(row, "format").eq_ignore_ascii_case("gguf") => Availability::ChatModel,
                Ok(_) => Availability::CompareOnly,
            };
            if let Some(catalog_id) = catalog_id {
                studio.push((entries.len(), catalog_id.to_owned()));
                *verified.entry(catalog_id.to_owned()).or_insert(0) += usize::from(size.is_ok());
            }
            entries.push(Entry {
                name: display(label, 180),
                format: display(field(row, "format"), 32),
                quantization: display(field(row, "quantization"), 32),
                kind,
                purpose,
                availability,
                size_bytes: size.ok(),
                file_count: files.len(),
                problem: size.err(),
            });
        };

        if !primary.is_empty() || projectors.is_empty() {
            let (kind, purpose) = classify(row, &primary, name);
            let item = catalog.iter().find(|item| {
                item.id == id && id_counts.get(&id) == Some(&1) && catalog_match(row, item)
            });
            add(&primary, name, kind, purpose, item.map(|item| item.id.as_str()));
        }
        for file in &projectors {
            let filename = field(file, "path").rsplit(['/', '\\']).next().unwrap_or("");
            let label = if filename.is_empty() { format!("{name}（視覺投影器）") } else { format!("{name} · {filename}") };
            add(std::slice::from_ref(file), &label, Kind::Auxiliary,
                "讓相容的視覺模型讀取圖片。需要搭配指定模型，無法單獨使用。", None);
        }
    }
    for group in GROUPS {
        if group.iter().all(|id| verified.get(*id) == Some(&1)) {
            for (index, id) in &studio {
                if group.contains(&id.as_str()) {
                    entries[*index].availability = Availability::StudioReady;
                }
            }
        }
    }
    entries
}

fn read_inventory(root: &Path) -> Result<Vec<Entry>, String> {
    if root.as_os_str().is_empty() { return Err("尚未設定模型庫位置。".into()); }
    let mut dirs = disk::Dirs::new();
    if dirs.walk(root, false)? != root { return Err("找不到設定的模型庫資料夾。".into()); }
    let Some(file) = disk::existing(&root.join("models.json"), 1)? else { return Ok(Vec::new()); };
    let mut bytes = Vec::new();
    file.take(MANIFEST_LIMIT + 1).read_to_end(&mut bytes).map_err(|_| "無法讀取 models.json。")?;
    if bytes.len() as u64 > MANIFEST_LIMIT { return Err("models.json 超出可讀取的大小。".into()); }
    let manifest: Value = serde_json::from_slice(&bytes).map_err(|_| "無法解析 models.json。")?;
    if manifest["schemaVersion"].as_u64() != Some(1) && !manifest["schemaVersion"].is_null() {
        return Err("models.json 的版本不相容。".into());
    }
    let rows = manifest["models"].as_array().ok_or("models.json 缺少 models 陣列。")?;
    let catalog = serde_json::from_str::<Vec<CatalogFile>>(include_str!("../studio/catalog.json"))
        .map_err(|_| "無法讀取內建的工作室支援清單。")?;
    Ok(build_inventory(rows, &catalog, |file| inspect_file(root, file)))
}

#[tauri::command]
pub(crate) async fn installed_inventory(state: State<'_, Shared>) -> Result<Vec<Entry>, String> {
    crate::operation(state, |manager| {
        let model_dir = settings::load(&manager.db)?.model_dir;
        read_inventory(Path::new(&model_dir))
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn recognized_row(item: &CatalogFile) -> Value {
        json!({
            "id": item.id, "category": "visual", "format": "safetensors",
            "files": [{ "role": "model", "path": item.path, "sizeBytes": item.size, "sha256": item.sha256 }]
        })
    }

    #[test]
    fn only_complete_catalog_groups_are_available_in_studio() {
        let catalog: Vec<CatalogFile> = serde_json::from_str(include_str!("../studio/catalog.json")).unwrap();
        let items: Vec<_> = catalog.iter().filter(|item| GROUPS.iter().any(|group| group.contains(&item.id.as_str())))
            .map(recognized_row).collect();
        assert_eq!(items.len(), 10);
        let files = |file: &Value| file["sizeBytes"].as_u64().ok_or("缺少檔案");
        assert!(build_inventory(&items, &catalog, files).iter().all(|entry| entry.availability == Availability::StudioReady));

        let mut altered = items.clone();
        altered[0]["files"][0]["sha256"] = json!("different");
        let result = build_inventory(&altered, &catalog, files);
        assert!(result[0].availability == Availability::CompareOnly);
        assert!(result.iter().any(|entry| entry.availability == Availability::StudioIncomplete));
    }

    #[test]
    fn separates_projectors_and_shows_comparison_models_and_file_issues() {
        let rows = [
            json!({ "id":"gemma-test", "name":"Gemma 測試", "category":"llm", "format":"gguf", "files":[
                {"role":"model","path":"llm/model.gguf"}, {"role":"mmproj","path":"llm/mmproj-test.gguf"}
            ]}),
            json!({"id":"wan22-i2v-high-14b","category":"visual","files":[{"path":"visual/wan.safetensors"}]}),
            json!({"id":"qwen-image-edit-2511","category":"visual","files":[{"path":"visual/missing.safetensors"}]}),
            json!({"id":"gemma-4-12b-mmproj","category":"auxiliary","format":"gguf","files":[{"role":"mmproj","path":"llm/projector.gguf"}]}),
        ];
        let result = build_inventory(&rows, &[], |file| {
            if field(file, "path").contains("missing") { Err("找不到檔案。") } else { Ok(16) }
        });
        assert!(result[0].kind == Kind::Chat && result[0].availability == Availability::ChatModel);
        assert!(result[1].kind == Kind::Auxiliary && result[1].availability == Availability::CompareOnly);
        assert!(result[2].kind == Kind::Video && result[2].availability == Availability::CompareOnly);
        assert!(result[3].kind == Kind::Image && result[3].availability == Availability::Unavailable);
        assert!(result[4].kind == Kind::Auxiliary && result[4].availability == Availability::CompareOnly);
    }

    #[test]
    fn rejects_path_traversal_device_paths_and_alternate_streams() {
        for value in ["../file.gguf", "sub/../file.gguf", "C:/file.gguf", r"\\server\file.gguf",
            "part.gguf:stream", "sub/NUL.txt", "part.gguf ", "sub//part.gguf", "SUBDIR~1/part.gguf"] {
            assert!(relative(value).is_none(), "{value}");
        }
        assert!(relative("llm/模型/part.gguf").is_some());
        assert!(relative(r"llm\模型\part.gguf").is_some());
    }
}
