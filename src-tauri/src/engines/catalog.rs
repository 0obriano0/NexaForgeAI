use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Seek};
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub estimated_gib: f64,
    pub sha256: Option<String>,
}

fn error(e: io::Error) -> String {
    format!("無法讀取本機模型庫或模型檔案：{e}")
}

// Check each ancestor before descending, including the manifest's own path.
fn local_path(path: &Path) -> io::Result<()> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "請選擇本機固定磁碟上的一般路徑。");
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(invalid());
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        let Some(Component::Prefix(prefix)) = path.components().next() else { return Err(invalid()) };
        let Prefix::Disk(letter) = prefix.kind() else { return Err(invalid()) };
        let drive = format!("{}:\\", char::from(letter));
        if !crate::hardware::fixed_drives().iter().any(|d| d.eq_ignore_ascii_case(&drive)) {
            return Err(invalid());
        }
    }
    for ancestor in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if let Some(name) = ancestor.file_name() {
            let name = name.to_str().ok_or_else(invalid)?;
            let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
            if name.contains([':', '<', '>', '"', '|', '?', '*']) || name.ends_with(['.', ' '])
                || matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
                || ["LPT","COM"].iter().any(|p| stem.strip_prefix(p).is_some_and(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_digit() || matches!(s,"¹"|"²"|"³")))
            {
                return Err(invalid());
            }
        }
        let meta = fs::symlink_metadata(ancestor)?;
        #[cfg(windows)]
        if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
            return Err(invalid());
        }
        if meta.file_type().is_symlink() { return Err(invalid()); }
    }
    Ok(())
}

fn header(mut input: impl Read, size: u64) -> Result<(), String> {
    let mut bytes = [0; 24];
    input.read_exact(&mut bytes).map_err(|_| "GGUF 檔頭不完整。")?;
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let tensors = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
    let fields = u64::from_le_bytes(bytes[16..24].try_into().unwrap());
    // Even unnamed scalar tensors and metadata fields need descriptor bytes.
    if &bytes[..4] != b"GGUF" || !matches!(version, 2 | 3) || tensors == 0 || fields == 0
        || tensors.saturating_mul(24).saturating_add(fields.saturating_mul(13)) >= size.saturating_sub(24)
    {
        return Err("GGUF 檔頭無效或版本不支援。".into());
    }
    Ok(())
}

fn open_model(path: &Path) -> Result<(File, Model), String> {
    let name = path.file_stem().and_then(|s| s.to_str()).ok_or("模型檔名無效。")?;
    let shard = name.rsplit_once("-of-").is_some_and(|(prefix, total)| {
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        digits(total) && prefix.rsplit_once('-').is_some_and(|(_, index)| digits(index))
    });
    if !path.extension().is_some_and(|s| s.eq_ignore_ascii_case("gguf")) || shard {
        return Err("請選擇單檔 GGUF 模型。".into());
    }
    local_path(path).map_err(error)?;
    if !fs::metadata(path).map_err(error)?.is_file() { return Err("請選擇一般檔案。".into()); }
    let mut file = File::open(path).map_err(error)?;
    let size_bytes = file.metadata().map_err(error)?.len();
    header(&mut file, size_bytes)?;
    // Full GPU offload, ctx=2048, one sequence. Allow overhead for KV cache,
    // CUDA context and compute buffers. Architecture-specific usage varies.
    let estimated_gib = size_bytes as f64 / 1073741824.0 * 1.15 + 1.5;
    Ok((file, Model { name: name.into(), path: path.into(), size_bytes, estimated_gib, sha256: None }))
}

pub fn inspect(path: &Path) -> Result<Model, String> {
    open_model(path).map(|(_, model)| model)
}

#[derive(Deserialize)]
struct Entry { name: String, category: String, format: String, files: Vec<Value> }

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListedFile { path: String, size_bytes: Option<u64>, sha256: Option<String> }

