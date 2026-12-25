use super::{relative_path, verify_spelling, DirectoryPins, Result, Workspace, BAD_PATH};
use std::{ffi::c_void, fs::{File, OpenOptions}, io::{self, Read, Write},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf}, sync::atomic::{AtomicU64, Ordering}, time::{SystemTime, UNIX_EPOCH}};

const LIMIT: usize = 256 * 1024;
const NO_REPARSE: u32 = 0x00200000;
const DELETE: u32 = 0x00010000;
const GENERIC_READ: u32 = 0x80000000;
const GENERIC_WRITE: u32 = 0x40000000;
const CONFLICT: &str = "檔案內容已變更，請重新檢查差異。";

#[link(name="kernel32")]
unsafe extern "system" {
    fn GetFileInformationByHandleEx(file: *mut c_void, class: i32, info: *mut c_void, len: u32) -> i32;
    fn SetFileInformationByHandle(file: *mut c_void, class: u32, info: *const c_void, len: u32) -> i32;
}

#[repr(C)]
#[derive(Default)]
struct BasicInfo {
    created: i64, accessed: i64, modified: i64, changed: i64, attributes: u32,
}

#[repr(C)]
#[derive(Default)]
struct StandardInfo {
    allocated: i64, end: i64, links: u32, delete_pending: bool, directory: bool,
}

#[repr(C)]
#[derive(Default)]
struct IdInfo {
    volume: u64, id: [u8; 16],
}

fn info<T: Default>(file: &File, class: i32) -> Result<T> {
    let mut out = T::default();
    if unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), class, (&mut out as *mut T).cast(),
        std::mem::size_of::<T>() as u32) } == 0 {
        return Err(file_error(io::Error::last_os_error()));
    }
    Ok(out)
}

fn file_error(err: io::Error) -> String {
    match err.raw_os_error() {
        Some(32 | 33) => format!("檔案正被占用。請關閉使用此檔案的程式後重試。（{err}）"),
        Some(5) => format!("存取遭拒。請確認檔案可寫，且沒有其他程式占用，再重試。（{err}）"),
        Some(112) => "磁碟空間不足，請先騰出空間後重試。".into(),
        _ => format!("工作資料夾檔案操作失敗：{err}。請確認磁碟已連接且檔案可用後重試。"),
    }
}

fn only_main_stream(file: &File) -> Result<()> {
    // FileStreamInfo returns a variable-length chain. Require exactly the
    // unnamed NTFS stream so replacing the file cannot discard other streams.
    let mut buf = [0u64; 128];
    let ok = unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), 7, buf.as_mut_ptr().cast(), 1024) };
    if ok == 0 { return Err("無法確認檔案的備用資料流，已停止操作。".into()); }
    let first = buf[0].to_le_bytes();
    let offset = u32::from_le_bytes(first[..4].try_into().unwrap());
    let len = u32::from_le_bytes(first[4..].try_into().unwrap());
    let name = "::$DATA".encode_utf16().collect::<Vec<_>>();
    let valid = offset == 0 && len as usize == name.len() * 2
        && name.iter().enumerate().all(|(i,c)| ((buf[3 + i/4] >> (i%4*16)) as u16) == *c);
    if !valid { return Err("檔案含備用資料流，已停止操作。".into()); }
    Ok(())
}

fn text_bytes(text: &str) -> Result<()> {
    if text.len() > LIMIT { return Err("只能修改不超過 256 KiB 的完整文字檔。".into()); }
    if text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        || text.starts_with("%PDF-")
        || text.lines().any(|line| line.contains("-----BEGIN ") && line.contains("PRIVATE KEY-----")
            || line.trim_start().starts_with("PuTTY-User-Key-File-")) {
        return Err("只接受一般 UTF-8 文字，已拒絕二進位或含私密金鑰的內容。".into());
    }
    Ok(())
}

struct Target {
    path: PathBuf,
    _dirs: DirectoryPins,
}

