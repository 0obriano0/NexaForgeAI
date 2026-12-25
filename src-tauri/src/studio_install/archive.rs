use super::{download, environment, local::{self, DirCursor, Dirs, Identity, PinnedDir, Result}, reserve, stopped, Item, LIMIT, PORTABLE};
use serde::{Deserialize, Serialize};
use sha2::{Digest,Sha256};
use std::{collections::{BTreeMap, BTreeSet}, fs::{self,File}, io::{Read,Write},
    os::windows::process::CommandExt, path::{Path, PathBuf}, process::{Command,Stdio},
    sync::atomic::AtomicBool, thread, time::{Duration, Instant}};

const SEVEN_ZIP:&str=r"C:\Program Files\7-Zip\7z.exe";
const RECEIPT:&str=".nexaforge-studio-install.json";
const MAX_LIST:u64=32*1024*1024;
const MAX_FILES:usize=100_000;

#[derive(Serialize,Deserialize)]
struct Receipt { version:u32, package_sha:String, files:BTreeMap<String,Identity>, dirs:BTreeSet<String> }

fn run_7zip(arguments:&[&str],cwd:&Path,output:bool,cancel:&AtomicBool)->Result<Vec<u8>> {
    stopped(cancel)?;
    let mut dirs=Dirs::default();
    let exe=Path::new(SEVEN_ZIP);
    let _pin=dirs.file(exe,false)?.ok_or("找不到已安裝的 7-Zip，無法解壓創作工作室。")?;
    let mut command=Command::new(exe);
    command.args(arguments).current_dir(cwd).env_clear().creation_flags(0x08000000)
        .stdin(Stdio::null()).stderr(Stdio::null())
        .stdout(if output {Stdio::piped()} else {Stdio::null()});
    if let Some(root)=std::env::var_os("SystemRoot") {command.env("SystemRoot",root);}
    let mut child=command.spawn().map_err(local::ioerr)?;
    let read=child.stdout.take().map(|stdout| thread::spawn(move|| -> Result<Vec<u8>> {
        let mut buffer=Vec::new();
        stdout.take(MAX_LIST+1).read_to_end(&mut buffer).map_err(local::ioerr)?;
        if buffer.len() as u64>MAX_LIST {return Err("創作環境壓縮清單過大。".into());}
        Ok(buffer)
    }));
    let started=Instant::now();
    let status=loop {
        let status=(|| {
            stopped(cancel)?;
            if started.elapsed()>Duration::from_secs(20*60) {return Err("7-Zip 處理逾時。".into());}
            child.try_wait().map_err(local::ioerr)
        })();
        match status {
            Ok(Some(s))=>break Ok(s),
            Ok(None)=>thread::sleep(Duration::from_millis(100)),
            Err(e)=>{let _=child.kill(); let _=child.wait(); break Err(e);}
        }
    };
    let result=read.map(|thread| thread.join().map_err(|_|"無法讀取壓縮檔清單。".to_string())?)
        .transpose()?.unwrap_or_default();
    if !status?.success() {return Err("7-Zip 無法驗證或解開創作環境壓縮檔。".into());}
    Ok(result)
}

struct Stage { path:PathBuf, canonical:PathBuf }

impl Stage {
    fn new(root:&Path)->Result<Self> {
        let path=root.join(local::unique(".studio-extract"));
        fs::create_dir(&path).map_err(local::ioerr)?;
        let canonical=fs::canonicalize(root).map_err(local::ioerr)?
            .join(path.file_name().ok_or("解壓暫存路徑無效。")?);
        if fs::canonicalize(&path).map_err(local::ioerr)?!=canonical {
            return Err("無法確認解壓暫存路徑。".into());
        }
        Ok(Self{path,canonical})
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if fs::canonicalize(&self.path).is_ok_and(|actual|actual==self.canonical) {
            // This is the fresh, per-attempt staging directory. Windows
            // remove_dir_all does not traverse directory symlinks.
            let _=fs::remove_dir_all(&self.path);
        }
    }
}

