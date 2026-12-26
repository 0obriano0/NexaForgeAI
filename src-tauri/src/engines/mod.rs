pub mod catalog;
pub mod runtime;
use crate::{hardware, settings};
use catalog::Model;
use runtime::Runtime;
use serde::Serialize;
use sha2::{Digest,Sha256};
use std::{collections::BTreeMap, fs, io::Read, os::windows::fs::MetadataExt, path::{Path,PathBuf},
    sync::{Arc,Mutex,MutexGuard,TryLockError,atomic::{AtomicBool,AtomicUsize,Ordering}},
    thread,time::Duration};

#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub struct EngineInfo {
    dir: PathBuf,
    verified: bool,
    problem: Option<String>,
    bytes: u64,
}

#[derive(Serialize)]
pub struct Library {
    pub(crate) models: Vec<Model>,
    warnings: Vec<String>,
    #[serde(skip)]
    invalid: Vec<PathBuf>,
}

pub struct Manager {
    pub auto_moe: std::sync::atomic::AtomicBool,
    pub cancelled: std::sync::atomic::AtomicBool,
    pub chat_cancelled: AtomicBool,
    pub exclusive: Mutex<()>,
    pub gpu: Mutex<()>,
    pub backup_error: Mutex<Option<String>>,
    pub runtime: Runtime,
    pub db: PathBuf,
    manual: Mutex<Vec<Model>>,
    gate: Mutex<()>,
    generation: AtomicUsize,
}
pub type Shared = Arc<Manager>;

fn default_dir() -> PathBuf {
    let cache = settings::Settings::default().cache_dir;
    Path::new(&cache).parent().unwrap_or(Path::new("")).join(r"engines\llama.cpp\b13368")
}

fn local(path:&Path) -> Result<(),String> {
    if !hardware::fixed_drives().iter().any(|d| path.starts_with(d)) ||
        path.components().any(|c| matches!(c,std::path::Component::ParentDir)) {
        return Err("請選擇本機固定磁碟的引擎資料夾。".into())
    }
    for p in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        let meta=fs::symlink_metadata(p).map_err(|e|format!("無法存取引擎位置：{e}"))?;
        if meta.file_attributes() & 0x400 != 0 { return Err("引擎路徑不可含重新導向連結。".into()) }
    }
    Ok(())
}

// Only the server and its matching, official DLL set are trusted. Never probe
// an unknown executable by running it with --version.
fn validate(dir:&Path) -> Result<u64,String> {
    local(dir)?;
    let expected:BTreeMap<String,String> = serde_json::from_str(include_str!("b13368.json"))
        .map_err(|_|"引擎校驗清單錯誤。")?;
    let io=|e|format!("無法驗證引擎：{e}");
    for file in fs::read_dir(dir).map_err(io)? {
        let file=file.map_err(io)?;
        let name=file.file_name().to_string_lossy().to_string();
        if name.to_ascii_lowercase().ends_with(".dll") && !expected.contains_key(&name) {
            return Err("資料夾含非官方 DLL，請使用乾淨的 b13368 目錄。".into())
        }
    }
    let mut total=0;
    let mut buf=vec![0u8;1024*1024];
    for (name,digest) in expected {
        let path=dir.join(&name);
        let meta=fs::symlink_metadata(&path).map_err(|e|format!("缺少或無法開啟 {name}：{e}"))?;
        if !meta.is_file() || meta.file_attributes() & 0x400 != 0 {
            return Err(format!("{name} 並非一般檔案。"))
        }
        let mut file=fs::File::open(path).map_err(io)?;
        let mut hash=Sha256::new();
        loop {
            let n=file.read(&mut buf).map_err(io)?;
            if n==0 {break}
            hash.update(&buf[..n]);
            total+=n as u64;
        }
        let actual:String=hash.finalize().iter().map(|v|format!("{v:02x}")).collect();
        if actual!=digest { return Err(format!("{name} SHA-256 與官方 b13368 版本不符。")) }
    }
    Ok(total)
}

// Keep in sync with src/chats.ts. Only expert tensors leave the GPU.
const RESERVE:f64=1.5;
fn expert_budget(size:f64,experts:f64,ctx:u32,total:u32,cpu:u32)->(f64,f64){
    let host=experts*cpu as f64/total as f64;
    ((size-host)*1.02+0.85+ctx as f64/8192.*0.60,host*1.08+1.+(size*0.2).min(3.25))
}