impl Target {
    fn open(work: &Workspace, relative: &str) -> Result<Self> {
        let path = work.root.join(relative_path(relative)?);
        let dirs = DirectoryPins::open(path.parent().ok_or(BAD_PATH)?)?;
        let ext = path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
        if matches!(ext.as_str(), "pdf" | "docx" | "doc" | "zip" | "exe" | "dll" | "gguf" | "sqlite" | "sqlite3" | "db") {
            return Err("只允許修改純文字檔案。".into());
        }
        Ok(Self { path, _dirs: dirs })
    }

    fn load(&self, mutate: bool) -> Result<Option<(File, String)>> {
        let mut opts = OpenOptions::new();
        opts.access_mode(GENERIC_READ | if mutate { DELETE } else { 0 })
            .share_mode(1).custom_flags(NO_REPARSE);
        let mut file = match opts.open(&self.path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return match std::fs::symlink_metadata(&self.path) {
                    Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
                    _ => Err(BAD_PATH.into()),
                };
            }
            Err(e) => return Err(file_error(e)),
        };
        verify_spelling(&self.path)?;
        let basic: BasicInfo = info(&file, 0)?;
        let standard: StandardInfo = info(&file, 1)?;
        if basic.attributes & 0x400 != 0 || standard.directory || standard.delete_pending || standard.links != 1 {
            return Err(BAD_PATH.into());
        }
        if mutate && basic.attributes & (0x1 | 0x2 | 0x4 | 0x4000) != 0 {
            return Err("唯讀、隱藏、系統或加密檔案不允許修改。".into());
        }
        only_main_stream(&file)?;
        let mut bytes = Vec::new();
        (&mut file).take((LIMIT + 1) as u64).read_to_end(&mut bytes).map_err(file_error)?;
        let original = String::from_utf8(bytes).map_err(|_|"檔案不是 UTF-8，已保留原檔。")?;
        text_bytes(&original)?;
        Ok(Some((file, original)))
    }
}

fn delete(file: &File) -> Result<()> {
    let pending = 1u8; // FILE_DISPOSITION_INFO.DeleteFile
    if unsafe { SetFileInformationByHandle(file.as_raw_handle(), 4, (&pending as *const u8).cast(), 1) } == 0 {
        return Err(file_error(io::Error::last_os_error()));
    }
    Ok(())
}

struct Temp {
    file: File,
    published: bool,
}

fn reserved_name(dir: &Path, purpose: &str) -> Result<PathBuf> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let time = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|"系統時間無效。")?.as_nanos();
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    Ok(dir.join(format!(".nexa-edit-{purpose}-{}-{time}-{n}.tmp", std::process::id())))
}

impl Temp {
    fn create(dir: &Path) -> Result<Self> {
        let path = reserved_name(dir, "new")?;
        let file = OpenOptions::new().access_mode(GENERIC_WRITE | DELETE).create_new(true)
            .share_mode(0).custom_flags(NO_REPARSE).open(path).map_err(file_error)?;
        Ok(Self {file, published:false})
    }

    fn publish(mut self, path: &Path) -> Result<()> {
        rename(&self.file, path)?;
        self.published = true;
        Ok(())
    }
}

fn rename(file: &File, path: &Path) -> Result<()> {
    // Never replace a destination, even if another process creates it
    // between the initial comparison and the commit.
    #[repr(C)]
    struct Rename { flags: u32, root: *mut c_void, length: u32, name: [u16;1] }
    let name: Vec<u16> = path.as_os_str().encode_wide().collect();
    let len = std::mem::size_of::<Rename>() + name.len() * 2;
    let mut data = vec![0usize;len.div_ceil(std::mem::size_of::<usize>())];
    unsafe {
        let r = data.as_mut_ptr().cast::<Rename>();
        (*r).length = (name.len() * 2) as u32;
        std::ptr::copy_nonoverlapping(name.as_ptr(), std::ptr::addr_of_mut!((*r).name).cast(), name.len());
        if SetFileInformationByHandle(file.as_raw_handle(), 3, r.cast(), len as u32) == 0 {
            return Err(file_error(io::Error::last_os_error()));
        }
    }
    Ok(())
}

