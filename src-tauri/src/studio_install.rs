#[path="studio_install/archive.rs"]
mod archive;
#[path="studio_install/download.rs"]
mod download;
#[path="studio_install/local.rs"]
mod local;

use local::{Dirs, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const ROOT: &str = r"E:\NexaForgeData\studio";
const PORTABLE: &str = "ComfyUI_windows_portable";
const ACTIVE: &str = ".nexaforge-studio-environment";
const ALTERNATE_PREFIX: &str = "ComfyUI_windows_portable.nexaforge";
const RESERVE: u64 = 200 * 1024 * 1024 * 1024;
const LIMIT: u64 = 100_000_000_000;
const MANIFEST_LIMIT: u64 = 16 * 1024 * 1024;
const TRELLIS: &str = "trellis-2-int8-convrot";
const TRELLIS_REQUIRES: &[&str] = &["dino-v3-vit-l","trellis-2-shape-vae-bf16","trellis-2-texture-vae-bf16"];
const FLUX: &str = "flux-2-klein-4b";
const FLUX_REQUIRES: &[&str] = &["qwen-3-4b","flux2-vae"];
const WAN: &str = "wan2.2-ti2v-5b-fp16";
const WAN_REQUIRES: &[&str] = &["umt5-xxl-fp8-e4m3fn-scaled","wan2.2-vae"];

fn model_profile(id:&str) -> (&'static [&'static str], &'static [&'static str], bool) {
    match id {
        TRELLIS => (TRELLIS_REQUIRES,&["image-to-3d"],true),
        FLUX => (FLUX_REQUIRES,&["text-to-image","image-edit"],true),
        WAN => (WAN_REQUIRES,&["image-to-video"],true),
        id => (&[],&[],[TRELLIS_REQUIRES,FLUX_REQUIRES,WAN_REQUIRES].iter().any(|r|r.contains(&id))),
    }
}

#[derive(Deserialize, Serialize)]
struct Item {
    id: String,
    url: String,
    size: u64,
    #[serde(skip_serializing)]
    sha256: String,
    path: String,
    license: String,
}

impl Item {
    fn package(&self) -> bool { self.path == "ComfyUI_windows_portable_nvidia.7z" }
    fn target(&self, root: &Path, models: &Path) -> PathBuf {
        (if self.package() { root } else { models }).join(&self.path)
    }
}

fn catalog() -> Result<Vec<Item>> {
    let items: Vec<Item> = serde_json::from_str(include_str!("../studio/catalog.json"))
        .map_err(|_| "創作工作室清單格式錯誤。")?;
    let mut ids = HashSet::new();
    let mut paths = HashSet::new();
    let mut total = 0u64;
    for item in &items {
        total = total.checked_add(item.size).ok_or("創作套件大小超出上限。")?;
        local::relative(&item.path)?;
        if item.size == 0 || item.sha256.len() != 64 || !item.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            || !ids.insert(item.id.to_ascii_lowercase()) || !paths.insert(item.path.to_ascii_lowercase())
            || !local::valid_component(&item.id) || item.license.trim().is_empty()
            || (!item.package() && (!item.path.starts_with("visual/") || !item.path.ends_with(".safetensors")))
        {
            return Err("創作工作室清單含無效或重複的檔案。".into());
        }
        download::source(item)?;
    }
    if items.iter().filter(|i| i.package()).count() != 1 || total > LIMIT {
        return Err("創作套件清單缺少唯一的環境壓縮檔，或超過 100 GB。".into());
    }
    for item in &items {
        if model_profile(&item.id).0.iter().any(|id|!ids.contains(*id)) {
            return Err(format!("創作工作室清單缺少 {} 的相依權重。",item.id));
        }
    }
    Ok(items)
}

fn stopped(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) { Err("已取消安裝。可重新安裝以續傳。".into()) } else { Ok(()) }
}

fn present(path: &Path, total: Option<u64>) -> Result<bool> {
    let mut dirs = Dirs::default();
    let Some(file) = dirs.file(path, false)? else { return Ok(false) };
    let size = file.metadata().map_err(local::ioerr)?.len();
    Ok(total.map_or(size > 0, |n| n == size))
}

