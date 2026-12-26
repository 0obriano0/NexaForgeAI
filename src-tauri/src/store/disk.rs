use super::{Offer,Part};
mod ownership;
use serde_json::{json,Value};
use sha2::{Digest,Sha256};
use std::{collections::HashSet,fs::{self,File,OpenOptions},io::{self,Read,Write},
    os::windows::{ffi::OsStrExt,fs::OpenOptionsExt,io::AsRawHandle},
    path::{Component,Path,PathBuf,Prefix},time::{SystemTime,UNIX_EPOCH}};
type Result<T> = std::result::Result<T,String>;
const STORE:&str=".nexaforge-store";
const NO_FOLLOW:u32=0x00200000;
const DIRECTORY:u32=0x02000000;
const READ:u32=1;
const WRITE:u32=2;
const DELETE:u32=4;

#[repr(C)]
#[derive(Default)]
struct HandleInfo {
    attributes:u32, creation:[u32;2], access:[u32;2], modified:[u32;2], volume:u32,
    size_high:u32, size_low:u32, links:u32, index_high:u32, index_low:u32,
}
#[link(name="kernel32")]
unsafe extern "system" {
    fn GetFileInformationByHandle(h:*mut std::ffi::c_void,info:*mut HandleInfo)->i32;
    fn GetDiskFreeSpaceExW(root:*const u16,avail:*mut u64,total:*mut u64,free:*mut u64)->i32;
    fn SetFileAttributesW(path:*const u16,flags:u32)->i32;
    fn GetDriveTypeW(root:*const u16)->u32;
}
fn wide(path:&Path)->Vec<u16> { path.as_os_str().encode_wide().chain(Some(0)).collect() }
fn ioerr(e:io::Error)->String { format!("無法存取模型庫：{e}") }
fn last_error()->String { ioerr(io::Error::last_os_error()) }
fn inspect_handle(file:&File,dir:bool)->Result<HandleInfo> {
    let mut info=HandleInfo::default();
    if unsafe {GetFileInformationByHandle(file.as_raw_handle(),&mut info)}==0 {return Err(last_error());}
    if info.attributes & 0x400!=0 || (info.attributes & 0x10!=0)!=dir || (!dir && info.links!=1) {
        return Err("模型庫路徑含有連結、硬連結或不相符的檔案類型。".into());
    }
    Ok(info)
}
pub(crate) fn normal(s:&str)->bool {
    let stem=s.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    !s.is_empty() && !s.ends_with([' ','.']) && !s.chars().any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
        && !matches!(stem.as_str(),"CON"|"PRN"|"NUL"|"AUX"|"CONIN$"|"CONOUT$"|"CLOCK$")
        && !["COM","LPT"].iter().any(|p| stem.strip_prefix(p).is_some_and(|n| matches!(n,"¹"|"²"|"³") || n.len()==1 && n.as_bytes()[0].is_ascii_digit()))
}
fn ascii_component(s:&str)->bool { normal(s) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b)) }
fn local(root:&Path)->Result<()> {
    let Some(Component::Prefix(prefix))=root.components().next() else {return Err("請選擇本機模型庫的完整路徑。".into())};
    let Prefix::Disk(letter)=prefix.kind() else {return Err("模型庫須位於本機固定磁碟。".into())};
    if !root.is_absolute() || root.components().any(|c| match c {
        Component::ParentDir => true, Component::Normal(s) => !s.to_str().is_some_and(normal), _=>false,
    }) || unsafe { GetDriveTypeW(wide(Path::new(&format!("{}:\\",letter as char))).as_ptr()) } !=3 {
        return Err("請選擇本機固定磁碟上的安全模型庫路徑。".into());
    }
    Ok(())
}
pub(crate) struct Dirs(Vec<File>);
impl Dirs {
    pub(crate) fn new()->Self {Self(Vec::new())}
    pub(crate) fn walk(&mut self,path:&Path,create:bool)->Result<PathBuf> {
        local(path)?;
        let mut closest=PathBuf::new();
        for dir in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
            let open=|| File::options().access_mode(0x80).share_mode(READ|WRITE).custom_flags(NO_FOLLOW|DIRECTORY).open(dir);
            let file=match open() {
                Ok(f)=>f,
                Err(e) if e.kind()==io::ErrorKind::NotFound && create =>{
                    match fs::create_dir(dir) {
                        Ok(())=>(), Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>(), Err(e)=>return Err(ioerr(e)),
                    }
                    open().map_err(ioerr)?
                }
                Err(e) if e.kind()==io::ErrorKind::NotFound =>break,
                Err(e)=>return Err(ioerr(e)),
            };
            inspect_handle(&file,true)?;
            self.0.push(file);
            closest=dir.to_owned();
        }
        Ok(closest)
    }
}
pub(crate) fn existing(path:&Path,share:u32)->Result<Option<File>> {
    match File::options().read(true).share_mode(share).custom_flags(NO_FOLLOW).open(path) {
        Ok(f)=>{inspect_handle(&f,false)?;Ok(Some(f))}
        Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(None),
        Err(e)=>Err(ioerr(e)),
    }
}
fn exists(path:&Path)->Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_)=>Ok(true),Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(false),Err(e)=>Err(ioerr(e))
    }
}
struct Plan {key:String,store:PathBuf,stage:PathBuf,final_dir:PathBuf,names:Vec<String>}
impl Plan {
    fn new(root:&Path,o:&Offer)->Result<Self> {
        local(root)?;
        let (owner,repo)=o.repo.split_once('/').ok_or("模型來源缺少發布者。")?;
        if ![owner,repo,&o.quant,&o.revision].into_iter().all(ascii_component)
            || o.parts.is_empty() || o.parts.len()>1024 {return Err("來源、版本、量化或分片清單無效。".into());}
        let mut names=Vec::new();
        let mut seen=HashSet::new();
        for p in &o.parts {
            let name=p.name.rsplit('/').next().unwrap_or("");
            if !p.name.split('/').all(normal) || !name.to_ascii_lowercase().ends_with(".gguf")
                || !seen.insert(name.to_uppercase()) || p.bytes==0 || p.sha256.len()!=64 || !p.sha256.bytes().all(|b|b.is_ascii_hexdigit()) {
                return Err("GGUF 分片路徑重複、無效，或缺少大小與 SHA-256。".into());
            }
            names.push(name.to_owned());
        }
        let identity=serde_json::to_vec(&(&o.repo,&o.revision,&o.quant,&o.parts)).map_err(|_|"模型識別資料無效。")?;
        let key=hex(&Sha256::digest(identity));
        let store=root.join(STORE);
        let stage=store.join(&key).join("payload");
        let final_dir=root.join("llm").join(repo).join(format!("{}-{}",o.quant,&key[..16]));
        Ok(Self{key,stage,store,final_dir,names})
    }
    fn paths(&self,dir:&Path)->Vec<PathBuf>{self.names.iter().map(|s|dir.join(s)).collect()}
    fn receipt(&self)->PathBuf{self.store.join(format!("{}.receipt",self.key))}
}
pub fn destination(root:&Path,o:&Offer)->Result<PathBuf> {
    let p=Plan::new(root,o)?;
    let mut dirs=Dirs::new();
    dirs.walk(&p.final_dir,false)?;
    let first=p.final_dir.join(&p.names[0]);
    existing(&first,READ|WRITE|DELETE)?;
    Ok(first)
}
pub fn available(root:&Path)->Result<u64> {
    let mut dirs=Dirs::new();
    let closest=dirs.walk(root,false)?;
    let mut avail=0;
    if unsafe { GetDiskFreeSpaceExW(wide(&closest).as_ptr(),&mut avail,std::ptr::null_mut(),std::ptr::null_mut()) }==0 {return Err(last_error())}
    Ok(avail)
}
fn lock_store(p:&Plan)->Result<(Dirs,File)> {
    let mut dirs=Dirs::new();
    dirs.walk(&p.store,true)?;
    let attrs=inspect_handle(dirs.0.last().ok_or("暫存目錄不存在。")?,true)?.attributes;
    if attrs & 2==0 && unsafe {SetFileAttributesW(wide(&p.store).as_ptr(),attrs|2)}==0 {return Err(last_error());}
    let lock=File::options().read(true).write(true).create(true).truncate(false)
        .share_mode(0).custom_flags(NO_FOLLOW).open(p.store.join("index.lock")).map_err(ioerr)?;
    inspect_handle(&lock,false)?;
    Ok((dirs,lock))
}
pub struct StageFile {file:File,_dirs:Dirs,_manifest:Option<File>}
impl std::ops::Deref for StageFile {type Target=File;fn deref(&self)->&File{&self.file}}
impl std::ops::DerefMut for StageFile {fn deref_mut(&mut self)->&mut File{&mut self.file}}
pub fn open_stage(root:&Path,o:&Offer,index:usize)->Result<StageFile> {
    let p=Plan::new(root,o)?;
    ownership::open(root,&p,index)
}
pub fn retained(root:&Path,o:&Offer)->Result<u64> {
    ownership::fragments(root,o,false)
}
pub fn cleanup(root:&Path,o:&Offer)->Result<u64> {
    ownership::fragments(root,o,true)
}
pub fn quarantine(root:&Path,o:&Offer,index:usize)->Result<()> {
    let p=Plan::new(root,o)?;
    let name=p.names.get(index).ok_or("分片序號超出範圍。")?;
    let (mut dirs,_lock)=lock_store(&p)?;
    if dirs.walk(&p.stage,false)?!=p.stage {return Err("暫存資料夾不存在。".into());}
    let mut checked=ownership::Checked::new(root,&p)?;
    let file=File::options().access_mode(0x80|0x10000).share_mode(READ)
        .custom_flags(NO_FOLLOW).open(p.stage.join(name)).map_err(ioerr)?;
    checked.check(&p,&p.stage.join(name),&file)?;
    let task=p.stage.parent().ok_or("暫存路徑無效。")?;
    let stamp=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|"系統時間無效。")?.as_nanos();
    for sequence in 0..1024 {
        let target=task.join(format!("part-{index}-{stamp}-{sequence}.bad"));
        if !exists(&target)? {
            checked.plan_bad(&p,&target,&file)?;
            return rename_handle(&file,&target);
        }
    }
    Err("無法配置新的隔離檔名。".into())
}