impl Drop for Temp {
    fn drop(&mut self) {
        if !self.published { let _ = delete(&self.file); }
    }
}

fn revision(file:&File)->Result<String> {
    let id:IdInfo=info(file,18)?;
    let b:BasicInfo=info(file,0)?;
    if id.id==[0;16]||b.created<=0 {return Err("無法核對檔案身分。請改在本機磁碟上操作。".into())}
    Ok(format!("{}:{:?}:{}:{}:{}",id.volume,id.id,b.created,b.modified,b.changed))
}

impl Workspace {
    pub fn identity(&self) -> Result<String> {
        let handle = self._grant._handles.last().ok_or(BAD_PATH)?;
        let id: IdInfo = info(handle, 18)?;
        let basic: BasicInfo = info(handle, 0)?;
        if id.id == [0;16] || basic.created <= 0 { return Err("無法辨識工作資料夾身分。".into()); }
        let identifier: String = id.id.iter().map(|byte| format!("{byte:02x}")).collect();
        Ok(format!("{:016x}:{identifier}:{:016x}", id.volume, basic.created))
    }

    pub fn contents(&self, relative: &str) -> Result<Option<String>> {
        Ok(Target::open(self, relative)?.load(false)?.map(|(_, text)| text))
    }

    pub(crate) fn revision_of(&self, relative:&str, expected:&str)->Result<String>{
        let (file,text)=Target::open(self,relative)?.load(false)?.ok_or(CONFLICT)?;
        if text!=expected {return Err(CONFLICT.into())}
        revision(&file)
    }

    #[cfg(test)]
    pub fn replace(&self, relative: &str, expected: Option<&str>, next: Option<&str>) -> Result<()> {
        self.replace_revision(relative,expected,next,None)
    }

    pub(crate) fn replace_revision(&self,relative:&str,expected:Option<&str>,next:Option<&str>,stamp:Option<&str>)->Result<()> {
        if let Some(next) = next { text_bytes(next)?; }
        let target = Target::open(self, relative)?;
        let current = target.load(true)?;
        if current.as_ref().map(|(_, content)| content.as_str()) != expected { return Err(CONFLICT.into()); }
        if let Some(stamp)=stamp {
            if revision(&current.as_ref().ok_or(CONFLICT)?.0)?!=stamp{return Err(CONFLICT.into())}
        }
        if expected == next { return Ok(()); }
        match next {
            None => {
                let (file, _) = current.ok_or(CONFLICT)?;
                if info::<StandardInfo>(&file, 1)?.links != 1 { return Err(BAD_PATH.into()); }
                delete(&file)
            }
            Some(text) => {
                let parent = target.path.parent().ok_or(BAD_PATH)?;
                let mut temp = Temp::create(parent)?;
                temp.file.write_all(text.as_bytes()).and_then(|_| temp.file.sync_all()).map_err(file_error)?;
                if let Some((file, _)) = current {
                    if info::<StandardInfo>(&file, 1)?.links != 1 { return Err(BAD_PATH.into()); }
                    let backup = reserved_name(parent, "original")?;
                    rename(&file, &backup)?;
                    if let Err(error) = temp.publish(&target.path) {
                        if rename(&file, &target.path).is_err() {
                            return Err(format!("{error} 原檔已保留於同一目錄的 {}。",
                                backup.file_name().unwrap_or_default().to_string_lossy()));
                        }
                        return Err(error);
                    }
                    // The write has committed. If Windows cannot release the
                    // old file, keeping the original is safer than retrying.
                    let _ = delete(&file);
                    Ok(())
                } else {
                    temp.publish(&target.path)
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn publishing_refuses_a_destination_created_after_staging() {
    let root = super::tests::fixture();
    let path = root.join("concurrent.txt");
    let mut temp = Temp::create(&root).unwrap();
    temp.file.write_all(b"staged change").unwrap();
    std::fs::write(&path, b"other process").unwrap();
    assert!(temp.publish(&path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"other process");
    assert_eq!(std::fs::read_dir(root).unwrap().count(), 1);
}