fn environment(portable: &Path) -> Result<bool> {
    Ok(present(&portable.join("python_embeded/python.exe"), None)?
        && present(&portable.join("ComfyUI/main.py"), None)?)
}

#[derive(Deserialize,Serialize)]
struct Active { name:String,retained:Option<String> }

fn valid_environment_name(name:&str)->bool {
    name==PORTABLE || (local::valid_component(name) && name.strip_prefix(ALTERNATE_PREFIX)
        .and_then(|suffix|suffix.strip_prefix('-'))
        .is_some_and(|tail|!tail.is_empty() && tail.bytes().all(|b|b.is_ascii_digit() || b==b'-')))
}

fn active(root:&Path)->Result<Active> {
    let Some(file)=Dirs::default().file(&root.join(ACTIVE),false)? else {
        return Ok(Active{name:PORTABLE.into(),retained:None});
    };
    let state:Active=serde_json::from_reader(file.take(4096)).map_err(|_|"創作工作室的環境位置紀錄無效。")?;
    if !valid_environment_name(&state.name) || state.retained.as_ref().is_some_and(|s|!valid_environment_name(s)) {
        return Err("創作工作室的環境位置紀錄無效。".into());
    }
    Ok(state)
}

pub fn portable_root()->Result<PathBuf> { let root=Path::new(ROOT); Ok(root.join(active(root)?.name)) }

fn choose_target(root:&Path, current:&Path)->Result<PathBuf> {
    match std::fs::symlink_metadata(current) {
        Ok(_) => Ok(root.join(local::unique(ALTERNATE_PREFIX))),
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(current.into()),
        Err(e)=>Err(local::ioerr(e)),
    }
}

fn set_portable(root:&Path,target:&Path,retained:Option<&Path>)->Result<()> {
    let component=|path:&Path|path.file_name().and_then(|s|s.to_str()).map(str::to_owned).ok_or("無法登記創作環境路徑。");
    let state=Active{name:component(target)?,retained:retained.map(component).transpose()?};
    let marker=root.join(ACTIVE);
    let replace=Dirs::default().file(&marker,false)?.is_some();
    let mut file=local::new_file(&root.join(local::unique(".studio-active")))?;
    serde_json::to_writer(&mut file,&state).map_err(|_|"無法保存創作環境位置。")?;
    file.sync_all().map_err(local::ioerr)?;
    local::publish(&file,&marker,replace)
}

pub fn inspect(models: &Path) -> Value {
    let root = Path::new(ROOT);
    let mut rows = Vec::new();
    let mut portable = None;
    let mut retained = None;
    let result = (|| -> Result<bool> {
        local::disk_root(models)?;
        let items = catalog()?;
        let mut problem = None;
        let mut models_ready = true;
        for item in items {
            let target = item.target(root, models);
            let exists = match present(&target, Some(item.size)) {
                Ok(found) => found,
                Err(err) => { problem.get_or_insert(err); false }
            };
            if !item.package() { models_ready &= exists; }
            rows.push(json!({"id":item.id,"url":item.url,"size":item.size,"path":target,
                "license":item.license,"present":exists}));
        }
        if let Some(err) = problem { return Err(err); }
        let state=active(root)?;
        let path=root.join(state.name);
        let runtime_ready=environment(&path)?;
        retained=state.retained.map(|name|root.join(name)).filter(|p|std::fs::symlink_metadata(p).is_ok());
        if retained.is_none() && !runtime_ready && std::fs::symlink_metadata(&path).is_ok() {retained=Some(path.clone());}
        portable=Some(path);
        Ok(models_ready && runtime_ready)
    })();
    let problem = match (&result,&retained) {
        (Ok(true),_) => String::new(),
        (Ok(false),Some(path)) => format!("已保留舊環境中的額外或變更檔案：{}。重新安裝將使用全新資料夾。",path.display()),
        (Ok(false),None) => "創作工作室環境或模型尚未就緒。".into(),
        (Err(e),_) => e.clone(),
    };
    json!({"ready":result.as_ref().is_ok_and(|ready|*ready),"items":rows,"root":root,"models":models,
        "problem":problem,"environment":portable,"retained":retained})
}

