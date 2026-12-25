use crate::{engines::runtime::job::Job, store::disk::existing, workspace::Workspace};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    ffi::c_void,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    os::windows::{io::{FromRawHandle, OwnedHandle}, process::CommandExt},
    path::{Path, PathBuf, Prefix, Component},
    process::{Child, Command, Stdio},
    sync::{atomic::{AtomicBool, Ordering}, mpsc::{self, RecvTimeoutError}},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::System::Threading::{
    OpenThread, ResumeThread, CREATE_NO_WINDOW, CREATE_SUSPENDED, THREAD_SUSPEND_RESUME,
};

type Result<T> = std::result::Result<T, String>;

const PYTHON_HASH: &str = "ef8f51028ac5329641985112f8efb1c2d4c47c86b8011ddf7e6fae21e2b4e5a1";
const MAIN_HASH: &str = "5ed5f544570ef172488cf471bb92e4ae6979dd553abab2b04ba1e481be046c7b";
const WORKER: &str = concat!(include_str!("../studio/turntable.py"), "\n",include_str!("../studio/worker.py"));
const BOOTSTRAP: &str = "import json,sys;exec(json.loads(sys.stdin.buffer.readline()))";
const TIMEOUT: Duration = Duration::from_secs(45 * 60);
const POLL: Duration = Duration::from_millis(100);
const LINE_LIMIT: usize = 16 * 1024;

fn encode_worker() -> Result<String> {
    let quoted = serde_json::to_string(WORKER).map_err(|_| "無法準備創作工作程式。")?;
    let mut ascii = String::with_capacity(quoted.len());
    for c in quoted.chars() {
        if c.is_ascii() {
            ascii.push(c);
        } else {
            use std::fmt::Write as _;
            for unit in c.encode_utf16(&mut [0; 2]) {
                write!(ascii, "\\u{unit:04x}").map_err(|_| "無法編碼創作工作程式。")?;
            }
        }
    }
    Ok(ascii)
}

fn pin_verified(path: &Path, expected: &str, label: &str) -> Result<File> {
    let file = existing(path, 1).ok().flatten()
        .ok_or_else(|| format!("找不到安全的{label}檔案。請檢查本機創作環境。"))?;
    let mut bytes = Vec::new();
    (&file).take(1024 * 1024).read_to_end(&mut bytes)
        .map_err(|_| format!("無法讀取{label}檔案。"))?;
    let digest: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    if digest != expected || bytes.len() >= 1024 * 1024 {
        return Err(format!("{label}版本驗證失敗。請檢查本機創作環境。"));
    }
    Ok(file)
}

fn studio_dir(path: &Path) -> Result<Workspace> {
    Workspace::open(path).map_err(|_| "創作路徑無法開啟或含有連結。".into())
}

fn ensure_cache(path: &Path) -> Result<Workspace> {
    match fs::create_dir(path) {
        Ok(()) => (),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
        Err(_) => return Err("無法建立 E 槽創作快取。".into()),
    }
    studio_dir(path)
}

fn configure_env(command: &mut Command, work: &Path, python: &Path) -> Result<Vec<Workspace>> {
    let parent = work.parent().ok_or("找不到創作快取的上層資料夾。")?;
    if !matches!(parent.components().next(), Some(Component::Prefix(p))
        if matches!(p.kind(), Prefix::Disk(b'E' | b'e'))) {
        return Err("創作工作與快取須使用 E 槽。".into());
    }
    let cache = parent.join("cache");
    let mut pins = vec![ensure_cache(&cache)?];
    for name in [
        "TEMP", "TMP", "XDG_CACHE_HOME", "TORCH_HOME", "HF_HOME", "CUDA_CACHE_PATH",
        "TRITON_CACHE_DIR", "TORCHINDUCTOR_CACHE_DIR", "MPLCONFIGDIR", "NUMBA_CACHE_DIR",
        "USERPROFILE", "APPDATA", "LOCALAPPDATA",
    ] {
        let dir = cache.join(name);
        pins.push(ensure_cache(&dir)?);
        command.env(name, dir);
    }
    let system_root = PathBuf::from(std::env::var_os("SystemRoot").ok_or("無法取得 Windows 系統位置。")?);
    let path = std::env::join_paths([python.to_path_buf(), system_root.join("System32")])
        .map_err(|_| "無法設定創作程式的搜尋路徑。")?;
    command.env("SystemRoot", &system_root).env("WINDIR", &system_root).env("PATH", path);
    for (key, value) in [
        ("HF_HUB_OFFLINE", "1"), ("TRANSFORMERS_OFFLINE", "1"), ("HF_HUB_DISABLE_TELEMETRY", "1"),
        ("DO_NOT_TRACK", "1"), ("PIP_NO_INDEX", "1"), ("PYTHONUTF8", "1"),
        ("PYTHONDONTWRITEBYTECODE", "1"), ("NO_PROXY", "*"),
    ] {
        command.env(key, value);
    }
    Ok(pins)
}