fn read_json(file:&File)->Result<Value> {
    let mut bytes=Vec::new();
    file.take(64*1024*1024+1).read_to_end(&mut bytes).map_err(ioerr)?;
    if bytes.len()>64*1024*1024 {return Err("模型庫清單超過 64 MiB。".into());}
    serde_json::from_slice(bytes.strip_prefix(&[239,187,191]).unwrap_or(&bytes)).map_err(|e|format!("JSON 檔案無法解析：{e}"))
}
fn manifest(root:&Path)->Result<(Option<File>,Value)> {
    let pin=existing(&root.join("models.json"),READ|DELETE)?;
    let data=match &pin {Some(f)=>read_json(f)?,None=>json!({"schemaVersion":1,"models":[]})};
    if data["schemaVersion"].as_u64()!=Some(1) || !data["models"].is_array() {
        return Err("models.json 格式或版本不相容。".into());
    }
    Ok((pin,data))
}
fn write_json(store:&Path,target:&Path,value:&Value,replace:bool)->Result<()> {
    let stamp=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|"系統時間無效。")?.as_nanos();
    let temp=store.join(format!(".write-{}-{stamp}.tmp",std::process::id()));
    let mut f=File::options().create_new(true).write(true).access_mode(0x40000000|0x10000)
        .share_mode(0).custom_flags(NO_FOLLOW).open(&temp).map_err(ioerr)?;
    serde_json::to_writer_pretty(&mut f,value).map_err(|e|format!("無法寫入清單：{e}"))?;
    f.write_all(b"\n").and_then(|_|f.sync_all()).map_err(ioerr)?;
    rename_to(&f,target,replace)
}