fn archive_plan(list:&str)->Result<u64> {
    let normalized=list.replace("\r\n","\n");
    let mut paths=BTreeSet::new();
    let mut total=0u64;
    for record in normalized.split("\n\n").filter(|s| !s.trim().is_empty()) {
        let mut path=None;
        let mut size=None;
        for line in record.lines() {
            let (key,value)=line.split_once(" = ").ok_or("7-Zip 壓縮清單格式無效。")?;
            match key {
                "Path" if path.is_none()=>path=Some(value),
                "Size" if size.is_none()=>size=Some(value.parse::<u64>().map_err(|_|"壓縮檔大小無效。")?),
                "Path"|"Size"=>return Err("壓縮檔項目重複定義。".into()),
                "Attributes" if value.contains("Reparse") || value.split_whitespace().any(|part|part.starts_with('l'))=>{
                    return Err("壓縮檔含連結或重新分析點。".into());
                }
                "Symbolic Link"|"Hard Link"|"Reparse"|"Alternate Stream"=>{
                    return Err("壓縮檔含連結或額外資料串流。".into());
                }
                "Encrypted" if value=="+"=>return Err("工作室壓縮檔不可加密。".into()),
                _=>(),
            }
        }
        let path=path.ok_or("壓縮檔項目缺少路徑。")?.replace('\\',"/");
        local::relative(&path)?;
        if path.split('/').next()!=Some(PORTABLE) || !paths.insert(path.to_ascii_lowercase())
            || paths.len()>MAX_FILES {
            return Err("工作室壓縮檔含非預期、重複或過多的路徑。".into());
        }
        total=total.checked_add(size.ok_or("壓縮檔項目缺少大小。")?).filter(|&n| n<=LIMIT)
            .ok_or("解壓後的創作環境超過 100 GB 上限。")?;
    }
    if total==0 || !paths.contains(&format!("{}/python_embeded/python.exe",PORTABLE.to_ascii_lowercase()))
        || !paths.contains(&format!("{}/comfyui/main.py",PORTABLE.to_ascii_lowercase())) {
        return Err("壓縮檔缺少 ComfyUI 主要程式。".into());
    }
    Ok(total)
}

fn protected(name:&str)->bool {
    let lower=name.to_ascii_lowercase().replace('\\',"/");
    if matches!(lower.as_str(),"comfyui/input/example.png"|"comfyui/output/_output_images_will_be_put_here") {
        // These are stock archive files. Their installer identity is required
        // just as for any other tracked file.
        return false;
    }
    ["comfyui/input","comfyui/output","comfyui/temp","comfyui/user"]
        .iter().any(|p| lower==*p || lower.strip_prefix(p).is_some_and(|s|s.starts_with('/')))
}

fn inventory(dir:&PinnedDir, prefix:&str, receipt:&mut Receipt, cancel:&AtomicBool, depth:usize)->Result<()> {
    stopped(cancel)?;
    if depth>48 {return Err("工作室環境的目錄層級過多。".into());}
    for entry in dir.read()? {
        stopped(cancel)?;
        let entry=entry.map_err(local::ioerr)?;
        let name=entry.file_name();
        let name=name.to_str().ok_or("環境檔案位置含無效文字。")?;
        let key=if prefix.is_empty() {name.to_owned()} else {format!("{prefix}/{name}")};
        local::relative(&key)?;
        if receipt.files.len()+receipt.dirs.len()>=MAX_FILES || key.eq_ignore_ascii_case(RECEIPT) {
            return Err("環境檔案數超限或含非預期的識別檔。".into());
        }
        let file_type=entry.file_type().map_err(local::ioerr)?;
        if file_type.is_dir() {
            let child=dir.child(name)?.ok_or("解壓目錄已變更。")?;
            receipt.dirs.insert(key.clone());
            inventory(&child,&key,receipt,cancel,depth+1)?;
        } else {
            let f=dir.file(name,false)?.ok_or("解壓檔案已變更。")?;
            if !protected(&key) {receipt.files.insert(key,local::identity(&f)?);}
        }
    }
    Ok(())
}

