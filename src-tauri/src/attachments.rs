//! File grants originate in the native picker or the window's last OS drop.
//! The webview never supplies a file path to a document reader.
use crate::store::disk::{Dirs, existing};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri_plugin_dialog::{DialogExt, FilePath};

type Result<T> = std::result::Result<T, String>;
const MAX_FILES: usize = 8;
const MAX_BYTES: u64 = crate::documents::MAX_FILE_BYTES as u64;
const MAX_CHARS: usize = 120_000;

#[derive(Default)]
pub struct Drops(Mutex<Option<(Instant, Vec<PathBuf>)>>);

impl Drops {
    pub fn accept(&self, files: &[PathBuf]) {
        *self.0.lock().unwrap() = Some((Instant::now(), files.iter().take(MAX_FILES+1).cloned().collect()));
    }

    fn take(&self) -> Result<Vec<PathBuf>> {
        self.0.lock().unwrap().take()
            .filter(|(at, _)| at.elapsed() < Duration::from_secs(10))
            .map(|(_, paths)| paths)
            .ok_or_else(|| "未收到有效的檔案，請重新拖放。".into())
    }
}

#[derive(serde::Serialize)]
pub struct Document {
    name: String,
    text: String,
    total: usize,
    notice: String,
}

pub fn read(path: &Path) -> Result<String> {
    let name = path.file_name().and_then(|f| f.to_str()).ok_or("無法辨識檔案名稱。")?;
    let parent = path.parent().ok_or("請選擇本機檔案。")?;
    let mut dirs = Dirs::new();
    if dirs.walk(parent, false)? != parent {
        return Err("找不到資料夾。".into());
    }
    let ext = path.extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
    if !crate::store::disk::normal(name) || matches!(ext.as_str(), "lnk"|"url"|"website"|"pif"|"scf"|"library-ms"|"search-ms") {
        return Err("不接受捷徑或不安全的檔名。".into());
    }
    let file = existing(path, 1)?.ok_or("找不到檔案。")?;
    if file.metadata().map_err(|_| "無法取得大小。")?.len() > MAX_BYTES {
        return Err("檔案超過 8 MiB，未讀取內容。請先分割。".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|_| "讀取檔案失敗。")?;
    if bytes.len() as u64 > MAX_BYTES { return Err("檔案太大，請先分割。".into()); }
    crate::documents::extract(name, &bytes)
}

fn load(paths: Vec<PathBuf>) -> Result<Vec<Document>> {
    if paths.len() > MAX_FILES { return Err("一次最多 8 個檔案，本次未加入。".into()); }
    let mut out = vec![];
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).ok_or("檔名無法辨識。")?.to_owned();
        let raw = read(&path).map_err(|e| format!("{name} — {e}"))?;
        let total = raw.chars().count();
        if raw.trim().is_empty() {return Err(format!("{name} 沒有可讀文字。"));}
        let text = raw.chars().take(MAX_CHARS).collect();
        let notice = if total > MAX_CHARS {
            format!("擷取範圍為第 1 至 {MAX_CHARS} 字，共 {total} 字，其餘未加入。")
        } else { format!("已擷取全文，共 {total} 字。") };
        out.push(Document{name, text, total, notice});
    }
    Ok(out)
}

#[tauri::command]
pub async fn attachment_pick(window: tauri::WebviewWindow) -> Result<Vec<Document>> {
    crate::background(move || {
        let paths = window.dialog().file().set_parent(&window)
            .set_title("加入本機文字、程式碼、PDF 或 DOCX")
            .blocking_pick_files().unwrap_or_default().into_iter()
            .map(|f| match f {FilePath::Path(p) => Ok(p), _=>Err("只支援本機檔案。".to_owned())})
            .collect::<Result<Vec<_>>>()?;
        load(paths)
    }).await
}

#[tauri::command]
pub async fn attachment_drop(state: tauri::State<'_, Drops>) -> Result<Vec<Document>> {
    let paths = state.take()?;
    crate::background(move || load(paths)).await
}

#[tauri::command]
pub async fn attachment_fixture(state: tauri::State<'_, Drops>, stage_only: Option<bool>) -> Result<Vec<Document>> {
    #[cfg(debug_assertions)]
    if std::env::var("NEXA_AUTOMATION").as_deref()==Ok("1") {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join(".cache/gate1");
        let paths: Vec<_> = ["txt","md","csv","py","pdf","docx"].iter()
            .map(|ext| dir.join(format!("sample.{ext}"))).collect();
        state.accept(&paths);
        if stage_only == Some(true) {return Ok(vec![]);}
        return attachment_drop(state).await;
    }
    let _ = (state, stage_only);
    Err("僅限隔離開發測試。".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_grant_is_short_lived_and_single_use() {
        let drops = Drops::default();
        assert!(drops.take().is_err());
        drops.accept(&["file.txt".into()]);
        assert_eq!(drops.take().unwrap().len(),1);
        assert!(drops.take().is_err());
        *drops.0.lock().unwrap()=Some((Instant::now()-Duration::from_secs(11),vec![]));
        assert!(drops.take().is_err());
    }
    #[test]
    fn invalid_paths_are_rejected_before_reading() {
        for p in [r"relative.txt",r"E:\..\sample.txt",r"\\host\x\sample.txt",r"E:\sample.lnk",r"E:\sample.txt:secret"] {
            assert!(read(Path::new(p)).is_err());
        }
    }
}