fn date()->String {
    #[link(name="kernel32")] unsafe extern "system" { fn GetLocalTime(t:*mut [u16;8]); }
    let mut t=[0;8];unsafe{GetLocalTime(&mut t)};
    format!("{:04}-{:02}-{:02}",t[0],t[1],t[3])
}
fn entry(root:&Path,p:&Plan,o:&Offer)->Result<Value> {
    let relative=p.final_dir.strip_prefix(root).map_err(|_|"模型路徑超出模型庫。")?.to_string_lossy().replace('\\',"/");
    let files:Vec<_>=o.parts.iter().zip(&p.names).map(|(part,name)|json!({
        "role":"model","path":format!("{relative}/{name}"),"sizeBytes":part.bytes,"sha256":part.sha256.to_ascii_lowercase()
    })).collect();
    Ok(json!({
        "id":format!("nexaforge-{}",p.key),"name":o.title,"category":"llm","capabilities":["chat"],"format":"gguf",
        "quantization":o.quant,"files":files,"requires":[],"engines":[],"license":o.license,"commercialUse":o.commercial,
        "source":format!("https://huggingface.co/{}/tree/{}",o.repo,o.revision),"addedAt":date(),
        "repo":o.repo,"revision":o.revision,"storeKey":o.key()
    }))
}