fn stage_package(root:&Path,package:&Path,catalog_size:u64,pending_e:u64,cancel:&AtomicBool)->Result<Stage> {
    let package_str=package.to_str().ok_or("壓縮檔路徑無效。")?;
    let list=run_7zip(&["l","-slt","-ba","-sccUTF-8","--",package_str],root,true,cancel)?;
    let expanded=archive_plan(std::str::from_utf8(&list).map_err(|_|"壓縮清單含無效文字。")?)?;
    if catalog_size.checked_add(expanded).is_none_or(|n|n>LIMIT) {
        return Err("創作套件與解壓環境合計超過 100 GB。".into());
    }
    reserve(root,expanded+pending_e)?;
    let stage=Stage::new(root)?;
    let mut stage_pins=Dirs::default();
    stage_pins.walk(&stage.path,false)?;
    run_7zip(&["x","-aos","-y","-xr!.git","-xr!update","-xr!*.bat","-xr!*.cmd","--",package_str],
        &stage.path,false,cancel)?;
    if !environment(&stage.path.join(PORTABLE))? {return Err("解壓後缺少 ComfyUI 或 Python。".into());}
    Ok(stage)
}

fn write_receipt(root:&Path,record:&Receipt)->Result<()> {
    let stage=root.join(local::unique(".studio-receipt"));
    let mut marker=local::new_file(&stage)?;
    let written=(|| {
        serde_json::to_writer(&mut marker,record).map_err(|e|format!("無法記錄安裝檔案：{e}"))?;
        marker.flush().and_then(|_|marker.sync_all()).map_err(local::ioerr)?;
        local::publish(&marker,&root.join(RECEIPT),false)
    })();
    if written.is_err() {let _=local::delete(marker);}
    written
}

pub(super) fn extract(root:&Path,target:&Path,package:&Path,_verified:File,item:&Item,catalog_size:u64,
    pending_e:u64,cancel:&AtomicBool)->Result<()> {
    let stage=stage_package(root,package,catalog_size,pending_e,cancel)?;
    let unpacked=stage.path.join(PORTABLE);
    let mut stage_pins=Dirs::default();
    let mut receipt=Receipt{version:1,package_sha:item.sha256.clone(),files:BTreeMap::new(),dirs:BTreeSet::new()};
    {
        let dir=PinnedDir::open(&unpacked)?.ok_or("解壓後的工作室位置已變更。")?;
        inventory(&dir,"",&mut receipt,cancel,0)?;
        write_receipt(&unpacked,&receipt)?;
    }
    stopped(cancel)?;
    reserve(root,pending_e)?;
    let dir=stage_pins.mutable_dir(&unpacked)?.ok_or("解壓後的工作室位置已變更。")?;
    local::publish(&dir,&target,false)?;
    Ok(())
}

pub(super) fn has_receipt(portable:&Path)->Result<bool> {
    Ok(Dirs::default().file(&portable.join(RECEIPT),false)?.is_some())
}

fn digest(file:&mut File,buf:&mut[u8],cancel:&AtomicBool)->Result<[u8;32]> {
    let mut hash=Sha256::new();
    loop {
        stopped(cancel)?;
        let n=file.read(buf).map_err(local::ioerr)?;
        if n==0 {break;}
        hash.update(&buf[..n]);
    }
    Ok(hash.finalize().into())
}

fn parent_name(path:&str)->(&str,&str) {path.rsplit_once(['/', '\\']).unwrap_or(("",path))}

fn grouped(files:&BTreeMap<String,Identity>)->BTreeMap<&str,Vec<(&str,&str,&Identity)>> {
    let mut groups=BTreeMap::<_,Vec<_>>::new();
    for (path,id) in files {
        let (parent,name)=parent_name(path);
        groups.entry(parent).or_default().push((name,path.as_str(),id));
    }
    groups
}

