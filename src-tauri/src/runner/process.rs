use super::{Outcome, Prepared, Result};
use std::{env, ffi::c_void, io::{self, Read}, os::windows::{
    io::{AsRawHandle, FromRawHandle, OwnedHandle}, process::CommandExt,
}, path::{Path, PathBuf}, process::{Child, Command, Stdio}, ptr,
    sync::atomic::{AtomicBool, Ordering}, thread, time::{Duration, Instant}};
use windows_sys::Win32::System::{
    JobObjects::{AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE},
    Threading::{OpenThread, ResumeThread, CREATE_NO_WINDOW, CREATE_SUSPENDED, THREAD_SUSPEND_RESUME},
};

const STREAM_LIMIT: usize = 24 * 1024;
const POLL: Duration = Duration::from_millis(20);

#[repr(C)]
struct ThreadEntry {
    size: u32, usage: u32, id: u32, owner: u32, priority: i32, delta: i32, flags: u32,
}
#[link(name="kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> *mut c_void;
    fn Thread32First(snapshot: *mut c_void, entry: *mut ThreadEntry) -> i32;
    fn Thread32Next(snapshot: *mut c_void, entry: *mut ThreadEntry) -> i32;
    fn PeekNamedPipe(pipe: *mut c_void, buffer: *mut c_void, size: u32, read: *mut u32,
        available: *mut u32, left: *mut u32) -> i32;
}