// Returns true only for this exact already registered artifact.
fn registered(data:&Value,entry:&Value)->Result<bool> {
    let mut found=false;
    let wanted=entry["files"].as_array().ok_or("模型資料缺少分片。")?;
    for row in data["models"].as_array().ok_or("models.json 缺少模型陣列。")? {
        if row["id"]==entry["id"] {
            if found || row["files"]!=entry["files"] {return Err("models.json 裡的模型識別碼衝突。".into());}
            found=true;
        } else if row["files"].as_array().into_iter().flatten().any(|f| f["path"].as_str().is_some_and(|s|
            wanted.iter().any(|w| Some(s.replace('\\',"/").to_uppercase())==w["path"].as_str().map(str::to_uppercase)))) {
            return Err("models.json 已有其他模型使用這個位置。".into());
        }
    }
    Ok(found)
}

fn directory_handle(path:&Path)->Result<File> {
    let f=File::options().access_mode(0x80|0x10000).share_mode(READ|WRITE)
        .custom_flags(NO_FOLLOW|DIRECTORY).open(path).map_err(ioerr)?;
    inspect_handle(&f,true)?;
    Ok(f)
}
fn identity(file:&File,dir:bool)->Result<Value> {
    let i=inspect_handle(file,dir)?;
    Ok(json!([i.volume,i.index_high,i.index_low]))
}
fn rename_handle(dir:&File,target:&Path)->Result<()> {
    rename_to(dir,target,false)
}
fn rename_to(file:&File,target:&Path,replace:bool)->Result<()> {
    // Refer to the inspected source object, even during a pathname race.
    #[repr(C)]
    struct Rename { flags:u32, root:*mut std::ffi::c_void, length:u32, name:[u16;1] }
    #[link(name="kernel32")]
    unsafe extern "system" {fn SetFileInformationByHandle(h:*mut std::ffi::c_void,class:u32,data:*const std::ffi::c_void,size:u32)->i32;}
    let name:Vec<u16>=target.as_os_str().encode_wide().collect();
    let size=std::mem::size_of::<Rename>()+name.len()*2;
    let mut buf=vec![0usize;size.div_ceil(std::mem::size_of::<usize>())];
    unsafe {
        let r=buf.as_mut_ptr().cast::<Rename>();
        (*r).flags=u32::from(replace);
        (*r).length=(name.len()*2) as u32;
        std::ptr::copy_nonoverlapping(name.as_ptr(),std::ptr::addr_of_mut!((*r).name).cast::<u16>(),name.len());
        if SetFileInformationByHandle(file.as_raw_handle(),3,r.cast(),size as u32)==0 {return Err(last_error());}
    }
    Ok(())
}
fn check_receipt(p:&Plan,dir:&File,create:bool)->Result<()> {
    let expected=json!({"key":p.key,"directory":identity(dir,true)?});
    if let Some(f)=existing(&p.receipt(),READ)? {
        if read_json(&f)?!=expected {return Err("發布紀錄與資料夾不符，已保留現有檔案。".into());}
    } else if create {
        write_json(&p.store,&p.receipt(),&expected,false)?;
    } else {return Err("目的地已有其他資料夾，請檢查模型庫。".into());}
    Ok(())
}
fn members(p:&Plan,dir:&Path,complete:bool)->Result<Vec<File>> {
    let allowed:HashSet<&str>=p.names.iter().map(String::as_str).collect();
    for entry in fs::read_dir(dir).map_err(ioerr)? {
        let name=entry.map_err(ioerr)?.file_name();
        if !name.to_str().is_some_and(|s|allowed.contains(s)) {return Err("模型資料夾含有不屬於此版本的檔案。".into());}
    }
    let mut files=Vec::new();
    for path in p.paths(dir) {
        match existing(&path,READ)? {
            Some(f)=>files.push(f),
            None if complete=>return Err("GGUF 分片尚未下載完成。".into()),
            None=>(),
        }
    }
    Ok(files)
}
// Recover a commit that completed before the queue database was updated.
pub fn published(root:&Path,o:&Offer)->Result<Option<PathBuf>> {
    let plan=Plan::new(root,o)?;
    let first=destination(root,o)?;
    let mut dirs=Dirs::new();
    if dirs.walk(&plan.final_dir,false)?!=plan.final_dir {return Ok(None)}
    let (_pin,data)=manifest(root)?;
    if !registered(&data,&entry(root,&plan,o)?)? {return Ok(None)}
    members(&plan,&plan.final_dir,true)?;
    Ok(Some(first))
}