fn matched_receipt(reference:&Path,portable:&Path,item:&Item,cancel:&AtomicBool,
    progress:&dyn Fn(usize,usize))->Result<Receipt> {
    let mut reference_record=Receipt{version:1,package_sha:item.sha256.clone(),files:BTreeMap::new(),dirs:BTreeSet::new()};
    let reference_dir=PinnedDir::open(reference)?.ok_or("參考解壓目錄已變更。")?;
    inventory(&reference_dir,"",&mut reference_record,cancel,0)?;
    drop(reference_dir);
    let mut canonical=DirCursor::open(reference)?.ok_or("參考解壓目錄已變更。")?;
    let mut installed=DirCursor::open(portable)?.ok_or("找不到待登記的工作室環境。")?;
    let mut buf=vec![0;1024*1024];
    let mut files=BTreeMap::new();
    let total=reference_record.files.len();
    let mut visited=0;
    for (parent,batch) in grouped(&reference_record.files) {
        stopped(cancel)?;
        let expected=canonical.at(parent)?.ok_or("參考解壓目錄已變更。")?;
        let available=installed.at(parent).ok().flatten();
        for (name,path,_) in batch {
            stopped(cancel)?;
            visited+=1;
            progress(visited,total);
            let Some(dir)=available else {continue};
            let Ok(Some(mut found))=dir.file(name,false) else {continue};
            let mut stock=expected.file(name,false)?.ok_or("參考解壓檔案已變更。")?;
            let id=local::identity(&found)?;
            if stock.metadata().map_err(local::ioerr)?.len()==found.metadata().map_err(local::ioerr)?.len()
                && digest(&mut stock,&mut buf,cancel)?==digest(&mut found,&mut buf,cancel)? {
                files.insert(path.to_owned(),id);
            }
        }
    }
    let mut dirs=BTreeSet::new();
    for name in files.keys() {
        for (end,_) in name.match_indices('/') {
            if reference_record.dirs.contains(&name[..end]) {dirs.insert(name[..end].to_owned());}
        }
    }
    Ok(Receipt{files,dirs,..reference_record})
}

pub(super) fn adopt(root:&Path,portable:&Path,package:&Path,_verified:File,item:&Item,
    catalog_size:u64,pending_e:u64,cancel:&AtomicBool,progress:&dyn Fn(usize,usize))->Result<()> {
    let stage=stage_package(root,package,catalog_size,pending_e,cancel)?;
    let mut pins=Dirs::default();
    if !pins.walk(portable,false)? {return Err("找不到待登記的工作室環境。".into());}
    let receipt=matched_receipt(&stage.path.join(PORTABLE),portable,item,cancel,progress)?;
    for critical in ["python_embeded/python.exe","ComfyUI/main.py"] {
        if !receipt.files.keys().any(|name|name.eq_ignore_ascii_case(critical)) {
            return Err(format!("現有環境的 {critical} 與官方壓縮檔不符，無法安全登記。"));
        }
    }
    stopped(cancel)?;
    write_receipt(portable,&receipt)
}