fn job() -> io::Result<OwnedHandle> {
    unsafe {
        let raw = CreateJobObjectW(ptr::null(), ptr::null());
        if raw.is_null() { return Err(io::Error::last_os_error()); }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(raw, JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }
}

fn resume(child: &Child) -> io::Result<()> {
    unsafe {
        let handle = CreateToolhelp32Snapshot(4, 0); // TH32CS_SNAPTHREAD
        if handle as isize == -1 { return Err(io::Error::last_os_error()); }
        let _snapshot = OwnedHandle::from_raw_handle(handle);
        let mut entry: ThreadEntry = std::mem::zeroed();
        entry.size = std::mem::size_of::<ThreadEntry>() as u32;
        if Thread32First(handle, &mut entry) == 0 { return Err(io::Error::last_os_error()); }
        let mut id = None;
        loop {
            if entry.owner == child.id() && id.replace(entry.id).is_some() {
                return Err(io::Error::other("暫停的程序出現非預期執行緒。"));
            }
            entry.size = std::mem::size_of::<ThreadEntry>() as u32;
            if Thread32Next(handle, &mut entry) == 0 { break; }
        }
        let id = id.ok_or_else(|| io::Error::other("找不到新程序的主要執行緒。"))?;
        let handle = OpenThread(THREAD_SUSPEND_RESUME, 0, id);
        if handle.is_null() { return Err(io::Error::last_os_error()); }
        let _thread = OwnedHandle::from_raw_handle(handle);
        if ResumeThread(handle) != 1 { return Err(io::Error::other("無法恢復已加入群組的命令。")); }
        Ok(())
    }
}

#[derive(Default)]
struct Output { bytes: Vec<u8>, truncated: bool }

impl Output {
    fn collect(&mut self, pipe: &mut (impl Read + AsRawHandle)) -> io::Result<()> {
        let mut block = [0u8; 8192];
        // Bound each iteration even if another thread produces output forever.
        for _ in 0..4 {
            let mut available = 0u32;
            if unsafe { PeekNamedPipe(pipe.as_raw_handle(), ptr::null_mut(),0,ptr::null_mut(),
                &mut available,ptr::null_mut()) } == 0 {
                let error = io::Error::last_os_error();
                if matches!(error.raw_os_error(), Some(109 | 232 | 233)) { return Ok(()); }
                return Err(error);
            }
            if available == 0 { break; }
            let n = (available as usize).min(block.len());
            let count = pipe.read(&mut block[..n])?;
            let remaining = STREAM_LIMIT.saturating_sub(self.bytes.len());
            self.bytes.extend_from_slice(&block[..count.min(remaining)]);
            self.truncated |= count > remaining;
        }
        Ok(())
    }

    fn finish(self) -> String {
        let mut text: String = String::from_utf8_lossy(&self.bytes).chars()
            .filter(|c| !c.is_control() || matches!(c,'\t'|'\n'|'\r')).collect();
        let mut end = text.len().min(STREAM_LIMIT);
        while !text.is_char_boundary(end) { end -= 1; }
        let truncated = self.truncated || text.len() > end;
        text.truncate(end);
        if truncated { text.push_str("\n（此輸出串流超過 24 KiB，其餘未保留。）"); }
        text
    }
}

fn configure(c: &mut Command, root: &Path, approved: &Prepared) -> Result<()> {
    let system = PathBuf::from(env::var_os("SystemRoot").ok_or("無法取得 Windows 系統位置。")?);
    c.current_dir(root).env_clear()
        .env("SystemRoot",&system).env("WINDIR",&system).env("COMSPEC",system.join(r"System32\cmd.exe"))
        .env("PATHEXT", ".COM;.EXE;.BAT;.CMD");
    for var in ["TEMP","TMP","USERPROFILE","LOCALAPPDATA","APPDATA","CARGO_HOME","RUSTUP_HOME",
        "ProgramFiles","ProgramFiles(x86)","ProgramData","SystemDrive"] {
        if let Some(value) = env::var_os(var) { c.env(var,value); }
    }
    let tool_dir = approved.exe.parent().ok_or("找不到命令工具目錄。")?;
    let path = env::join_paths([tool_dir.to_owned(), system.join("System32"), system.join("System32/WindowsPowerShell/v1.0")])
        .map_err(|_| "無法設定命令工具搜尋路徑。")?;
    c.env("PATH",path).env("CARGO_NET_OFFLINE","true")
        .args(&approved.args).creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    Ok(())
}

pub(super) fn run(root: &Path, approved: &Prepared, timeout: u64, stop: &AtomicBool) -> Result<Outcome> {
    let start = Instant::now();
    let duration = Duration::from_secs(timeout);
    let win_error = |err| format!("無法執行核准的命令：{err}");
    let group = job().map_err(win_error)?;
    let mut command = Command::new(&approved.exe);
    configure(&mut command,root,approved)?;
    if stop.load(Ordering::Acquire) { return Err("命令已取消。".into()); }
    let mut child = command.spawn().map_err(win_error)?;
    if unsafe { AssignProcessToJobObject(group.as_raw_handle(),child.as_raw_handle()) } == 0 {
        let error = io::Error::last_os_error();
        // The process is still suspended and has not been able to create a child.
        let _ = child.kill();
        let _ = child.wait();
        return Err(win_error(error));
    }
    let mut out = child.stdout.take().ok_or("無法取得命令標準輸出。")?;
    let mut err = child.stderr.take().ok_or("無法取得命令錯誤輸出。")?;
    let mut stdout = Output::default();
    let mut stderr = Output::default();
    let state = (|| {
        if stop.load(Ordering::Acquire) { return Ok((130, Some("命令已取消。"))); }
        if start.elapsed() >= duration { return Ok((124, Some("命令執行逾時，已停止。"))); }
        resume(&child)?;
        loop {
            stdout.collect(&mut out)?;
            stderr.collect(&mut err)?;
            if stop.load(Ordering::Acquire) { return Ok((130, Some("命令已取消。"))); }
            if let Some(status) = child.try_wait()? { return Ok((status.code().unwrap_or(1),None)); }
            if start.elapsed() >= duration { return Ok((124, Some("命令執行逾時，已停止。"))); }
            thread::sleep(POLL.min(duration.saturating_sub(start.elapsed())));
        }
    })();
    // Kill any descendants even when the direct command already exited.
    unsafe { TerminateJobObject(group.as_raw_handle(), 1); }
    drop(group);
    let _ = child.wait();
    let (code, note) = state.map_err(win_error)?;
    for _ in 0..2 {
        let _ = stdout.collect(&mut out);
        let _ = stderr.collect(&mut err);
    }
    let mut output = stdout.finish();
    let errors = stderr.finish();
    if !errors.is_empty() {
        if !output.is_empty() { output.push('\n'); }
        output.push_str("標準錯誤輸出：\n");
        output.push_str(&errors);
    }
    if let Some(note) = note { output.push('\n'); output.push_str(note); }
    Ok(Outcome {code,output})
}