pub fn prepare(root:&Path,o:&Offer)->Result<Vec<PathBuf>> {
    let p=Plan::new(root,o)?;
    let (mut dirs,_lock)=lock_store(&p)?;
    dirs.walk(p.final_dir.parent().ok_or("模型路徑無效。")?,false)?;
    let (_pin,data)=manifest(root)?;
    if registered(&data,&entry(root,&p,o)?)? {return Err("這個模型已安裝。".into());}
    if exists(&p.final_dir)? {
        // A crash after the group rename but before the manifest commit.
        // Move back only the exact directory identified by the durable receipt.
        let dir=directory_handle(&p.final_dir)?;
        check_receipt(&p,&dir,false)?;
        members(&p,&p.final_dir,true)?;
        dirs.walk(p.stage.parent().ok_or("暫存路徑無效。")?,true)?;
        let checked=ownership::Checked::new(root,&p)?;
        checked.group(&p,&p.final_dir)?;
        rename_handle(&dir,&p.stage)?;
    }
    dirs.walk(&p.stage,true)?;
    members(&p,&p.stage,false)?;
    ownership::Checked::new(root,&p)?.group(&p,&p.stage)?;
    Ok(p.paths(&p.stage))
}

fn hex(bytes:&[u8])->String {bytes.iter().map(|b|format!("{b:02x}")).collect()}
fn check_group(p:&Plan,o:&Offer,dir:&Path)->Result<Vec<File>> {
    let mut pins=members(p,dir,true)?;
    let mut buf=vec![0u8;1024*1024];
    for (index,(f,part)) in pins.iter_mut().zip(&o.parts).enumerate() {
        if f.metadata().map_err(ioerr)?.len()!=part.bytes {return Err(format!("SHA-256:{index}"));}
        let mut hash=Sha256::new();
        loop {
            let n=f.read(&mut buf).map_err(ioerr)?;
            if n==0 {break;}
            hash.update(&buf[..n]);
        }
        if !hex(&hash.finalize()).eq_ignore_ascii_case(&part.sha256) {return Err(format!("SHA-256:{index}"));}
    }
    let model=crate::engines::catalog::inspect(&dir.join(&p.names[0]))?;
    if model.parts.len()!=o.parts.len(){return Err("GGUF 分片數與來源清單不符。".into());}
    for (index,item) in model.parts.iter().enumerate() {
        let Part{bytes,..}=&o.parts[index];
        if item.path!=dir.join(&p.names[index]) || item.size_bytes!=*bytes {
            return Err("GGUF 分片順序或大小與來源清單不符。".into());
        }
    }
    Ok(pins)
}
pub fn publish(root:&Path,o:&Offer)->Result<PathBuf> {
    let p=Plan::new(root,o)?;
    let (mut dirs,_lock)=lock_store(&p)?;
    dirs.walk(p.final_dir.parent().ok_or("模型路徑無效。")?,true)?;
    let (index_pin,mut data)=manifest(root)?;
    let row=entry(root,&p,o)?;
    let installed=registered(&data,&row)?;
    let first=p.final_dir.join(&p.names[0]);
    let published=exists(&p.final_dir)?;
    if !installed {
        let task=p.stage.parent().ok_or("暫存路徑無效。")?;
        if dirs.walk(task,false)?!=task {return Err("暫存資料夾不存在。".into());}
    }
    if installed && !published {return Err("模型已登記但實體目錄遺失。".into());}
    let dir=directory_handle(if published {&p.final_dir} else {&p.stage})?;
    let ownership=if !installed {
        let checked=ownership::Checked::new(root,&p)?;
        checked.group(&p,if published {&p.final_dir} else {&p.stage})?;
        Some(checked)
    } else {None};
    check_receipt(&p,&dir,!published)?;
    if !published {
        // Reject invalid bytes before they can enter llm/. Windows directory
        // renames require closing the files, so pin and verify again afterwards.
        drop(check_group(&p,o,&p.stage)?);
        rename_handle(&dir,&p.final_dir)?;
    }
    // The catalog is still unchanged. Keep the checked files pinned until
    // the atomic manifest commit. On error, return the payload for retry.
    let _pins=match check_group(&p,o,&p.final_dir) {
        Ok(pins)=>pins,
        Err(e)=>{
            if let Some(checked)=&ownership {
                checked.group(&p,&p.final_dir)?;
                rename_handle(&dir,&p.stage)?;
            }
            return Err(e);
        }
    };
    if let Some(checked)=&ownership {checked.group(&p,&p.final_dir)?;}
    drop(ownership);
    if !installed {
        data["models"].as_array_mut().ok_or("模型清單無效。")?.push(row);
        let replace=index_pin.is_some();
        drop(index_pin);
        write_json(&p.store,&root.join("models.json"),&data,replace)?;
    }
    Ok(first)
}


