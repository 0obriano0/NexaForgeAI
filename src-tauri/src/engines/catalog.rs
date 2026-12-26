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
    pub layers: Option<u32>,
    pub thinking: bool,
    pub moe: bool,
    pub estimated_gib: f64,
    pub parts:Vec<Part>, pub lazy_bytes:u64,pub expert_bytes:u64,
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
    if &bytes[..4] != b"GGUF" || !matches!(version, 2 | 3) || fields == 0
        || tensors.saturating_mul(24).saturating_add(fields.saturating_mul(13)) >= size.saturating_sub(24)
    {
        return Err("GGUF 檔頭無效或版本不支援。".into());
    }
    Ok(())
}

mod gguf;
#[cfg(test)]
mod shard_tests;

#[derive(Clone, Serialize)]
#[serde(rename_all="camelCase")]
pub struct Part {pub path:PathBuf, pub size_bytes:u64, pub sha256:Option<String>}

fn group(path:&Path)->Result<(String,Vec<PathBuf>),String>{
    let name=path.file_stem().and_then(|n|n.to_str()).ok_or("模型檔名無效。")?;
    let ext=path.extension().and_then(|n|n.to_str()).filter(|n|n.eq_ignore_ascii_case("gguf")).ok_or("請選擇 GGUF 檔案。")?;
    if let Some((prefix,total))=name.rsplit_once("-of-"){
        if let Some((base,index))=prefix.rsplit_once('-'){
            if index.bytes().chain(total.bytes()).all(|b|b.is_ascii_digit()){
                let count=total.parse::<usize>().unwrap_or(0);
                if index.len()!=5||total.len()!=5||!(1..=1024).contains(&count)||base.is_empty(){
                    return Err(format!("{name}.{ext} 的分片檔名或總數無效。"))
                }
                if index!="00001"{return Err(format!("{name}.{ext} 不是第一片，請選擇 {base}-00001-of-{total}.{ext}。"))}
                return Ok((base.into(),(1..=count).map(|i|path.with_file_name(format!("{base}-{i:05}-of-{total}.{ext}"))).collect()))
            }
        }
    }
    Ok((name.into(),vec![path.into()]))
}