#[repr(C)]
struct ThreadEntry {
    size: u32,
    usage: u32,
    id: u32,
    owner: u32,
    priority: i32,
    delta: i32,
    flags: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> *mut c_void;
    fn Thread32First(snapshot: *mut c_void, entry: *mut ThreadEntry) -> i32;
    fn Thread32Next(snapshot: *mut c_void, entry: *mut ThreadEntry) -> i32;
}

fn resume(child: &Child) -> Result<()> {
    const ERROR: &str = "無法繼續已隔離的創作程序。";
    // A newly suspended process has not run its primary thread yet.
    unsafe {
        let raw = CreateToolhelp32Snapshot(4, 0); // TH32CS_SNAPTHREAD
        if raw as isize == -1 { return Err(ERROR.into()); }
        let _snapshot = OwnedHandle::from_raw_handle(raw);
        let mut entry: ThreadEntry = std::mem::zeroed();
        entry.size = std::mem::size_of_val(&entry) as u32;
        if Thread32First(raw, &mut entry) == 0 { return Err(ERROR.into()); }
        let mut id = None;
        loop {
            if entry.owner == child.id() && id.replace(entry.id).is_some() {
                return Err(ERROR.into());
            }
            entry.size = std::mem::size_of_val(&entry) as u32;
            if Thread32Next(raw, &mut entry) == 0 { break; }
        }
        let handle = OpenThread(THREAD_SUSPEND_RESUME, 0, id.ok_or(ERROR)?);
        if handle.is_null() { return Err(ERROR.into()); }
        let _thread = OwnedHandle::from_raw_handle(handle);
        if ResumeThread(handle) != 1 { return Err(ERROR.into()); }
    }
    Ok(())
}

struct Worker {
    child: Child,
    job: Option<Job>,
}

impl Worker {
    fn spawn(command: &mut Command) -> Result<Self> {
        let job = Job::new().map_err(|_| "無法建立創作程序群組。")?;
        let mut child = command.spawn().map_err(|_| "無法啟動本機創作程式。")?;
        if job.assign(&child).is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return Err("無法隔離創作程序群組，已停止啟動。".into());
        }
        let worker = Self { child, job: Some(job) };
        resume(&worker.child)?;
        Ok(worker)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        drop(self.job.take());
        let _ = self.child.wait();
    }
}

fn diagnostic(text: &str) -> Option<&'static str> {
    let text = text.to_ascii_lowercase();
    if text.contains("out of memory") || text.contains("cuda error: memory") || text.contains("顯示記憶體不足") {
        Some("顯示記憶體不足。請縮小尺寸或關閉其他占用顯示記憶體的工作後再試。")
    } else if text.contains("引擎連線中斷") || text.contains("引擎已中止")
        || text.contains("connection reset") || text.contains("server disconnected")
        || text.contains("connection closed") || text.contains("winerror 10054") {
        Some("本機創作引擎已中斷，這次作品未完成。請按「重做」再試。")
    } else if text.contains("modulenotfounderror") || text.contains("no module named") || text.contains("dll load failed") {
        Some("創作引擎缺少必要元件。請檢查本機創作環境。")
    } else if text.contains("no such file") || text.contains("filenotfound") || text.contains("model not found") {
        Some("找不到創作所需的模型或檔案。請檢查本機模型與輸入檔。")
    } else if text.contains("unidentifiedimageerror") || text.contains("請使用 2500 萬像素內") {
        Some("圖片無法讀取。請使用 2500 萬像素內的 PNG、JPEG 或 WebP。")
    } else if text.contains("逾時") || text.contains("timeout") {
        Some("本機創作引擎逾時。請確認引擎與顯示卡可用。")
    } else if text.contains("loopback only") || text.contains("local names only") {
        Some("本機創作程式嘗試存取非本機連線，工作已停止。")
    } else if text.contains("幀數不完整") || text.contains("未收到完整圖片") || text.contains("影片只收到") || text.contains("影片時間軸") {
        Some("引擎產出不完整。請重新製作。")
    } else {
        None
    }
}