fn reserve(path: &Path, pending: u64) -> Result<()> {
    let disk = local::disk_root(path)?;
    let floor = if disk.eq_ignore_ascii_case("E:\\") { RESERVE } else { 0 };
    if local::free(&disk)? < floor.saturating_add(pending) {
        return Err(format!("{disk} 空間不足。E 槽安裝後須保留至少 200 GiB。"));
    }
    Ok(())
}

pub fn install(models: &Path, cancel: &AtomicBool, progress: &dyn Fn(u32, String)) -> Result<()> {
    stopped(cancel)?;
    let root = Path::new(ROOT);
    let model_disk = local::disk_root(models)?;
    let mut items = catalog()?;
    let archive = items.remove(items.iter().position(Item::package).ok_or("缺少創作環境套件。")?);
    let total_catalog = items.iter().map(|item| item.size).sum::<u64>() + archive.size;
    let mut paths = Dirs::default();
    paths.walk(root, true)?;
    if models.ancestors().any(|path| path.to_string_lossy().replace('/',"\\")
        .eq_ignore_ascii_case(ROOT)) {
        return Err("模型庫不能設在創作工作室的專用目錄內。".into());
    }
    let _lock = local::lock(&root.join(".nexaforge-studio.lock"))?;
    let model_state = models.join(".nexaforge-studio");
    let mut pending_models = 0u64;
    for item in &items {
        let target = item.target(root, models);
        if !present(&target, Some(item.size))? {
            pending_models += download::remaining(&model_state, item)?;
        }
    }
    let archive_target = archive.target(root,models);
    let current=portable_root()?;
    let ready = environment(&current)?;
    let pending_archive = if ready || present(&archive_target,Some(archive.size))? { 0 }
        else { download::remaining(&root.join(".nexaforge-downloads"), &archive)? };
    reserve(root, pending_archive + if model_disk.eq_ignore_ascii_case("E:\\") { pending_models } else { 0 })?;
    if !model_disk.eq_ignore_ascii_case("E:\\") { reserve(models,pending_models)?; }

    progress(0, "正在檢查創作工作室。".into());
    let pending_e=if model_disk.eq_ignore_ascii_case("E:\\") {pending_models} else {0};
    if !ready {
        let target=choose_target(root,&current)?;
        let package = download::obtain(&archive, &archive_target, &root.join(".nexaforge-downloads"),
            cancel, &|n| progress((n * 15 / archive.size) as u32, "正在取得 ComfyUI 環境。".into()))?;
        progress(15, "正在驗證壓縮檔並解壓。".into());
        if target!=current {set_portable(root,&target,Some(&current))?;}
        archive::extract(root,&target,&archive_target,package,&archive,total_catalog,pending_e,cancel)?;
        if target!=current {
            progress(20,format!("舊環境保留在 {}。已建立新的獨立環境。",current.display()));
        }
    } else if !archive::has_receipt(&current)? {
        if let Some(mut file)=paths.file(&archive_target,false)? {
            download::verify(&mut file,&archive,cancel)?;
            progress(15,"正在用官方壓縮檔逐一核對現有環境。".into());
            archive::adopt(root,&current,&archive_target,file,&archive,total_catalog,pending_e,cancel,&|done,total| {
                if done%200==0 || done==total {
                    progress(15+(done*4/total.max(1)) as u32,format!("正在比對現有環境，已檢查 {done} / {total} 個檔案。"));
                }
            })?;
        }
    }

    let mut done = 0u64;
    let total = total_catalog - archive.size;
    let mut verified = Vec::new();
    for item in &items {
        stopped(cancel)?;
        let target = item.target(root, models);
        let handle = download::obtain(item,&target,&model_state,cancel,&|n| {
            progress(20 + ((done + n) * 75 / total.max(1)) as u32,format!("正在處理 {}。",item.id));
        })?;
        verified.push(handle);
        done += item.size;
    }
    stopped(cancel)?;
    progress(96,"正在登記共用模型庫。".into());
    register(models,&items)?;
    progress(100,"創作工作室已就緒。".into());
    Ok(())
}

