//! Local ownership journal for partial downloads. The directory receipt used
//! for publishing alone does not prove who created any individual file.
use super::*;
use serde::{Deserialize,Serialize};
use std::collections::BTreeMap;

const UNKNOWN:&str="無法證明暫存檔屬於此下載工作（可能是 0.4.0 舊片段或已被替換），已保留檔案。";
const REFERENCED:&str="模型清單已引用這個位置或檔案，無法修改或清除。";

#[derive(Serialize,Deserialize,Clone,PartialEq,Eq,Hash)]
struct Stamp {volume:u32,index:[u32;2],created:[u32;2]}
fn stamp(file:&File,dir:bool)->Result<Stamp> {
    let info=inspect_handle(file,dir)?;
    if info.index_high==0 && info.index_low==0 || info.creation==[0,0] {return Err(UNKNOWN.into());}
    Ok(Stamp{volume:info.volume,index:[info.index_high,info.index_low],created:info.creation})
}
fn parent_stamp(path:&Path)->Result<Stamp>{
    let f=File::options().access_mode(0x80).share_mode(READ|WRITE|DELETE)
        .custom_flags(NO_FOLLOW|DIRECTORY).open(path).map_err(ioerr)?;
    stamp(&f,true)
}

#[repr(C)]
struct Blob { len:u32,data:*mut u8 }
#[link(name="crypt32")]
unsafe extern "system" {
    fn CryptProtectData(input:*const Blob,desc:*const u16,entropy:*const Blob,reserved:*mut (),prompt:*mut (),flags:u32,out:*mut Blob)->i32;
    fn CryptUnprotectData(input:*const Blob,desc:*mut *mut u16,entropy:*const Blob,reserved:*mut (),prompt:*mut (),flags:u32,out:*mut Blob)->i32;
}
#[link(name="kernel32")]
unsafe extern "system" {
    fn LocalFree(p:*mut std::ffi::c_void)->*mut std::ffi::c_void;
    fn SetFileInformationByHandle(h:*mut std::ffi::c_void,class:u32,data:*const std::ffi::c_void,size:u32)->i32;
}

// Use current-user DPAPI with CRYPTPROTECT_UI_FORBIDDEN. A JSON document
// dropped in the shared library cannot declare ownership by itself.
fn protect(bytes:&mut [u8],seal:bool)->Result<Vec<u8>> {
    use std::ptr::{null,null_mut};
    let input=Blob{len:bytes.len().try_into().map_err(|_|"片段紀錄過大。")?,data:bytes.as_mut_ptr()};
    let mut out=Blob{len:0,data:null_mut()};
    let ok=unsafe {if seal {
        CryptProtectData(&input,null(),null(),null_mut(),null_mut(),1,&mut out)
    } else {
        CryptUnprotectData(&input,null_mut(),null(),null_mut(),null_mut(),1,&mut out)
    }};
    if ok==0 {return Err("無法驗證或保存目前使用者的片段所有權紀錄。".into());}
    if out.data.is_null(){return Err(UNKNOWN.into());}
    let result=unsafe{std::slice::from_raw_parts(out.data,out.len as usize).to_vec()};
    unsafe{LocalFree(out.data.cast());}
    Ok(result)
}

#[derive(Serialize,Deserialize,Clone)]
struct Claim {file:Stamp,parent:Stamp}
#[derive(Serialize,Deserialize)]
pub(super) struct Ledger {
    key:String, task:Stamp, claims:BTreeMap<String,Claim>,
    #[serde(skip)] expected:Option<Stamp>,
}
fn task(p:&Plan)->&Path {p.stage.parent().expect("payload has a fixed parent")}
fn ledger_path(p:&Plan)->PathBuf {task(p).join("owned-v1.dpapi")}