pub(super) fn remove(root:&Path,portable:&Path,item:&Item)->Result<bool> {
    let marker=portable.join(RECEIPT);
    let package=item.target(root,root);
    let mut root_pins=Dirs::default();
    let Some(receipt)=root_pins.file(&marker,false)? else {
        let present=|p:&Path| match fs::symlink_metadata(p) {
            Ok(_)=>Ok(true),
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(false),
            Err(e)=>Err(local::ioerr(e)),
        };
        if present(&portable)? {
            return Err("現有的 ComfyUI 環境或壓縮檔缺少本程式的安裝紀錄，已保留。".into());
        }
        if let Some(mut file)=root_pins.file(&package,true)? {
            download::verify(&mut file,item,&AtomicBool::new(false))?;
            local::delete(file)?;
        }
        return Ok(false);
    };
    let receipt_id=local::identity(&receipt)?;
    let mut raw=Vec::new();
    (&receipt).take(MAX_LIST+1).read_to_end(&mut raw).map_err(local::ioerr)?;
    if raw.len() as u64>MAX_LIST {return Err("創作環境安裝紀錄超過大小限制。".into());}
    let record:Receipt=serde_json::from_slice(&raw).map_err(|_|"創作環境安裝紀錄無效。")?;
    if record.version!=1 || !record.package_sha.eq_ignore_ascii_case(&item.sha256)
        || record.files.len()+record.dirs.len()>MAX_FILES {
        return Err("創作環境安裝紀錄與套件版本不相符。".into());
    }
    for path in &record.dirs { local::relative(path)?; }
    for path in record.files.keys() {
        local::relative(path)?;
        if protected(path) || path.eq_ignore_ascii_case(RECEIPT) {return Err("移除紀錄含受保護的位置。".into());}
    }
    // Verify the archive and every installed file before removing any item.
    let mut package_pins=Dirs::default();
    let package_handle=if let Some(mut file)=package_pins.file(&package,true)? {
        download::verify(&mut file,item,&AtomicBool::new(false))?;
        Some(file)
    } else {None};
    let groups=grouped(&record.files);
    let mut cursor=DirCursor::open(portable)?.ok_or("找不到要移除的工作室環境。")?;
    let mut eligible=BTreeSet::new();
    for (&parent,batch) in &groups {
        let Some(dir)=cursor.at(parent)? else {continue};
        for &(name,path,expected) in batch {
            if let Some(file)=dir.file(name,true)? {
                if local::identity(&file)?==*expected {eligible.insert(path);}
            }
        }
    }
    for (parent,batch) in groups {
        let Some(dir)=cursor.at(parent)? else {continue};
        for (name,path,expected) in batch {
            if !eligible.contains(path) {continue;}
            if let Some(file)=dir.file(name,true)? {
                if local::identity(&file)?==*expected {local::delete(file)?;}
            }
        }
    }
    if let Some(file)=package_handle {local::delete(file)?;}
    let mut paths:Vec<_>=record.dirs.iter().map(|name|name.replace('\\',"/")).collect();
    paths.sort_unstable();
    // Remove empty owned folders only. Existing user content is kept.
    for path in paths.iter().rev() {
        let (parent,name)=parent_name(path);
        if let Some(dir)=cursor.at(parent)? {dir.remove_empty(name)?;}
    }
    drop(cursor);
    drop(receipt);
    drop(root_pins);
    let mut pins=Dirs::default();
    if let Some(receipt)=pins.file(&marker,true)? {
        if local::identity(&receipt)?!=receipt_id {return Err("安裝紀錄已變更，已保留原位置。".into());}
        local::delete(receipt)?;
    }
    drop(pins);
    match fs::remove_dir(portable) {
        Ok(())=>Ok(false),
        Err(e) if e.kind()==std::io::ErrorKind::DirectoryNotEmpty=>Ok(true),
        Err(e)=>Err(local::ioerr(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_accepts_single_portable_root_and_rejects_escapes_and_links() {
        let list=format!("Path = {PORTABLE}\\python_embeded\\python.exe\nSize = 10\n\nPath = {PORTABLE}\\ComfyUI\\main.py\nSize = 2\n");
        assert_eq!(archive_plan(&list).unwrap(),12);
        assert!(archive_plan(&format!("{list}\nPath = {PORTABLE}/../escape\nSize = 0\n")).is_err());
        assert!(archive_plan(&format!("{list}\nPath = {PORTABLE}/symlink\nSize = 0\nSymbolic Link = C:/escape\n")).is_err());
        assert!(archive_plan(&format!("{list}\nPath = unrelated\nSize = 0\n")).is_err());
        assert!(archive_plan(&format!("{list}\nPath = {PORTABLE}/new\nSize = {LIMIT}\n")).is_err());
    }

    #[test]
    fn user_locations_are_protected_case_insensitively() {
        assert!(protected("ComfyUI\\Output\\Asset.glb"));
        assert!(protected("comfyui/user"));
        assert!(!protected("ComfyUI/output_tools.py"));
    }

    #[test]
    fn removes_only_recorded_fixture_files() {
        let root=std::env::temp_dir().join(local::unique("nexa-studio-remove-test"));
        let portable=root.join(PORTABLE);
        fs::create_dir_all(portable.join("ComfyUI/output")).unwrap();
        let program=portable.join("engine.txt");
        let artwork=portable.join("ComfyUI/output/my-asset.glb");
        fs::write(&program,b"fixture program").unwrap();
        fs::write(&artwork,b"fixture asset").unwrap();
        let item=super::super::catalog().unwrap().into_iter().find(Item::package).unwrap();
        assert!(remove(&root,&portable,&item).is_err());
        let identity=local::identity(&File::open(&program).unwrap()).unwrap();
        let receipt=Receipt{version:1,package_sha:item.sha256.clone(),
            files:BTreeMap::from([("engine.txt".into(),identity)]),dirs:BTreeSet::new()};
        let path=portable.join(RECEIPT);
        fs::write(path,serde_json::to_vec(&receipt).unwrap()).unwrap();
        assert!(remove(&root,&portable,&item).unwrap());
        assert!(!program.exists());
        assert_eq!(fs::read(artwork).unwrap(),b"fixture asset");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn adoption_keeps_extra_and_same_size_modified_files() {
        let root=std::env::temp_dir().join(local::unique("nexa-studio-adopt-test"));
        let reference=root.join("reference");
        let portable=root.join(PORTABLE);
        fs::create_dir_all(&reference).unwrap();
        fs::create_dir_all(&portable).unwrap();
        for (name,content) in [("official.txt",b"stock"),("modified.txt",b"stock")] {
            fs::write(reference.join(name),content).unwrap();
        }
        let official=portable.join("official.txt");
        let modified=portable.join("modified.txt");
        let extra=portable.join("extra.txt");
        fs::write(&official,b"stock").unwrap();
        fs::write(&modified,b"other").unwrap();
        fs::write(&extra,b"extra").unwrap();
        let item=super::super::catalog().unwrap().into_iter().find(Item::package).unwrap();
        let record=matched_receipt(&reference,&portable,&item,&AtomicBool::new(false),&|_,_|{}).unwrap();
        assert_eq!(record.files.keys().map(String::as_str).collect::<Vec<_>>(),vec!["official.txt"]);
        write_receipt(&portable,&record).unwrap();
        assert!(remove(&root,&portable,&item).unwrap());
        assert!(!official.exists());
        assert_eq!(fs::read(&modified).unwrap(),b"other");
        assert_eq!(fs::read(&extra).unwrap(),b"extra");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn grouped_removal_preserves_unrecorded_file_inside_a_nested_directory() {
        let root=std::env::temp_dir().join(local::unique("nexa-studio-nested-test"));
        let portable=root.join(PORTABLE);
        let modules=portable.join("python/Lib");
        fs::create_dir_all(modules.join("fresh")).unwrap();
        for path in ["a.py","b.py","fresh/c.py"] {fs::write(modules.join(path),b"official").unwrap();}
        let item=super::super::catalog().unwrap().into_iter().find(Item::package).unwrap();
        let mut record=Receipt{version:1,package_sha:item.sha256.clone(),files:BTreeMap::new(),dirs:BTreeSet::new()};
        let pin=PinnedDir::open(&portable).unwrap().unwrap();
        inventory(&pin,"",&mut record,&AtomicBool::new(false),0).unwrap();
        drop(pin);
        write_receipt(&portable,&record).unwrap();
        fs::write(modules.join("keep.txt"),b"user").unwrap();
        assert!(remove(&root,&portable,&item).unwrap());
        assert_eq!(fs::read(modules.join("keep.txt")).unwrap(),b"user");
        assert!(!modules.join("a.py").exists());
        assert!(!modules.join("b.py").exists());
        assert!(!modules.join("fresh").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
