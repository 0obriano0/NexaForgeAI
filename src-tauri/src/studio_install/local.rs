use serde::{Deserialize, Serialize};
use std::{
    ffi::c_void, fs::{self, File}, io,
    os::windows::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}, io::AsRawHandle},
    path::{Component, Path, PathBuf, Prefix},
    sync::{Arc,atomic::{AtomicU64, Ordering}},
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) type Result<T> = std::result::Result<T,String>;
const NOFOLLOW:u32 = 0x00200000;
const BACKUP_SEMANTICS:u32 = 0x02000000;
const DELETE:u32 = 0x10000;

#[link(name="kernel32")]
unsafe extern "system" {
    fn GetDriveTypeW(root:*const u16)->u32;
    fn GetDiskFreeSpaceExW(root:*const u16,avail:*mut u64,total:*mut u64,free:*mut u64)->i32;
    fn GetFileInformationByHandleEx(file:*mut c_void,class:i32,info:*mut c_void,len:u32)->i32;
    fn SetFileInformationByHandle(file:*mut c_void,class:u32,info:*const c_void,len:u32)->i32;
    fn GetLocalTime(t:*mut [u16;8]);
}

fn wide(p:&Path)->Vec<u16> {p.as_os_str().encode_wide().chain(Some(0)).collect()}
pub(super) fn ioerr(e:io::Error)->String {format!("無法存取創作工作室檔案：{e}")}
fn os_error()->String {ioerr(io::Error::last_os_error())}

pub(super) fn valid_component(name:&str)->bool {
    let stem=name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    !name.is_empty() && !name.ends_with(['.',' ']) && !name.contains('~') && name.encode_utf16().count()<=255
        && !name.chars().any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
        && !matches!(stem.as_str(),"CON"|"NUL"|"PRN"|"AUX"|"CLOCK$"|"CONIN$"|"CONOUT$")
        && !["COM","LPT"].iter().any(|p| stem.strip_prefix(p).is_some_and(|n|
            matches!(n,"¹"|"²"|"³") || n.len()==1 && n.as_bytes()[0].is_ascii_digit()))
}

pub(super) fn relative(path:&str)->Result<()> {
    if path.len()>2048 || !path.split(['/', '\\']).all(valid_component) {
        return Err("創作工作室清單含不安全的相對路徑。".into());
    }
    Ok(())
}

pub(super) fn disk_root(path:&Path)->Result<String> {
    if !path.is_absolute() || path.components().any(|c| match c {
        Component::Normal(n) => !n.to_str().is_some_and(valid_component),
        Component::ParentDir => true,
        _ => false,
    }) {return Err("請選擇本機固定磁碟的完整路徑。".into());}
    let Some(Component::Prefix(prefix))=path.components().next() else {return Err("缺少本機磁碟代號。".into())};
    let Prefix::Disk(letter)=prefix.kind() else {return Err("不支援網路或裝置路徑。".into())};
    let disk=format!("{}:\\",char::from(letter));
    if unsafe{GetDriveTypeW(wide(Path::new(&disk)).as_ptr())}!=3 {return Err("只支援本機固定磁碟。".into());}
    Ok(disk)
}

pub(super) fn free(disk:&str)->Result<u64> {
    let mut avail=0;
    if unsafe{GetDiskFreeSpaceExW(wide(Path::new(disk)).as_ptr(),&mut avail,std::ptr::null_mut(),std::ptr::null_mut())}==0 {
        return Err(os_error());
    }
    Ok(avail)
}

#[repr(C)]
#[derive(Default)]
struct Standard { allocation:i64,end:i64,links:u32,delete_pending:u8,directory:u8 }

fn info<T:Default>(file:&File,class:i32)->Result<T> {
    let mut out=T::default();
    let ok=unsafe{GetFileInformationByHandleEx(file.as_raw_handle(),class,(&mut out as *mut T).cast(),
        std::mem::size_of::<T>() as u32)};
    if ok==0 {return Err(os_error());}
    Ok(out)
}

fn checked(file:&File,dir:bool)->Result<()> {
    let meta=file.metadata().map_err(ioerr)?;
    if meta.file_attributes() & 0x400!=0 || if dir {!meta.is_dir()} else {!meta.is_file() || info::<Standard>(file,1)?.links!=1} {
        return Err("創作工作室路徑含連結、硬連結或不符的檔案類型。".into());
    }
    Ok(())
}