impl Ledger {
    pub fn load(p:&Plan)->Result<Self> {
        let task_id=parent_stamp(task(p))?;
        let Some(pin)=existing(&ledger_path(p),READ)? else {
            return Ok(Self{key:p.key.clone(),task:task_id,claims:BTreeMap::new(),expected:None});
        };
        let envelope=read_json(&pin)?;
        let raw=envelope.as_str().ok_or(UNKNOWN)?;
        if raw.len()%2!=0 {return Err(UNKNOWN.into());}
        let mut bytes=Vec::with_capacity(raw.len()/2);
        for pair in raw.as_bytes().chunks_exact(2) {
            let s=std::str::from_utf8(pair).map_err(|_|UNKNOWN)?;
            bytes.push(u8::from_str_radix(s,16).map_err(|_|UNKNOWN)?);
        }
        let data=protect(&mut bytes,false)?;
        let mut saved:Self=serde_json::from_slice(&data).map_err(|_|UNKNOWN)?;
        if saved.key!=p.key || saved.task!=task_id {return Err(UNKNOWN.into());}
        saved.expected=Some(stamp(&pin,false)?);
        Ok(saved)
    }
    fn save(&self,p:&Plan)->Result<()> {
        let path=ledger_path(p);
        let actual=existing(&path,READ)?.as_ref().map(|f|stamp(f,false)).transpose()?;
        if actual!=self.expected {return Err("片段所有權紀錄已被替換，已停止寫入。".into());}
        let replace=actual.is_some();
        let mut data=serde_json::to_vec(self).map_err(|_|"片段紀錄無法序列化。")?;
        write_json(&p.store,&path,&Value::String(hex(&protect(&mut data,true)?)),replace)
    }
    fn key(p:&Plan,path:&Path)->Result<String> {
        // The payload directory keeps its identity during interrupted publish.
        let name=path.file_name().and_then(|s|s.to_str()).filter(|s|normal(s)).ok_or(UNKNOWN)?;
        if path.parent()==Some(&p.stage)||path.parent()==Some(&p.final_dir) {
            if !p.names.iter().any(|n|n==name){return Err(UNKNOWN.into());}
            Ok(format!("payload/{name}"))
        } else if path.parent()==Some(task(p)) && name.starts_with("part-") && name.ends_with(".bad") {
            Ok(name.into())
        } else {Err(UNKNOWN.into())}
    }
    pub fn verify(&self,p:&Plan,path:&Path,file:&File)->Result<()> {
        let claim=self.claims.get(&Self::key(p,path)?).ok_or(UNKNOWN)?;
        if claim.file!=stamp(file,false)? || claim.parent!=parent_stamp(path.parent().ok_or(UNKNOWN)?)? {
            return Err(UNKNOWN.into());
        }
        Ok(())
    }
    fn claim(&mut self,p:&Plan,path:&Path,file:&File)->Result<()> {
        self.claims.insert(Self::key(p,path)?,Claim{file:stamp(file,false)?,parent:parent_stamp(path.parent().ok_or(UNKNOWN)?)?});
        self.save(p)
    }
    pub fn claim_bad(&mut self,p:&Plan,target:&Path,file:&File)->Result<()> {
        // Journal the new name first. A crash on either side of rename leaves
        // a provable original or quarantine file, never an unjournalled move.
        self.claim(p,target,file)
    }
}

// Pin the manifest without delete or write sharing. Check every role in every
// catalog entry, including aliases, using the actual identity where available.
struct References {
    _manifest:Option<File>, names:HashSet<String>, files:HashSet<Stamp>,
    catalog:Value,
}
impl References {
    fn read(root:&Path)->Result<Self>{
        let pin=existing(&root.join("models.json"),READ)?;
        let mut refs=Self{_manifest:None,names:HashSet::new(),files:HashSet::new(),
            catalog:json!({"schemaVersion":1,"models":[]})};
        if let Some(file)=&pin {
            let data=read_json(file)?;
            if data["schemaVersion"].as_u64()!=Some(1){return Err("無法確認模型清單版本。".into());}
            for row in data["models"].as_array().ok_or("無法確認模型清單。")? {
                let Some(files)=row.get("files") else {continue};
                for item in files.as_array().ok_or("模型清單的檔案欄位無效。")? {
                    let rel=item["path"].as_str().ok_or("模型清單缺少檔案路徑。")?;
                    let mut path=root.to_path_buf();
                    for segment in rel.split(['/','\\']) {
                        if !normal(segment){return Err("模型清單含有不明路徑，已停止檔案操作。".into());}
                        path.push(segment);
                    }
                    refs.names.insert(path.to_string_lossy().to_uppercase());
                    let parent=path.parent().ok_or(UNKNOWN)?;
                    let mut dirs=Dirs::new();
                    if dirs.walk(parent,false)?==parent {
                        if let Some(f)=existing(&path,READ|WRITE|DELETE)? {refs.files.insert(stamp(&f,false)?);}
                    }
                }
            }
            refs.catalog=data;
        }
        refs._manifest=pin;
        Ok(refs)
    }
    fn allow(&self,path:&Path,file:&File)->Result<()> {
        if self.names.contains(&path.to_string_lossy().to_uppercase()) || self.files.contains(&stamp(file,false)?) {
            return Err(REFERENCED.into());
        }
        Ok(())
    }
}