#[cfg(test)]
pub(super) mod tests {
    use super::*;
    pub(in crate::store) fn root()->PathBuf {
        // Parallel tests can observe identical Windows wall-clock timestamps.
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!("nexa-store-test-{}-{}-{}",std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(), NEXT.fetch_add(1,Ordering::Relaxed)))
    }
    fn string(buf:&mut Vec<u8>,value:&str) {
        buf.extend((value.len() as u64).to_le_bytes());
        buf.extend(value.as_bytes());
    }
    pub(in crate::store) fn shard(index:u16)->Vec<u8> {
        let mut b=b"GGUF".to_vec();
        b.extend(3u32.to_le_bytes());
        b.extend(u64::from(index!=0).to_le_bytes());
        b.extend(4u64.to_le_bytes());
        for (k,v) in [("split.no",index),("split.count",2)] {
            string(&mut b,k); b.extend(2u32.to_le_bytes()); b.extend(v.to_le_bytes());
        }
        string(&mut b,"split.tensors.count"); b.extend(5u32.to_le_bytes()); b.extend(1i32.to_le_bytes());
        string(&mut b,"general.name"); b.extend(8u32.to_le_bytes()); string(&mut b,"fixture");
        if index!=0 {
            string(&mut b,"blk.1.weight"); b.extend(1u32.to_le_bytes()); b.extend(8u64.to_le_bytes());
            b.extend(0u32.to_le_bytes()); b.extend(0u64.to_le_bytes());
        }
        b.resize(b.len().next_multiple_of(32),0);
        if index!=0 {b.extend([0;32]);}
        b
    }
    pub(in crate::store) fn offer()->Offer {
        let parts=(0..2).map(|i| {
            let bytes=shard(i);
            Part{name:format!("Q4/fixture-{:05}-of-00002.gguf",i+1),bytes:bytes.len() as u64,sha256:hex(&Sha256::digest(&bytes))}
        }).collect();
        Offer {repo:"example/Test-GGUF".into(),revision:"a".repeat(40),title:"Test".into(),quant:"Q4".into(),
            parts,license:"MIT".into(),commercial:"yes".into(),publisher_kind:"conversion".into(),updated:None,downloads:None,
            architecture:"test".into(),support:"unknown".into(),blocked:None,description:String::new(),layers:None,moe:false,lazy_bytes:0}
    }
    pub(in crate::store) fn stage(root:&Path,o:&Offer) {
        prepare(root,o).unwrap();
        for i in 0..o.parts.len() {
            open_stage(root,o,i).unwrap().write_all(&shard(i as u16)).unwrap();
        }
    }
    #[test]
    fn publishes_both_shards_once_and_preserves_registry_extensions() {
        let root=root(); let o=offer();
        let path=destination(&root,&o).unwrap();
        assert!(!root.exists());
        stage(&root,&o);
        fs::write(root.join("models.json"),br#"{"schemaVersion":1,"models":[{"id":"prior","custom":123}],"extension":7}"#).unwrap();
        assert_eq!(publish(&root,&o).unwrap(),path);
        assert_eq!(published(&root,&o).unwrap(),Some(path.clone()));
        assert_eq!(publish(&root,&o).unwrap(),path);
        let (_,data)=manifest(&root).unwrap();
        assert_eq!(data["models"].as_array().unwrap().len(),2);
        assert_eq!(data["extension"],7);
        assert_eq!(data["models"][0]["custom"],123);
        assert_eq!(data["models"][1]["files"][1]["sha256"],o.parts[1].sha256);
        let mut other=o.clone();other.quant="Q8".into();
        assert_ne!(destination(&root,&other).unwrap(),path);
    }
    #[test]
    fn resumes_unindexed_group_and_quarantines_only_bad_part() {
        let root=root(); let o=offer(); stage(&root,&o);
        let p=Plan::new(&root,&o).unwrap();
        fs::create_dir_all(p.final_dir.parent().unwrap()).unwrap();
        {
            let h=directory_handle(&p.stage).unwrap();
            check_receipt(&p,&h,true).unwrap();
            rename_handle(&h,&p.final_dir).unwrap();
        }
        assert!(!root.join("models.json").exists());
        let files=prepare(&root,&o).unwrap();
        let mut bad=shard(1);*bad.last_mut().unwrap()=1;
        fs::write(&files[1],&bad).unwrap();
        assert_eq!(publish(&root,&o).unwrap_err(),"SHA-256:1");
        for _ in 0..2 {
            quarantine(&root,&o,1).unwrap();
            assert!(!files[1].exists());
            open_stage(&root,&o,1).unwrap().write_all(&bad).unwrap();
        }
        let saved:Vec<_>=fs::read_dir(p.stage.parent().unwrap()).unwrap().filter_map(|e|e.ok()).map(|e|e.path())
            .filter(|p|p.extension().is_some_and(|e|e=="bad")).collect();
        assert_eq!(saved.len(),2);
        for item in saved {assert_eq!(fs::read(item).unwrap(),bad);}
        assert_eq!(fs::read(&files[0]).unwrap(),shard(0));
        fs::write(&files[1],shard(1)).unwrap();
        assert!(publish(&root,&o).unwrap().is_file());
    }
    #[test]
    fn rejects_unsafe_names_and_hardlinks_without_clobbering_files() {
        let root=root();let o=offer();
        for name in ["../a.gguf","Q4/NUL.gguf","Q4/a.gguf:ads","C:/a.gguf",r"Q4\a.gguf","foo./a.gguf"] {
            let mut invalid=o.clone(); invalid.parts[0].name=name.into();
            assert!(destination(&root,&invalid).is_err());
        }
        let files=prepare(&root,&o).unwrap();
        let other=root.join("keep.bin"); fs::write(&other,b"preserve").unwrap();
        fs::hard_link(&other,&files[0]).unwrap();
        assert!(open_stage(&root,&o,0).is_err());
        assert!(quarantine(&root,&o,0).is_err());
        assert!(publish(&root,&o).is_err());
        assert_eq!(fs::read(other).unwrap(),b"preserve");
        assert!(!root.join("models.json").exists());
    }
}