fn same(a:&Path,b:&Path)->bool{
 a==b || a.to_string_lossy().replace('/',"\\").eq_ignore_ascii_case(&b.to_string_lossy().replace('/',"\\"))
}
impl Manager {
    pub(crate) fn vision_executable(&self)->Result<PathBuf,String> {
        let dir=self.location();
        validate(&dir)?;
        Ok(dir.join("llama-server.exe"))
    }

    pub fn new(folder:PathBuf)->Shared {
        Arc::new(Self{auto_moe:false.into(),backup_error:Mutex::default(),exclusive:Mutex::default(),
            gpu:Mutex::default(),cancelled:false.into(),chat_cancelled:false.into(),runtime:Runtime::new(folder.join("logs")), db:folder.join("settings.sqlite3"),
            manual:Mutex::default(),gate:Mutex::default(),generation:AtomicUsize::new(0)})
    }

    fn location(&self)->PathBuf {
        fs::read_to_string(self.db.with_file_name("engine-path.txt"))
            .map(PathBuf::from).unwrap_or_else(|_|default_dir())
    }

    // The architecture table was exported from this exact b13368 library.
    // Do not load any DLL when browsing. Full engine validation still runs on start.
    pub(crate) fn architecture_table(&self)->Option<&'static str>{
        let dir=self.location();
        local(&dir).ok()?;
        let hashes:BTreeMap<String,String>=serde_json::from_str(include_str!("b13368.json")).ok()?;
        if hashes.get("llama.dll")? != "626c7a7d36af55e49eafafa7027006d3acce3514330be559d9c49376d7251d8e" {return None}
        for name in ["llama.dll","llama-server.exe","llama-server-impl.dll"] {
            let path=dir.join(name);
            let meta=fs::symlink_metadata(&path).ok()?;
            if !meta.is_file() || meta.file_attributes() & 0x400 != 0 || meta.len()>64*1024*1024 {return None}
            let mut f=fs::File::open(path).ok()?;
            let mut buf=vec![0u8;1024*1024];
            let mut hash=Sha256::new();
            loop {
                let n=f.read(&mut buf).ok()?;
                if n==0 {break}
                hash.update(&buf[..n]);
            }
            let actual:String=hash.finalize().iter().map(|v|format!("{v:02x}")).collect();
            if &actual!=hashes.get(name)? {return None}
        }
        Some(include_str!("b13368-architectures.txt"))
    }

    pub fn info(&self,selected:Option<PathBuf>)->Result<EngineInfo,String> {
        let dir=selected.clone().unwrap_or_else(||self.location());
        let result=validate(&dir);
        if selected.is_none() {
            if let Err(e)=&result { self.runtime.record(e); }
        }
        if selected.is_some() {
            result.as_ref().map_err(Clone::clone)?;
            fs::write(self.db.with_file_name("engine-path.txt"),dir.to_str().ok_or("無法儲存此路徑。")?)
                .map_err(|e|format!("無法儲存引擎位置：{e}"))?;
            self.runtime.record("已匯入並驗證 llama.cpp b13368。");
        }
        Ok(EngineInfo{dir,verified:result.is_ok(),bytes:result.as_ref().copied().unwrap_or(0),problem:result.err()})
    }

    pub fn library(&self)->Result<Library,String>{
        let current=settings::load(&self.db)?.model_dir;
        let shared=settings::Settings::default().model_dir;
        let mut models=vec![];
        let mut warnings=vec![];
        let mut invalid=vec![];
        let mut roots=vec![current.clone()];
        if !current.eq_ignore_ascii_case(&shared) {roots.push(shared)}
        for root in roots.into_iter().filter(|s|!s.is_empty()) {
            match catalog::scan(Path::new(&root),&mut warnings,&mut invalid) {
                Ok(entries)=>for entry in entries {if !models.iter().any(|m:&Model|same(&m.path,&entry.path)){models.push(entry)}},
                Err(e)=>{ self.runtime.record(&e); warnings.push(e) }
            }
        }
        for item in self.manual.lock().unwrap().iter() {
            if !invalid.iter().any(|p|same(p,&item.path)) && !models.iter().any(|m|same(&m.path,&item.path)) {models.push(item.clone())}
        }
        Ok(Library{models,warnings,invalid})
    }

    pub fn pick(&self,path:PathBuf)->Result<Model,String>{
        let mut model=catalog::inspect(&path)?;
        let library=self.library()?;
        if let Some(listed)=library.models.iter().find(|m|same(&m.path,&path)) {
            if listed.parts.len()>1 {catalog::verify_budget(listed,0.,0.,None)?;}
            return Ok(listed.clone())
        }
        if library.invalid.iter().any(|p|same(p,&path)){return Err(library.warnings.join("\n"))}
        catalog::baseline(&mut model)?;
        if model.parts.len()>1 {
            // A copied first shard still identifies a registered model.
            if let Some(known)=library.models.iter().find(|m|m.parts.len()>1 && m.parts[0].sha256==model.parts[0].sha256){
                for (part,expected) in model.parts.iter().zip(&known.parts) {
                    if part.size_bytes!=expected.size_bytes || part.sha256!=expected.sha256 {
                        return Err(format!("{} 大小或 SHA-256 與已登記的模型組不符。",part.path.display()))
                    }
                }
            }
        }
        let mut manual=self.manual.lock().unwrap();
        if !manual.iter().any(|m|m.path==model.path) {manual.push(model.clone())}
        Ok(model)
    }

    pub fn start(&self,path:PathBuf,restart:bool,ctx:u32,layers:Option<u32>,cpu_moe:Option<u32>,automatic:bool)->Result<(),String>{
        self.start_with_cancel(path,restart,ctx,layers,cpu_moe,automatic,&self.cancelled)
    }

    // Callers that also need exclusive take it before waiting for the GPU.
    // The studio takes only gpu, so its stop() cannot depend on exclusive.
    pub(crate) fn wait_gpu(&self,cancel:&AtomicBool,on_wait:impl FnOnce())->Result<Option<MutexGuard<'_,()>>,String>{
        let mut on_wait=Some(on_wait);
        while !cancel.load(Ordering::Acquire) {
            match self.gpu.try_lock() {
                Ok(guard)=>return Ok((!cancel.load(Ordering::Acquire)).then_some(guard)),
                Err(TryLockError::Poisoned(_))=>return Err("GPU 工作鎖定異常，請重新啟動程式。".into()),
                Err(TryLockError::WouldBlock)=>{
                    if let Some(notify)=on_wait.take(){notify();}
                    thread::sleep(Duration::from_millis(25));
                }
            }
        }
        Ok(None)
    }

    pub(crate) fn start_with_cancel(&self,path:PathBuf,restart:bool,ctx:u32,layers:Option<u32>,cpu_moe:Option<u32>,automatic:bool,cancel:&AtomicBool)->Result<(),String>{
        if cancel.load(Ordering::Acquire){return Err("已取消啟動。".into())}
        let generation=self.generation.load(Ordering::SeqCst);
        let library=self.library()?;
        let model=library.models.into_iter().find(|m|same(&m.path,&path))
            .ok_or_else(||format!("模型已變更或不在清單中，請重新整理。{}",library.warnings.join("\n")))?;
        if !(512..=65536).contains(&ctx){return Err("上下文範圍是 512 至 65536。".into())}
        if layers.is_some_and(|n|n==0 || n>=model.layers.unwrap_or(0)){
            return Err("混合模式須指定少於模型總層數的正整數。".into())
        }
        if (automatic || cpu_moe.is_some()) && (!model.moe || layers.is_some() || model.layers.is_none()
            || cpu_moe.is_some_and(|n| n==0 || n>model.layers.unwrap_or(0))) {
            return Err("專家分載只適用於可辨識層數的 MoE 模型，不能同時使用整層分載。".into())
        }
        let dir=self.location();
        validate(&dir)?;
        if restart {
            let _gate=self.gate.lock().unwrap();
            if generation!=self.generation.load(Ordering::SeqCst){return Err("已取消啟動。".into())}
            self.runtime.stop()?;
        }
        let snapshot=hardware::snapshot()?;
        let free=snapshot.vram_free.ok_or("無法取得可用顯示記憶體，已取消啟動。")?;
        let size=(model.size_bytes-model.lazy_bytes) as f64/1073741824.0;
        let experts=if model.expert_bytes>0{model.expert_bytes as f64/1073741824.}else{size*0.91};
        let total=model.layers.unwrap_or(1);
        let cpu_moe=if automatic {
            // Re-evaluate after the previous engine releases VRAM.
            (0..=total).find(|&n|expert_budget(size,experts,ctx,total,n).0+RESERVE<=free)
                .ok_or("可用顯示記憶體不足以保留安全空間，請縮短上下文或改用整層分載。")
                .map(|n|(n>0).then_some(n))?
        } else {cpu_moe};
        let (vram,ram)=if automatic||cpu_moe.is_some(){
            expert_budget(size,experts,ctx,total,cpu_moe.unwrap_or(0))
        }else{
            let ratio=layers.map_or(1.,|n|n as f64/total as f64);
            (size*ratio*1.05+1.25+ctx as f64/8192.*1.2,size*(1.-ratio)*1.08+1.0)
        };
        let safety=if model.lazy_bytes>0 {4.0}else{0.0};
        let needed=vram+if automatic||cpu_moe.is_some()||model.lazy_bytes>0{RESERVE}else{0.};
        let check_ram=|available:Option<f64>| {
            if available.is_none_or(|free|free<ram+safety){return Err(format!("系統記憶體不足或無法取得，預估需要 {ram:.2} GiB，另預留 {safety:.1} GiB。"))}
            Ok(())
        };
        check_ram(snapshot.ram_free)?;
        let _pinned=catalog::verify_budget(&model,free,needed,Some(cancel))?;
        if model.lazy_bytes>0 {
            let now=hardware::snapshot()?;
            check_ram(now.ram_free)?;
            if now.vram_free.is_none_or(|free|free<needed){return Err("驗證期間可用顯示記憶體減少，已取消啟動。".into())}
            self.runtime.record(&format!("PLE 按需讀取，預估 RAM {ram:.2} GiB，另保留 {safety:.1} GiB。"));
        }
        if cancel.load(Ordering::Acquire)||generation!=self.generation.load(Ordering::SeqCst){return Err("已取消啟動。".into())}
        self.runtime.start_config(dir.join("llama-server.exe"),model.path,model.name,ctx,layers,cpu_moe)?;
        self.auto_moe.store(automatic,Ordering::Release);
        Ok(())
    }
    pub fn stop(&self)->Result<(),String>{
        let _gate=self.gate.lock().unwrap();
        self.generation.fetch_add(1,Ordering::SeqCst);
        self.runtime.stop()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gpu_wait_notifies_once_then_acquires_after_release() {
        let manager=Manager::new(std::env::temp_dir().join("nexa-gpu-wait-test"));
        let studio=manager.gpu.lock().unwrap();
        let (notify,waiting)=std::sync::mpsc::channel();
        thread::scope(|scope| {
            let worker=scope.spawn(|| {
                let cancel=AtomicBool::new(false);
                assert!(manager.wait_gpu(&cancel,||notify.send(()).unwrap()).unwrap().is_some());
            });
            let result=waiting.recv_timeout(Duration::from_secs(3));
            drop(studio);
            result.unwrap();
            worker.join().unwrap();
        });
        assert!(waiting.try_recv().is_err());
        assert!(manager.gpu.try_lock().is_ok());
    }

    #[test]
    fn experts_leave_a_safety_margin(){
        let size=18556686752_f64/1073741824.;
        let a=expert_budget(size,size*0.91,8192,48,39);
        let b=expert_budget(size,size*0.91,8192,48,34);
        assert!(a.0<b.0 && a.1>b.1);
        assert!(b.0+RESERVE<9.3 && expert_budget(size,size*0.91,8192,48,33).0+RESERVE>9.3);
    }

    #[test]
    fn pinned_server_and_cuda_libraries() {
        let files:BTreeMap<String,String>=serde_json::from_str(include_str!("b13368.json")).unwrap();
        for file in ["llama-server.exe","llama-server-impl.dll","ggml-cuda.dll","cudart64_13.dll","llama.dll"] {
            assert_eq!(files[file].len(),64)
        }
        assert!(validate(Path::new(r"\\invalid\engine")).is_err());
    }
}