fn at(path:&Path,msg:impl std::fmt::Display)->String{
    format!("{}：{msg}",path.file_name().unwrap_or_default().to_string_lossy())
}
fn open(path:&Path)->Result<File,String>{
    local_path(path).map_err(|e|at(path,if e.kind()==io::ErrorKind::NotFound{"找不到檔案，請補齊模型。".into()}else{error(e)}))?;
    if !fs::metadata(path).map_err(|e|at(path,e))?.is_file(){return Err(at(path,"請選擇一般檔案。"))}
    File::open(path).map_err(|e|at(path,e))
}
pub fn inspect(path:&Path)->Result<Model,String>{
    let (name,paths)=group(path)?;
    let mut parts=vec![];
    let mut tensors=std::collections::HashSet::new();
    let mut first=None::<gguf::Info>;
    let (mut size_bytes,mut lazy_bytes,mut expert_bytes)=(0u64,0u64,0u64);
    for (i,p) in paths.iter().enumerate(){
        let mut file=open(p)?;
        let len=file.metadata().map_err(|e|at(p,e))?.len();
        header(&mut file,len).map_err(|e|at(p,e))?;
        file.rewind().map_err(|e|at(p,e))?;
        let info=gguf::read(file,len,&mut tensors).ok_or_else(||at(p,"GGUF 資料不完整、張量重複或分片混用。"))?;
        if paths.len()>1 || info.count.unwrap_or(1)>1 || info.index.unwrap_or(0)!=0{
            if info.index!=Some(i as u32)||info.count!=Some(paths.len() as u32)||info.total.unwrap_or(0)==0{
                return Err(at(p,"分片編號或總數不符，請確認完整檔名及來源。"))
            }
            if let Some(ref base)=first{
                if info.total!=base.total||(!info.arch.is_empty()&&info.arch!=base.arch)||(!info.name.is_empty()&&info.name!=base.name){
                    return Err(at(p,"與第一片的模型資訊不同，可能混入其他組的檔案。"))
                }
            }
        }
        if (i!=0||paths.len()==1)&&info.tensors==0{return Err(at(p,"沒有模型權重。"))}
        size_bytes=size_bytes.checked_add(len).ok_or("檔案大小異常。")?;
        lazy_bytes+=info.lazy;expert_bytes+=info.experts;
        parts.push(Part{path:p.clone(),size_bytes:len,sha256:None});
        if i==0{first=Some(info)}
    }
    let info=first.ok_or("沒有選擇模型。")?;
    if info.total.is_some_and(|n|n as usize!=tensors.len()){
        return Err(at(path,"整組張量總數與第一片不符，請核對各片版本。"))
    }
    if info.arch!="qwen4exp" || !info.moe {lazy_bytes=0;expert_bytes=0}
    let estimated_gib=(size_bytes-lazy_bytes) as f64 /1073741824.*1.15+1.5;
    Ok(Model{name,path:path.into(),size_bytes,parts,lazy_bytes,expert_bytes,layers:info.layers,thinking:info.thinking,moe:info.moe,estimated_gib})
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListedFile { path: String, size_bytes: Option<u64>, sha256: Option<String> }

fn listed(root:&Path,v:&Value)->Result<Model,String>{
    let files:Vec<ListedFile>=v["files"].as_array().ok_or("缺少 files。")?.iter().filter(|f|f["role"]=="model")
    .map(|f|serde_json::from_value(f.clone()).map_err(|_|format!("{} 的檔案欄位格式錯誤。",f["path"]))).collect::<Result<_,_>>()?;
    for f in &files{
        if f.path.split('/').any(|s|s.is_empty()||matches!(s,"."|"..")||s.contains(['\\',':'])){return Err(format!("{} 的路徑無效。",f.path))}
    }
    let first=files.first().ok_or("沒有登記模型檔。")?;
    let path=root.join(&first.path);
    let (_,expected)=group(&path)?;
    for (i,p) in expected.iter().enumerate(){
        let f=files.get(i).ok_or_else(||at(p,"清單缺少這一片。"))?;
        if root.join(&f.path)!=*p{return Err(at(p,format!("清單順序或組別錯誤，請核對 {}。",f.path)))}
        if expected.len()>1&& (f.size_bytes.unwrap_or(0)==0||f.sha256.as_deref().unwrap_or("").is_empty()){
            return Err(at(p,"分片清單須提供大小與 SHA-256。"))
        }
        if let Some(n)=f.size_bytes.filter(|n|*n!=0){
            if open(p)?.metadata().map_err(|e|at(p,e))?.len()!=n{return Err(at(p,format!("檔案大小不符，應為 {n} 位元組。")))}
        }
    }
    if let Some(extra)=files.get(expected.len()){return Err(format!("清單多出不屬於此組的 {}。",extra.path))}
    let mut model=inspect(&path)?;
    for (part,f) in model.parts.iter_mut().zip(files){
        part.sha256=f.sha256.filter(|s|!s.is_empty());
        if part.sha256.as_ref().is_some_and(|s|s.len()!=64||!s.bytes().all(|b|b.is_ascii_hexdigit())){
            return Err(at(&part.path,"清單內的 SHA-256 格式錯誤。"))
        }
    }
    if let Some(name)=v["name"].as_str().filter(|n|!n.trim().is_empty()){model.name=name.into()}
    Ok(model)
}

pub fn scan(root: &Path,warnings:&mut Vec<String>,invalid:&mut Vec<PathBuf>) -> Result<Vec<Model>, String> {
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
    let mut models=vec![];
    for v in manifest.models.into_iter().filter(|v|v["category"]=="llm" && v["format"].as_str().is_some_and(|s|s.eq_ignore_ascii_case("gguf"))){
      match listed(root,&v){
       Ok(model)=>models.push(model),
       Err(e)=>{
        if let Some(files)=v["files"].as_array(){
            for p in files.iter().filter(|f|f["role"]=="model").filter_map(|f|f["path"].as_str()){
                invalid.push(root.join(p));
            }
        }
        warnings.push(format!("{} · {e}",v["name"].as_str().unwrap_or("GGUF")));
       }
      }
    }
    Ok(models)
}

#[cfg(test)]
pub fn verify(model: &Model, free_gib: f64) -> Result<(), String> {
    verify_budget(model,free_gib,model.estimated_gib,None).map(drop)
}
pub fn verify_budget(model:&Model,free_gib:f64,needed:f64,cancel:Option<&std::sync::atomic::AtomicBool>)->Result<Vec<File>,String>{
    if !free_gib.is_finite() || free_gib < 0.0 { return Err("無法取得可用顯示記憶體。".into()); }
    if free_gib < needed {
        return Err(format!("可用顯示記憶體 {free_gib:.2} GiB，模型預估需要 {:.2} GiB。", needed));
    }
    // Hold each handle until the server is ready, including while hashing later shards.
    let mut guards=Vec::new();
    for part in &model.parts {
        let mut file=pin(part)?;
        if let Some(expected)=&part.sha256 {
            let actual=digest(&mut file,part,cancel)?;
            if !actual.eq_ignore_ascii_case(expected) {
                return Err(at(&part.path,"SHA-256 不符，檔案可能損壞或混入不同版本，已取消啟動。"))
            }
        }
        guards.push(file);
    }
    Ok(guards)
}

fn pin(part:&Part)->Result<File,String>{
    use std::os::windows::fs::OpenOptionsExt;
    local_path(&part.path).map_err(|e|at(&part.path,e))?;
    let file=File::options().read(true).share_mode(1).open(&part.path).map_err(|e|at(&part.path,e))?;
    if file.metadata().map_err(|e|at(&part.path,e))?.len()!=part.size_bytes{
        return Err(at(&part.path,"檔案大小已變更，請重新掃描。"))
    }
    Ok(file)
}

pub fn baseline(model:&mut Model)->Result<(),String>{
    if model.parts.len()>1{
        for part in &mut model.parts {
            part.sha256=Some(digest(&mut pin(part)?,part,None)?);
        }
    }
    Ok(())
}

fn digest(file:&mut File,part:&Part,cancel:Option<&std::sync::atomic::AtomicBool>)->Result<String,String>{
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        if cancel.is_some_and(|flag|flag.load(std::sync::atomic::Ordering::Acquire)){return Err("已取消啟動。".into())}
        let count = file.read(&mut buffer).map_err(|e|at(&part.path,e))?;
        if count == 0 { break; }
        hash.update(&buffer[..count]);
    }
    let actual: String = hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(actual)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_skips_lists_and_requires_an_explicit_thinking_template() {
        fn string(b:&mut Vec<u8>,value:&str) {
            b.extend_from_slice(&(value.len() as u64).to_le_bytes());
            b.extend_from_slice(value.as_bytes());
        }
        for (template,enabled) in [("plain",false),("{% if enable_thinking %}",true)] {
            let mut b=vec![0u8;16];
            b.extend_from_slice(&4u64.to_le_bytes());
            string(&mut b,"general.architecture");
            b.extend_from_slice(&8u32.to_le_bytes());
            string(&mut b,"qwen3moe");
            string(&mut b,"general.tags");
            b.extend_from_slice(&9u32.to_le_bytes());
            b.extend_from_slice(&8u32.to_le_bytes());
            b.extend_from_slice(&2u64.to_le_bytes());
            string(&mut b,"enable_thinking");
            string(&mut b,"second");
            string(&mut b,"qwen3moe.block_count");
            b.extend_from_slice(&4u32.to_le_bytes());
            b.extend_from_slice(&48u32.to_le_bytes());
            string(&mut b,"tokenizer.chat_template");
            b.extend_from_slice(&8u32.to_le_bytes());
            string(&mut b,template);
            let meta=gguf::read(b.as_slice(),4096,&mut Default::default()).unwrap();
            assert_eq!((meta.layers,meta.thinking,meta.moe),(Some(48),enabled,true));
        }
    }

    #[test]
    fn scans_only_listed_models_and_rechecks_before_loading() {
        let root = std::env::temp_dir().join(format!("nexaforge-catalog-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&root).unwrap();
        assert!(scan(&root,&mut vec![],&mut vec![]).unwrap().is_empty());
        let mut bytes = [0; 128];
        bytes[..4].copy_from_slice(b"GGUF");
        bytes[4] = 3;
        bytes[8] = 1;
        bytes[16] = 1;
        bytes[37]=1;bytes[45]=b'x';bytes[46]=1;bytes[50]=1;
        fs::write(root.join("chat.gguf"), bytes).unwrap();
        let entry = |path: &str| serde_json::json!({
            "name":"測試模型","category":"llm","format":"gguf",
            "files":[{"role":"model","path":path,"sha256":"0".repeat(64)}]
        });
        let auxiliary = serde_json::json!({
            "category":"auxiliary","format":"gguf","files":[{"role":"mmproj","path":"missing.gguf"}]
        });
        fs::write(root.join("models.json"),serde_json::json!({"models":[entry("chat.gguf"),auxiliary]}).to_string()).unwrap();
        let mut warnings=Vec::new();
        let mut invalid=Vec::new();
        assert_eq!(scan(&root,&mut warnings,&mut invalid).unwrap().len(),1);
        assert!(warnings.is_empty() && invalid.is_empty());
        let manifest = serde_json::json!({"models":[entry("chat.gguf"), entry("../outside.gguf"), false]});
        fs::write(root.join("models.json"), manifest.to_string()).unwrap();
        let models = scan(&root,&mut vec![],&mut vec![]).unwrap();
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