#[cfg(test)]
mod ownership_tests {
    use super::*;
    use super::tests::{offer,root,stage};

    #[test]
    fn retained_and_cleanup_count_only_this_job_including_proven_quarantine() {
        let root=root(); let o=offer();
        assert_eq!(retained(&root,&o).unwrap(),0);
        assert!(!root.exists());
        let paths=prepare(&root,&o).unwrap();
        open_stage(&root,&o,0).unwrap().write_all(b"bad").unwrap();
        quarantine(&root,&o,0).unwrap();
        open_stage(&root,&o,0).unwrap().write_all(b"resume").unwrap();
        open_stage(&root,&o,1).unwrap().write_all(b"next").unwrap();
        let mut other=o.clone(); other.revision="b".repeat(40);
        let unrelated=prepare(&root,&other).unwrap();
        open_stage(&root,&other,0).unwrap().write_all(b"other").unwrap();

        assert_eq!(retained(&root,&o).unwrap(),13);
        assert_eq!(fs::read(&paths[0]).unwrap(),b"resume");
        assert_eq!(cleanup(&root,&o).unwrap(),13);
        assert_eq!(retained(&root,&o).unwrap(),0);
        assert_eq!(cleanup(&root,&o).unwrap(),0);
        assert_eq!(fs::read(&unrelated[0]).unwrap(),b"other");
        assert!(paths.iter().all(|p|!p.exists()));
        open_stage(&root,&o,0).unwrap().write_all(b"new").unwrap();
        assert_eq!(retained(&root,&o).unwrap(),3);
    }