#[repr(C)]
#[derive(Default)]
struct FileId { volume:u64,id:[u8;16] }

#[derive(Serialize,Deserialize,PartialEq,Eq)]
pub(super) struct Identity { volume:u64,id:[u8;16],size:u64,modified:u64 }
impl Identity {
    pub(super) fn same_file(&self, other:&Self)->bool {self.volume==other.volume && self.id==other.id}
}

pub(super) fn identity(file:&File)->Result<Identity> {
    let key:FileId=info(file,18)?;
    let meta=file.metadata().map_err(ioerr)?;
    Ok(Identity{volume:key.volume,id:key.id,size:meta.len(),modified:meta.last_write_time()})
}

#[derive(Default)]
pub(super) struct Dirs(Vec<File>);

impl Dirs {
    pub(super) fn walk(&mut self,path:&Path,create:bool)->Result<bool> {
        disk_root(path)?;
        for dir in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
            let open=|| File::options().access_mode(0x80).share_mode(3).custom_flags(NOFOLLOW|BACKUP_SEMANTICS).open(dir);
            let file=match open() {
                Ok(f)=>f,
                Err(e) if e.kind()==io::ErrorKind::NotFound && create =>{
                    match fs::create_dir(dir) {
                        Ok(())=>(), Err(e) if e.kind()==io::ErrorKind::AlreadyExists=>(), Err(e)=>return Err(ioerr(e)),
                    }
                    open().map_err(ioerr)?
                }
                Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(false),
                Err(e)=>return Err(ioerr(e)),
            };
            checked(&file,true)?;
            self.0.push(file);
        }
        Ok(true)
    }

    pub(super) fn file(&mut self,path:&Path,delete:bool)->Result<Option<File>> {
        disk_root(path)?;
        if !self.walk(path.parent().ok_or("缺少檔案目錄。")?,false)? { return Ok(None); }
        open_file(path,delete)
    }

    pub(super) fn mutable_dir(&mut self,path:&Path)->Result<Option<File>> {
        disk_root(path)?;
        if !self.walk(path.parent().ok_or("缺少環境上層目錄。")?,false)? { return Ok(None); }
        match File::options().access_mode(DELETE|0x80).share_mode(3)
            .custom_flags(NOFOLLOW|BACKUP_SEMANTICS).open(path)
        {
            Ok(file)=>{checked(&file,true)?; Ok(Some(file))}
            Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(None),
            Err(e)=>Err(ioerr(e)),
        }
    }
}

fn open_file(path:&Path,delete:bool)->Result<Option<File>> {
    let access=0x80000000 | if delete { DELETE } else { 0 };
    match File::options().access_mode(access).share_mode(1).custom_flags(NOFOLLOW).open(path) {
        Ok(file)=>{checked(&file,false)?; Ok(Some(file))}
        Err(e) if e.kind()==io::ErrorKind::NotFound=>Ok(None),
        Err(e)=>Err(ioerr(e)),
    }
}

/// Fixed ancestor handles deny delete sharing for the full lifetime of a
/// traversal. Descending pins just the next directory, using the same checks.
pub(super) struct PinnedDir { path:PathBuf, pins:Vec<Arc<File>> }

impl PinnedDir {
    pub(super) fn open(path:&Path)->Result<Option<Self>> {
        let mut dirs=Dirs::default();
        if !dirs.walk(path,false)? {return Ok(None);}
        Ok(Some(Self {path:path.into(),pins:dirs.0.into_iter().map(Arc::new).collect()}))
    }

    fn path_for(&self,name:&str)->Result<PathBuf> {
        if !valid_component(name) {return Err("工作室目錄內有無效的名稱。".into());}
        Ok(self.path.join(name))
    }

    pub(super) fn read(&self)->Result<fs::ReadDir> {fs::read_dir(&self.path).map_err(ioerr)}

    pub(super) fn child(&self,name:&str)->Result<Option<Self>> {
        let path=self.path_for(name)?;
        let file=match File::options().access_mode(0x80).share_mode(3).custom_flags(NOFOLLOW|BACKUP_SEMANTICS).open(&path) {
            Ok(file)=>file,
            Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(None),
            Err(e)=>return Err(ioerr(e)),
        };
        checked(&file,true)?;
        let mut pins=self.pins.clone();
        pins.push(Arc::new(file));
        Ok(Some(Self{path,pins}))
    }