fn listed(root: &Path, value: Value) -> Option<Model> {
    let entry: Entry = serde_json::from_value(value).ok()?;
    if entry.category != "llm" || !entry.format.eq_ignore_ascii_case("gguf") { return None; }
    let mut files = entry.files.into_iter().filter(|f| f["role"] == "model");
    let file: ListedFile = serde_json::from_value(files.next()?).ok()?;
    if files.next().is_some() || file.path.split('/').any(|p| p.is_empty() || matches!(p, "." | "..") || p.contains(['\\', ':'])) { return None; }
    let mut model = inspect(&root.join(file.path)).ok()?;
    if file.size_bytes.is_some_and(|n| n != 0 && n != model.size_bytes) { return None; }
    model.sha256 = file.sha256.filter(|s| !s.is_empty());
    if model.sha256.as_ref().is_some_and(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit())) { return None; }
    if !entry.name.trim().is_empty() { model.name = entry.name; }
    Some(model)
}

pub fn scan(root: &Path) -> Result<Vec<Model>, String> {
    let manifest = root.join("models.json");
    match local_path(&manifest) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        result => result.map_err(error)?,
    }
    if !fs::metadata(&manifest).map_err(error)?.is_file() { return Err("模型清單必須是一般檔案。".into()); }
    #[derive(Deserialize)]
    struct Manifest { models: Vec<Value> }
    let manifest: Manifest = serde_json::from_reader(io::BufReader::new(File::open(manifest).map_err(error)?))
        .map_err(|e| format!("無法解析 models.json：{e}"))?;
    Ok(manifest.models.into_iter().filter_map(|v| listed(root, v)).collect())
}

pub fn verify(model: &Model, free_gib: f64) -> Result<(), String> {
    let (mut file, current) = open_model(&model.path)?;
    if current.size_bytes != model.size_bytes { return Err("模型檔案大小已變更，請重新掃描。".into()); }
    if !free_gib.is_finite() || free_gib < 0.0 { return Err("無法取得可用顯示記憶體。".into()); }
    if free_gib < current.estimated_gib {
        return Err(format!("可用顯示記憶體 {free_gib:.2} GiB，模型預估需要 {:.2} GiB。", current.estimated_gib));
    }
    if let Some(expected) = &model.sha256 {
        file.rewind().map_err(error)?;
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 1024 * 1024];
        loop {
            let count = file.read(&mut buffer).map_err(error)?;
            if count == 0 { break; }
            hash.update(&buffer[..count]);
        }
        let actual: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        if !actual.eq_ignore_ascii_case(expected) {
            return Err("模型 SHA-256 與清單不符。".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_only_listed_models_and_rechecks_before_loading() {
        let root = std::env::temp_dir().join(format!("nexaforge-catalog-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        assert!(scan(&root).unwrap().is_empty());
        let mut bytes = [0; 128];
        bytes[..4].copy_from_slice(b"GGUF");
        bytes[4] = 3;
        bytes[8] = 1;
        bytes[16] = 1;
        fs::write(root.join("chat.gguf"), bytes).unwrap();
        let entry = |path: &str| serde_json::json!({
            "name":"測試模型","category":"llm","format":"gguf",
            "files":[{"role":"model","path":path,"sha256":"0".repeat(64)}]
        });
        let manifest = serde_json::json!({"models":[entry("chat.gguf"), entry("../outside.gguf"), false]});
        fs::write(root.join("models.json"), manifest.to_string()).unwrap();
        let models = scan(&root).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].name, "測試模型");
        assert!(verify(&models[0], 16.0).unwrap_err().contains("SHA-256"));
        let imported = inspect(&models[0].path).unwrap();
        assert!(verify(&imported, 16.0).is_ok());
        assert!(verify(&imported, 0.1).is_err());
        fs::write(&imported.path, b"invalid").unwrap();
        assert!(verify(&imported, 16.0).is_err());
    }

    #[test]
    fn rejects_truncated_or_impossible_header() {
        let mut data = [0; 24];
        data[..4].copy_from_slice(b"GGUF");
        data[4] = 3;
        data[8] = 1;
        data[16] = 1;
        assert!(header(&data[..], 128).is_ok());
        assert!(header(&data[..20], 128).is_err());
        assert!(header(&data[..], 30).is_err());
        data[4] = 1;
        assert!(header(&data[..], 128).is_err());
    }
}