fn log_diagnostic(work: &Path) -> Option<&'static str> {
    let mut log = existing(&work.join("engine.log"), 7).ok().flatten()?;
    let len = log.metadata().ok()?.len();
    log.seek(SeekFrom::Start(len.saturating_sub(LINE_LIMIT as u64))).ok()?;
    let mut bytes = Vec::new();
    log.take(LINE_LIMIT as u64).read_to_end(&mut bytes).ok()?;
    diagnostic_lines(&String::from_utf8_lossy(&bytes))
}

fn diagnostic_lines(text: &str) -> Option<&'static str> {
    // ComfyUI logs unavailable optional backends at INFO even on a successful run.
    text.lines().rev().filter(|line| !line.trim_start().starts_with("[INFO]")).find_map(diagnostic)
}

#[test]
fn optional_backends_do_not_mask_a_worker_exit() {
    let info = "[INFO] No module named 'triton'";
    assert_eq!(diagnostic_lines(info), None);
    assert_eq!(diagnostic_lines(&format!("{info}\nCUDA out of memory")), diagnostic("out of memory"));
    assert!(diagnostic("本機引擎連線中斷，請重新製作").unwrap().contains("中斷"));
    assert!(diagnostic("影片時間軸或幀數不正確").is_some());
}

fn progress_label(value: &Value) -> String {
    let stage = value["stage"].as_str().unwrap_or_default();
    let class_name = |value: &str| {
        !value.is_empty() && value.len() <= 64 &&
            value.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    };
    if matches!(stage, "啟動本機創作引擎" | "正在封裝影片" | "完成")
        || stage.strip_prefix("處理節點 · ").is_some_and(class_name)
        || stage.split_once(" · ").is_some_and(|(node, ratio)| {
            class_name(node) && ratio.split_once(" / ").is_some_and(|(done, total)| {
                done.parse::<u32>().is_ok() && total.parse::<u32>().is_ok()
            })
        })
    {
        stage.into()
    } else {
        "正在處理作品".into()
    }
}

fn monitor(
    worker: &mut Worker,
    lines: mpsc::Receiver<io::Result<Vec<u8>>>,
    sent: mpsc::Receiver<io::Result<()>>,
    work: &Path,
    cancel: &AtomicBool,
    progress: &dyn Fn(u32, String),
    start: Instant,
) -> Result<Value> {
    let mut status = None;
    let mut stream_closed = false;
    let mut last_progress = 0;
    let mut final_message = None;
    let mut failure = None;
    let mut worker_error = false;
    let mut write_failed = false;
    loop {
        if cancel.load(Ordering::Acquire) { return Err("已取消創作。".into()); }
        if start.elapsed() >= TIMEOUT { return Err("創作超過 45 分鐘，已停止。".into()); }
        if matches!(sent.try_recv(), Ok(Err(_))) { write_failed = true; }
        if !stream_closed {
            match lines.recv_timeout(POLL) {
                Ok(Ok(line)) => {
                    if let Ok(value) = serde_json::from_slice::<Value>(&line) {
                        if let Some(error) = value["error"].as_str() {
                            worker_error = true;
                            failure = diagnostic(error);
                        } else if let Some(percent) = value["percent"].as_u64().filter(|n| *n <= 100) {
                            if percent == 100 {
                                final_message = Some(value);
                            } else {
                                // Worker percentage can reset when moving between stages.
                                last_progress = last_progress.max(percent as u32);
                                progress(last_progress, progress_label(&value));
                                final_message = None;
                            }
                        }
                    }
                }
                Ok(Err(_)) => return Err("無法讀取本機創作進度。".into()),
                Err(RecvTimeoutError::Disconnected) => stream_closed = true,
                Err(RecvTimeoutError::Timeout) => (),
            }
        } else if status.is_none() {
            thread::sleep(POLL);
        }
        if status.is_none() {
            status = worker.child.try_wait().map_err(|_| "無法確認創作程序狀態。")?;
            if status.is_some() {
                // Dispose of descendants and any stdout handles they might still hold.
                drop(worker.job.take());
            }
        }
        if stream_closed {
            if let Some(exit) = status {
                if exit.success() && !worker_error && !write_failed {
                    if let Some(value) = final_message { return Ok(value); }
                }
                return Err(failure.or_else(|| log_diagnostic(work)).unwrap_or(
                    "本機創作程式未產出完整結果。請檢查模型、輸入檔與本機創作環境。",
                ).into());
            }
        }
    }
}