fn registry_entry(document: &mut Value, item: &Item, date: &str) -> Result<bool> {
    let rows = document["models"].as_array_mut().ok_or("models.json 缺少 models 陣列。")?;
    let role = match item.path.split('/').nth(1) {
        Some("text_encoders") => "text_encoder",
        Some("clip_vision") => "image_encoder",
        Some("vae") => "vae",
        _ => "model",
    };
    let trellis = item.id==TRELLIS;
    let (requires,capabilities,tested)=model_profile(&item.id);
    let commercial = if trellis || !matches!(item.license.as_str(),"MIT"|"Apache-2.0"|"BSD-3-Clause")
        {"conditional"} else {"yes"};
    let entry = json!({"id":item.id,"name":item.id,"category":"visual","capabilities":capabilities,"format":"safetensors",
        "quantization":"","files":[{"role":role,"path":item.path,"sizeBytes":item.size,"sha256":item.sha256}],
        "requires":requires,"engines":if tested {vec!["ComfyUI"]} else {vec![]},"license":item.license,"commercialUse":commercial,
        "source":item.url,"addedAt":date});
    let mut matched = None;
    for (at,row) in rows.iter().enumerate() {
        let same_id = row["id"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(&item.id));
        let files = row["files"].as_array();
        let same_path = files.into_iter().flatten().any(|v| v["path"].as_str().is_some_and(|s|
            s.replace('\\',"/").eq_ignore_ascii_case(&item.path)));
        if same_id {
            let exact = row["format"] == "safetensors" && files.is_some_and(|f| f.len()==1 && f[0]["sizeBytes"]==item.size
                && f[0]["sha256"].as_str().is_some_and(|s|s.eq_ignore_ascii_case(&item.sha256))) && same_path;
            if matched.is_some() || !exact { return Err(format!("models.json 的模型識別碼衝突：{}。",item.id)); }
            matched = Some(at);
        } else if same_path { return Err(format!("models.json 已登記此位置：{}。",item.path)); }
    }
    if let Some(at)=matched {
        let row=&mut rows[at];
        if tested {
            let mut changed=false;
            for key in ["requires","capabilities","engines","license","commercialUse"] {
                if row[key]!=entry[key] {row[key]=entry[key].clone(); changed=true;}
            }
            if row["files"][0]["role"]!=role {row["files"][0]["role"]=json!(role); changed=true;}
            return Ok(changed);
        }
        return Ok(false);
    }
    rows.push(entry);
    Ok(true)
}

fn register(models: &Path, items: &[Item]) -> Result<()> {
    let mut dirs = Dirs::default();
    let index = models.join(".nexaforge-store");
    dirs.walk(&index,true)?;
    let _lock = local::lock(&index.join("index.lock"))?;
    let target = models.join("models.json");
    let existing = dirs.file(&target,false)?;
    let replace = existing.is_some();
    let mut document = if let Some(file) = &existing {
        let mut data = Vec::new();
        file.take(MANIFEST_LIMIT+1).read_to_end(&mut data).map_err(local::ioerr)?;
        if data.len() as u64 > MANIFEST_LIMIT { return Err("models.json 太大，已停止登記。".into()); }
        serde_json::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data))
            .map_err(|_| "models.json 無法解析。")?
    } else { json!({"schemaVersion":1,"models":[]}) };
    if document["schemaVersion"].as_u64()!=Some(1) { return Err("models.json 版本不相容。".into()); }
    let mut changed = false;
    let today = local::date();
    for item in items { changed |= registry_entry(&mut document,item,&today)?; }
    if !changed { return Ok(()); }
    let stage = index.join(local::unique("studio-index"));
    let mut file = local::new_file(&stage)?;
    serde_json::to_writer_pretty(&mut file,&document).map_err(|e| format!("無法準備創作模型清單：{e}"))?;
    file.write_all(b"\n").and_then(|_|file.sync_all()).map_err(local::ioerr)?;
    drop(existing);
    local::publish(&file,&target,replace)
}