pub(super) fn open(root:&Path,p:&Plan,index:usize)->Result<StageFile> {
    let name=p.names.get(index).ok_or("分片序號超出範圍。")?;
    let (mut dirs,_lock)=lock_store(p)?;
    if dirs.walk(&p.stage,false)?!=p.stage {return Err("暫存資料夾不存在。".into());}
    let mut ledger=Ledger::load(p)?;
    let refs=References::read(root)?;
    let path=p.stage.join(name);
    if refs.names.contains(&path.to_string_lossy().to_uppercase()){return Err(REFERENCED.into());}
    let mut opts=OpenOptions::new();
    opts.read(true).write(true).share_mode(READ).custom_flags(NO_FOLLOW);
    let file=match opts.create_new(true).open(&path) {
        Ok(file)=>{
            refs.allow(&path,&file)?;
            ledger.claim(p,&path,&file)?;
            file
        }
        Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>{
            let file=opts.create_new(false).open(&path).map_err(ioerr)?;
            ledger.verify(p,&path,&file)?;
            refs.allow(&path,&file)?;
            file
        }
        Err(e)=>return Err(ioerr(e)),
    };
    Ok(StageFile{file,_dirs:dirs,_manifest:refs._manifest})
}

pub(super) struct Checked { refs:References, ledger:Ledger }
impl Checked {
    pub fn new(root:&Path,p:&Plan)->Result<Self> {
        Ok(Self{refs:References::read(root)?,ledger:Ledger::load(p)?})
    }
    pub fn check(&self,p:&Plan,path:&Path,f:&File)->Result<()> {
        self.ledger.verify(p,path,f)?;
        self.refs.allow(path,f)
    }
    pub fn group(&self,p:&Plan,dir:&Path)->Result<()> {
        for item in fs::read_dir(dir).map_err(ioerr)? {
            let path=item.map_err(ioerr)?.path();
            let file=existing(&path,READ)?.ok_or(UNKNOWN)?;
            self.check(p,&path,&file)?;
        }
        Ok(())
    }
    pub fn plan_bad(&mut self,p:&Plan,path:&Path,file:&File)->Result<()> {
        self.refs.allow(path,file)?;
        self.ledger.claim_bad(p,path,file)
    }
}

pub(super) fn fragments(root:&Path,o:&Offer,erase:bool)->Result<u64> {
    let p=Plan::new(root,o)?;
    let mut ancestors=Dirs::new();
    if ancestors.walk(task(&p),false)?!=task(&p) {return Ok(0);}
    let mut dirs=Dirs::new();
    let _lock=File::options().read(true).share_mode(0).custom_flags(NO_FOLLOW)
        .open(p.store.join("index.lock")).map_err(ioerr)?;
    inspect_handle(&_lock,false)?;
    let mut checked=Checked::new(root,&p)?;
    let installed=registered(&checked.refs.catalog,&entry(root,&p,o)?)?;
    let mut paths=Vec::new();
    for entry in fs::read_dir(task(&p)).map_err(ioerr)? {
        let path=entry.map_err(ioerr)?.path();
        if path.extension().is_some_and(|e|e.eq_ignore_ascii_case("bad")) {paths.push(path);}
    }
    dirs.walk(p.final_dir.parent().ok_or(UNKNOWN)?,false)?;
    let moved=!installed && exists(&p.final_dir)?;
    let mut payload=p.stage.clone();
    if moved {
        let dir=directory_handle(&p.final_dir)?;
        check_receipt(&p,&dir,false)?;
        members(&p,&p.final_dir,true)?;
        checked.group(&p,&p.final_dir)?;
        if erase {
            // Reattach the unindexed directory so the next download can reuse
            // the empty staging layout. Refuse a conflicting local directory.
            rename_handle(&dir,&p.stage)?;
        } else {payload=p.final_dir.clone();}
    }
    if dirs.walk(&payload,false)?==payload {
        for entry in fs::read_dir(&payload).map_err(ioerr)? {
            paths.push(entry.map_err(ioerr)?.path());
        }
    }
    let mut victims=Vec::new();
    let mut total=0u64;
    for path in paths {
        let f=File::options().access_mode(0x80|0x10000).share_mode(READ)
            .custom_flags(NO_FOLLOW).open(&path).map_err(ioerr)?;
        checked.check(&p,&path,&f)?;
        if inspect_handle(&f,false)?.attributes & 1 != 0 {return Err("暫存檔為唯讀，已保留檔案。".into());}
        let len=f.metadata().map_err(ioerr)?.len();
        total=total.checked_add(len).ok_or("片段大小超過可表示範圍。")?;
        victims.push((Ledger::key(&p,&path)?,f));
    }
    if erase && !victims.is_empty() {
        // All candidates, directories and existing manifest remain pinned.
        // Missing files after an interrupted cleanup are harmless on retry.
        if checked.refs._manifest.is_none() && exists(&root.join("models.json"))? {return Err("模型清單已變更，請重新確認。".into());}
        for (key,f) in victims {
            inspect_handle(&f,false)?;
            let disposition=1u8;
            if unsafe {SetFileInformationByHandle(f.as_raw_handle(),4,(&disposition as *const u8).cast(),1)}==0 {
                return Err(last_error());
            }
            drop(f);
            checked.ledger.claims.remove(&key);
        }
        checked.ledger.save(&p)?;
    }
    Ok(total)
}