    #[test]
    fn legacy_foreign_replaced_and_fake_bad_files_are_not_adopted() {
        let root=root(); let o=offer(); let paths=prepare(&root,&o).unwrap();
        fs::write(&paths[0],b"legacy").unwrap();
        assert!(prepare(&root,&o).is_err());
        assert!(open_stage(&root,&o,0).is_err());
        assert!(quarantine(&root,&o,0).is_err());
        assert!(cleanup(&root,&o).unwrap_err().contains("所有權") || retained(&root,&o).unwrap_err().contains("證明"));
        assert_eq!(fs::read(&paths[0]).unwrap(),b"legacy");

        let second=super::tests::root();
        let paths=prepare(&second,&o).unwrap();
        open_stage(&second,&o,0).unwrap().write_all(b"own").unwrap();
        let forged=paths[0].parent().unwrap().parent().unwrap().join("part-0-123-0.bad");
        fs::write(&forged,b"foreign").unwrap();
        assert!(cleanup(&second,&o).is_err());
        assert_eq!(fs::read(&forged).unwrap(),b"foreign");
        assert_eq!(fs::read(&paths[0]).unwrap(),b"own");

        let third=super::tests::root();
        let files=prepare(&third,&o).unwrap();
        open_stage(&third,&o,0).unwrap().write_all(b"own").unwrap();
        fs::rename(&files[0],third.join("moved-original")).unwrap();
        fs::write(&files[0],b"replacement").unwrap();
        assert!(retained(&third,&o).is_err());
        assert!(cleanup(&third,&o).is_err());
        assert!(open_stage(&third,&o,0).is_err());
        assert!(quarantine(&third,&o,0).is_err());
        assert_eq!(fs::read(&files[0]).unwrap(),b"replacement");
    }

    #[test]
    fn checks_all_manifest_roles_hardlinks_and_busy_writers_before_deletion() {
        let root=root(); let o=offer(); let paths=prepare(&root,&o).unwrap();
        let mut writing=open_stage(&root,&o,0).unwrap();
        writing.write_all(b"keep").unwrap();
        assert!(cleanup(&root,&o).is_err());
        drop(writing);
        let name=paths[0].strip_prefix(&root).unwrap().to_string_lossy().to_uppercase();
        fs::write(root.join("models.json"),json!({"schemaVersion":1,"models":[
            {"id":"someone-else","files":[{"role":"mmproj","path":name}]}
        ]}).to_string()).unwrap();
        assert!(retained(&root,&o).is_err());
        assert!(cleanup(&root,&o).is_err());
        assert!(open_stage(&root,&o,0).is_err());
        assert!(quarantine(&root,&o,0).is_err());
        assert_eq!(fs::read(&paths[0]).unwrap(),b"keep");

        let other=super::tests::root();
        let files=prepare(&other,&o).unwrap();
        open_stage(&other,&o,0).unwrap().write_all(b"owned").unwrap();
        let external=other.join("other-project");
        fs::hard_link(&files[0],&external).unwrap();
        assert!(cleanup(&other,&o).is_err());
        assert_eq!(fs::read(&external).unwrap(),b"owned");
        assert!(files[0].is_file());
    }

    #[test]
    fn altered_or_copied_ownership_journal_cannot_authorize_deletion() {
        let root=root(); let o=offer(); stage(&root,&o);
        let p=Plan::new(&root,&o).unwrap();
        let journal=p.stage.parent().unwrap().join("owned-v1.dpapi");
        let other=super::tests::root();
        let paths=prepare(&other,&o).unwrap();
        let other_journal=paths[0].parent().unwrap().parent().unwrap().join("owned-v1.dpapi");
        fs::copy(&journal,&other_journal).unwrap();
        fs::write(&paths[0],b"unrelated").unwrap();
        assert!(cleanup(&other,&o).is_err());
        fs::write(&journal,b"\"0000\"").unwrap();
        assert!(cleanup(&root,&o).is_err());
        assert!(p.paths(&p.stage).iter().all(|f|f.is_file()));
        assert_eq!(fs::read(&paths[0]).unwrap(),b"unrelated");
    }

    #[test]
    fn cleanup_respects_installed_groups_and_recovers_owned_unindexed_group() {
        let root=root(); let o=offer(); stage(&root,&o);
        let first=publish(&root,&o).unwrap();
        assert_eq!(cleanup(&root,&o).unwrap(),0);
        assert!(first.is_file());

        let other=super::tests::root(); stage(&other,&o);
        let p=Plan::new(&other,&o).unwrap();
        fs::create_dir_all(p.final_dir.parent().unwrap()).unwrap();
        {
            let group=directory_handle(&p.stage).unwrap();
            check_receipt(&p,&group,true).unwrap();
            rename_handle(&group,&p.final_dir).unwrap();
        }
        assert_eq!(retained(&other,&o).unwrap(),o.size());
        assert_eq!(cleanup(&other,&o).unwrap(),o.size());
        assert_eq!(retained(&other,&o).unwrap(),0);
        prepare(&other,&o).unwrap();
    }
}