pub fn remove() -> Result<()> {
    let root = Path::new(ROOT);
    let mut paths = Dirs::default();
    if !paths.walk(root, false)? { return Ok(()); }
    let _lock = local::lock(&root.join(".nexaforge-studio.lock"))?;
    let items = catalog()?;
    let archive = items.iter().find(|item| item.package()).ok_or("缺少創作環境識別資料。")?;
    let current=portable_root()?;
    if archive::remove(root,&current,archive)? {
        set_portable(root,&root.join(local::unique(ALTERNATE_PREFIX)),Some(&current))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_registration_is_idempotent_preserves_other_fields_and_rejects_collision() {
        let items=catalog().unwrap();
        let item=items.iter().find(|i| !i.package()).unwrap();
        let mut manifest=json!({"schemaVersion":1,"custom":123,"models":[{"id":"other","custom":true}]});
        registry_entry(&mut manifest,item,"2026-12-25").unwrap();
        assert_eq!(manifest["custom"],123);
        assert_eq!(manifest["models"][0]["custom"],true);
        let previous=manifest.clone();
        registry_entry(&mut manifest,item,"2026-12-26").unwrap();
        assert_eq!(manifest,previous);
        manifest["models"][1]["files"][0]["sizeBytes"]=json!(0);
        assert!(registry_entry(&mut manifest,item,"2026-12-25").is_err());
    }

    #[test]
    fn trellis_registry_preserves_each_license_and_dependency() {
        let items=catalog().unwrap();
        let main=items.iter().find(|i|i.id==TRELLIS).unwrap();
        let mut manifest=json!({"schemaVersion":1,"models":[]});
        assert!(registry_entry(&mut manifest,main,"2026-12-25").unwrap());
        assert!(!registry_entry(&mut manifest,main,"2026-12-25").unwrap());
        for id in TRELLIS_REQUIRES {
            let item=items.iter().find(|i|i.id==*id).unwrap();
            registry_entry(&mut manifest,item,"2026-12-25").unwrap();
        }
        assert_eq!(manifest["models"][0]["requires"],json!(TRELLIS_REQUIRES));
        assert_eq!(manifest["models"][0]["commercialUse"],"conditional");
        assert_eq!(manifest["models"][1]["files"][0]["role"],"image_encoder");
        assert_eq!(manifest["models"][1]["license"],"DINOv3 License");
        for (id,capabilities,requires) in [
            (FLUX,&["text-to-image","image-edit"][..],FLUX_REQUIRES),
            (WAN,&["image-to-video"][..],WAN_REQUIRES),
        ] {
            let mut manifest=json!({"schemaVersion":1,"models":[]});
            let item=items.iter().find(|i|i.id==id).unwrap();
            registry_entry(&mut manifest,item,"2026-12-25").unwrap();
            assert_eq!(manifest["models"][0]["capabilities"],json!(capabilities));
            assert_eq!(manifest["models"][0]["requires"],json!(requires));
            assert_eq!(manifest["models"][0]["engines"],json!(["ComfyUI"]));
        }
    }

    #[test]
    fn chooses_fresh_environment_and_keeps_old_files_in_place() {
        let root=std::env::temp_dir().join(local::unique("nexa-studio-path-test"));
        let current=root.join(PORTABLE);
        std::fs::create_dir_all(&current).unwrap();
        let original=current.join("kept.txt");
        std::fs::write(&original,b"retained fixture").unwrap();
        let next=choose_target(&root,&current).unwrap();
        assert_ne!(next,current);
        assert!(!next.exists());
        set_portable(&root,&next,Some(&current)).unwrap();
        let state=active(&root).unwrap();
        assert_eq!(root.join(state.name),next);
        assert_eq!(state.retained.as_deref(),Some(PORTABLE));
        assert_eq!(std::fs::read(original).unwrap(),b"retained fixture");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn publishes_registry_on_a_self_created_fixture() {
        let root=std::env::temp_dir().join(local::unique("nexa-studio-test"));
        std::fs::create_dir(&root).unwrap();
        let items=catalog().unwrap();
        let item=items.into_iter().find(|i|!i.package()).unwrap();
        register(&root,std::slice::from_ref(&item)).unwrap();
        let manifest=root.join("models.json");
        let first=std::fs::read(&manifest).unwrap();
        register(&root,std::slice::from_ref(&item)).unwrap();
        assert_eq!(std::fs::read(manifest).unwrap(),first);
        std::fs::remove_dir_all(root).unwrap();
    }
}