    pub(super) fn file(&self,name:&str,delete:bool)->Result<Option<File>> {
        open_file(&self.path_for(name)?,delete)
    }

    pub(super) fn remove_empty(&self,name:&str)->Result<()> {
        let path=self.path_for(name)?;
        let file=match File::options().access_mode(DELETE|0x80).share_mode(3)
            .custom_flags(NOFOLLOW|BACKUP_SEMANTICS).open(path)
        {
            Ok(file)=>file,
            Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(()),
            Err(e)=>return Err(ioerr(e)),
        };
        checked(&file,true)?;
        match mark_delete(&file) {
            Err(e) if e.kind()==io::ErrorKind::DirectoryNotEmpty=>Ok(()),
            result=>result.map_err(ioerr),
        }
    }
}

pub(super) struct DirCursor(Vec<(String,PinnedDir)>);

impl DirCursor {
    pub(super) fn open(root:&Path)->Result<Option<Self>> {
        Ok(PinnedDir::open(root)?.map(|dir| Self(vec![(String::new(),dir)])))
    }

    pub(super) fn at(&mut self,relative:&str)->Result<Option<&PinnedDir>> {
        let components=relative.split(['/', '\\']).filter(|name|!name.is_empty()).collect::<Vec<_>>();
        let shared=self.0.iter().skip(1).zip(&components).take_while(|((a,_),b)|a.as_str()==**b).count();
        self.0.truncate(shared+1);
        for part in &components[shared..] {
            let Some(dir)=self.0.last().expect("pinned root").1.child(part)? else {return Ok(None)};
            self.0.push(((*part).into(),dir));
        }
        Ok(self.0.last().map(|(_,dir)|dir))
    }
}

pub(super) fn lock(path:&Path)->Result<File> {
    let f=File::options().read(true).write(true).share_mode(0).create(true)
        .truncate(false).custom_flags(NOFOLLOW).open(path)
        .map_err(|e|format!("創作工作室或模型清單忙碌：{e}"))?;
    checked(&f,false)?;
    Ok(f)
}

pub(super) fn new_file(path:&Path)->Result<File> {
    let f=File::options().read(true).write(true).access_mode(0xc0000000|DELETE).share_mode(1).create_new(true)
        .custom_flags(NOFOLLOW).open(path).map_err(ioerr)?;
    checked(&f,false)?;
    Ok(f)
}

pub(super) fn open_part(path:&Path)->Result<File> {
    let f=File::options().read(true).write(true).access_mode(0xc0000000|DELETE).share_mode(1)
        .custom_flags(NOFOLLOW).open(path).map_err(ioerr)?;
    checked(&f,false)?;
    Ok(f)
}

pub(super) fn publish(file:&File,target:&Path,replace:bool)->Result<()> {
    #[repr(C)]
    struct Rename { flags:u32,root:*mut c_void,length:u32,name:[u16;1] }
    let name:Vec<u16>=target.as_os_str().encode_wide().collect();
    let size=std::mem::size_of::<Rename>()+name.len()*2;
    let mut buffer=vec![0usize;size.div_ceil(std::mem::size_of::<usize>())];
    unsafe {
        let data=buffer.as_mut_ptr().cast::<Rename>();
        (*data).flags=u32::from(replace);
        (*data).length=(name.len()*2) as u32;
        std::ptr::copy_nonoverlapping(name.as_ptr(),std::ptr::addr_of_mut!((*data).name).cast::<u16>(),name.len());
        if SetFileInformationByHandle(file.as_raw_handle(),3,data.cast(),size as u32)==0 {return Err(os_error());}
    }
    Ok(())
}

pub(super) fn delete(file:File)->Result<()> {
    mark_delete(&file).map_err(ioerr)
}

fn mark_delete(file:&File)->io::Result<()> {
    let yes=1u8;
    if unsafe{SetFileInformationByHandle(file.as_raw_handle(),4,(&yes as *const u8).cast(),1)}==0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn unique(prefix:&str)->String {
    static N:AtomicU64=AtomicU64::new(0);
    let time=SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    format!("{prefix}-{}-{time}-{}",std::process::id(),N.fetch_add(1,Ordering::Relaxed))
}

pub(super) fn date()->String {
    let mut t=[0;8];
    unsafe{GetLocalTime(&mut t)};
    format!("{:04}-{:02}-{:02}",t[0],t[1],t[3])
}
