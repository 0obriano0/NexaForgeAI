use super::Result;
use std::{fs::{self,File,OpenOptions},io::{self,Read,Seek,SeekFrom},os::windows::fs::{MetadataExt,OpenOptionsExt},
    path::{Component,Path,PathBuf}};

const REPARSE:u32 = 0x400;
pub(super) fn ordinary(path:&Path, directory:bool) -> Result<File> {
    // Open the reparse point itself and hold a handle without delete sharing.
    let file = OpenOptions::new().read(true).share_mode(1|2)
        .custom_flags(0x00200000 | 0x02000000).open(path).map_err(|e| format!("無法開啟聊天資料路徑：{e}"))?;
    let info = file.metadata().map_err(|_| "無法檢查聊天資料路徑。")?;
    if info.file_attributes() & REPARSE != 0 || (if directory { !info.is_dir() } else { !info.is_file() }) {
        return Err("聊天資料路徑不可使用重新分析點、連結或非預期的檔案類型。".into());
    }
    Ok(file)
}

pub(super) struct Location {pub dir:PathBuf, _pins:Vec<File>}
impl Location {
    pub fn open(db:&Path) -> Result<Self> {
        if !db.is_absolute() || db.file_name()!=Some("chats.sqlite3".as_ref())
            || db.components().any(|c| matches!(c,Component::ParentDir)) {
            return Err("聊天資料庫路徑無效。".into());
        }
        let parent = db.parent().ok_or("聊天資料庫缺少上層目錄。")?;
        let mut pins=Vec::new();
        for component in parent.ancestors().collect::<Vec<_>>().into_iter().rev() {
            pins.push(ordinary(component,true)?);
        }
        pins.push(ordinary(db,false)?);
        for suffix in ["-wal","-shm","-journal"] {
            let mut side = db.as_os_str().to_os_string();
            side.push(suffix);
            match fs::symlink_metadata(&side) {
                Ok(m) if m.file_attributes() & REPARSE != 0 || !m.is_file() => return Err("聊天資料庫附屬檔案路徑不安全。".into()),
                Err(e) if e.kind()!=io::ErrorKind::NotFound => return Err("無法檢查聊天資料庫附屬檔案。".into()),
                _ => (),
            }
        }
        let dir = parent.join("backups");
        match fs::create_dir(&dir) {
            Ok(()) => (),
            Err(e) if e.kind()==io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(format!("無法建立聊天備份資料夾：{e}")),
        }
        pins.push(ordinary(&dir,true)?);
        Ok(Self {dir,_pins:pins})
    }
    pub fn entries(&self) -> Result<Vec<String>> {
        let mut names=Vec::new();
        for entry in fs::read_dir(&self.dir).map_err(|_| "無法列出聊天備份。")? {
            let entry=entry.map_err(|_| "無法讀取聊天備份清單。")?;
            let Some(name)=entry.file_name().to_str().map(str::to_owned) else { continue };
            if !owned(&name) { continue; }
            let m=fs::symlink_metadata(entry.path()).map_err(|_| "無法檢查備份檔案。")?;
            if m.is_file() && m.file_attributes() & REPARSE==0 {
                let mut file=ordinary(&entry.path(),false)?;
                let mut marker=[0;4];
                file.seek(SeekFrom::Start(68)).map_err(|_| "無法讀取備份識別碼。")?;
                match file.read_exact(&mut marker) {
                    Ok(()) if i32::from_be_bytes(marker)==super::BACKUP_ID => names.push(name),
                    Ok(()) => (),
                    Err(e) if e.kind()==io::ErrorKind::UnexpectedEof => (),
                    Err(_) => return Err("無法讀取備份識別碼。".into()),
                }
            }
        }
        names.sort_unstable_by(|a,b| b.cmp(a));
        Ok(names)
    }
}

pub(super) fn owned(name:&str) -> bool {
    let Some(body)=name.strip_prefix("nexaforge-chats-").and_then(|s| s.strip_suffix(".sqlite3")) else { return false };
    let mut parts=body.split('-');
    matches!((parts.next(),parts.next(),parts.next(),parts.next()),(Some(stamp),Some(day),Some("daily"|"before"),None)
        if stamp.len()==20 && day.len()==8 && stamp.bytes().chain(day.bytes()).all(|b| b.is_ascii_digit()))
}

pub(super) fn standalone(path:&Path) -> Result<File> {
    let pin=ordinary(path,false)?;
    for suffix in ["-journal","-wal","-shm"] {
        let mut name=path.as_os_str().to_os_string();
        name.push(suffix);
        match fs::symlink_metadata(name) {
            Err(e) if e.kind()==io::ErrorKind::NotFound => (),
            _ => return Err("備份不是已封存的獨立 SQLite 檔案。".into()),
        }
    }
    Ok(pin)
}