pub fn render(task: Value, cancel: &AtomicBool, progress: &dyn Fn(u32, String)) -> Result<Value> {
    let start = Instant::now();
    if cancel.load(Ordering::Acquire) { return Err("已取消創作。".into()); }
    let work = Path::new(task["work"].as_str().ok_or("缺少創作工作目錄。")?);
    let dest = Path::new(task["dest"].as_str().ok_or("缺少創作輸出位置。")?);
    let portable = crate::studio_install::portable_root()?;
    let python_dir = portable.join("python_embeded");
    let python = python_dir.join("python.exe");
    let comfy = portable.join("ComfyUI");
    let _pinned_work = studio_dir(work)?;
    let _pinned_python_dir = studio_dir(&python_dir)?;
    let _pinned_comfy_dir = studio_dir(&comfy)?;
    let _python_file = pin_verified(&python, PYTHON_HASH, "Python")?;
    let _main_file = pin_verified(&comfy.join("main.py"), MAIN_HASH, "創作引擎入口")?;
    let mut input = encode_worker()?.into_bytes();
    input.push(b'\n');
    serde_json::to_writer(&mut input, &task).map_err(|_| "無法編碼創作工作資料。")?;
    input.push(b'\n');

    let mut command = Command::new(&python);
    command.env_clear();
    let _cache_dirs = configure_env(&mut command, work, &python_dir)?;
    command.current_dir(work).args(["-s", "-B", "-Xutf8", "-c", BOOTSTRAP])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
    if cancel.load(Ordering::Acquire) { return Err("已取消創作。".into()); }

    let final_message = thread::scope(|scope| {
        let mut worker = Worker::spawn(&mut command)?;
        let mut stdin = worker.child.stdin.take().ok_or("無法開啟創作程式輸入。")?;
        let stdout = worker.child.stdout.take().ok_or("無法開啟創作進度串流。")?;
        let (sent_tx, sent_rx) = mpsc::sync_channel(1);
        let (lines_tx, lines_rx) = mpsc::sync_channel(16);
        thread::Builder::new().spawn_scoped(scope, move || {
            let result = stdin.write_all(&input);
            drop(stdin);
            let _ = sent_tx.send(result);
        }).map_err(|_| "無法建立創作輸入執行緒。")?;
        thread::Builder::new().spawn_scoped(scope, move || {
            let mut stdout = BufReader::new(stdout);
            loop {
                let mut line = Vec::new();
                match (&mut stdout).take(LINE_LIMIT as u64 + 1).read_until(b'\n', &mut line) {
                    Ok(0) => break,
                    Ok(n) if n <= LINE_LIMIT => {
                        if lines_tx.send(Ok(line)).is_err() { break; }
                    }
                    Ok(_) => {
                        let _ = lines_tx.send(Err(io::Error::other("oversized worker record")));
                        break;
                    }
                    Err(error) => {
                        let _ = lines_tx.send(Err(error));
                        break;
                    }
                }
            }
        }).map_err(|_| "無法建立創作進度執行緒。")?;
        // Receivers are released on return and Worker kills descendants before
        // the scope joins its pipe threads, including on cancellation or panic.
        monitor(&mut worker, lines_rx, sent_rx, work, cancel, progress, start)
    })?;
    if cancel.load(Ordering::Acquire) { return Err("已取消創作。".into()); }
    let output = existing(dest, 1).ok().flatten().ok_or("找不到安全的創作輸出檔。")?;
    if output.metadata().map_or(true, |meta| meta.len() == 0) {
        return Err("創作輸出檔案為空或無法驗證。".into());
    }
    progress(100, "完成".into());
    Ok(final_message)
}
