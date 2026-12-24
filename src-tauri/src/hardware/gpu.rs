mod vulkan;

use libloading::os::windows::Library;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::ptr;

// LOAD_LIBRARY_SEARCH_SYSTEM32 keeps driver entry points out of the process search path.
fn library(name: &str) -> Result<Library, Option<bool>> {
    unsafe { Library::load_with_flags(name, 0x800) }.map_err(|err| {
        let code = std::error::Error::source(&err)
            .and_then(|source| source.downcast_ref::<std::io::Error>())
            .and_then(std::io::Error::raw_os_error);
        (code == Some(126)).then_some(false)
    })
}

type Handle = *mut c_void;
type Status = c_int;

#[derive(Default)]
pub(super) struct Metrics {
    pub name: Option<String>,
    pub usage: Option<u32>,
    pub temp: Option<u32>,
    pub total: Option<u64>,
    pub free: Option<u64>,
}

struct Probe {
    nvml: Option<Nvml>,
    fallback: Option<String>,
    cuda: Option<bool>,
    vulkan: Option<bool>,
}

#[derive(Default)]
pub(super) struct Sample {
    pub metrics: Metrics,
    pub cuda: Option<bool>,
    pub vulkan: Option<bool>,
}

pub(super) struct Reader {
    requests: std::sync::mpsc::SyncSender<std::sync::mpsc::Sender<Sample>>,
}

impl Reader {
    pub fn start() -> Option<Self> {
        let (requests, jobs) = std::sync::mpsc::sync_channel::<std::sync::mpsc::Sender<Sample>>(1);
        std::thread::Builder::new().name("gpu-driver".into()).spawn(move || {
            let mut probe = Probe::new();
            for reply in jobs {
                let _ = reply.send(Sample { metrics: probe.read(), cuda: probe.cuda, vulkan: probe.vulkan });
            }
        }).ok()?;
        Some(Self { requests })
    }

    pub fn sample(&self) -> Option<Sample> {
        let (reply, result) = std::sync::mpsc::channel();
        self.requests.try_send(reply).ok()?;
        result.recv_timeout(std::time::Duration::from_millis(750)).ok()
    }
}

impl Probe {
    pub fn new() -> Self {
        let nvml = Nvml::open();
        let (vulkan, adapter) = vulkan::probe();
        Self { nvml, cuda: cuda().unwrap_or_else(|status| status), vulkan, fallback: adapter.or_else(display_name) }
    }
    pub fn read(&mut self) -> Metrics {
        if let Some(metrics) = self.nvml.as_ref().and_then(Nvml::read) {
            return metrics;
        }
        Metrics { name: self.fallback.clone(), ..Metrics::default() }
    }
}

fn cuda() -> Result<Option<bool>, Option<bool>> {
    let lib = library("nvcuda.dll")?;
    unsafe {
        let init = lib.get::<unsafe extern "system" fn(u32) -> Status>(b"cuInit\0").map_err(|_| None)?;
        let count = lib.get::<unsafe extern "system" fn(*mut c_int) -> Status>(b"cuDeviceGetCount\0").map_err(|_| None)?;
        let mut devices = 0;
        match init(0) {
            0 if count(&mut devices) == 0 => Ok(Some(devices > 0)),
            100 => Ok(Some(false)), // CUDA_ERROR_NO_DEVICE
            _ => Ok(None),
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct Util { gpu: u32, memory: u32 }
#[repr(C)]
#[derive(Default)]
struct Memory { total: u64, free: u64, used: u64 }

struct Nvml { lib: Library, shutdown: unsafe extern "C" fn() -> Status }

impl Nvml {
    fn open() -> Option<Self> {
        let lib = library("nvml.dll").ok()?;
        unsafe {
            let init = *lib.get::<unsafe extern "C" fn() -> Status>(b"nvmlInit_v2\0").ok()?;
            let shutdown = *lib.get::<unsafe extern "C" fn() -> Status>(b"nvmlShutdown\0").ok()?;
            (init() == 0).then(|| Self { lib, shutdown })
        }
    }
    fn read(&self) -> Option<Metrics> {
        unsafe {
            let by_index = self.lib.get::<unsafe extern "C" fn(u32, *mut Handle) -> Status>(b"nvmlDeviceGetHandleByIndex_v2\0").ok()?;
            let mut dev = ptr::null_mut();
            if by_index(0, &mut dev) != 0 || dev.is_null() { return None; }
            let name_fn = self.lib.get::<unsafe extern "C" fn(Handle, *mut c_char, u32) -> Status>(b"nvmlDeviceGetName\0").ok()?;
            let mut buf = [0u8; 128];
            if name_fn(dev, buf.as_mut_ptr().cast(), buf.len() as u32) != 0 { return None; }
            let name = CStr::from_bytes_until_nul(&buf).ok()?.to_str().ok()?.trim();
            if name.is_empty() { return None; }
            let mut util = Util::default();
            let usage = self.lib.get::<unsafe extern "C" fn(Handle, *mut Util) -> Status>(b"nvmlDeviceGetUtilizationRates\0").ok()
                .filter(|f| f(dev, &mut util) == 0 && util.gpu <= 100).map(|_| util.gpu);
            let mut celsius = 0;
            let temp = self.lib.get::<unsafe extern "C" fn(Handle, u32, *mut u32) -> Status>(b"nvmlDeviceGetTemperature\0").ok()
                .filter(|f| f(dev, 0, &mut celsius) == 0 && celsius <= 150).map(|_| celsius);
            let mut mem = Memory::default();
            let valid = self.lib.get::<unsafe extern "C" fn(Handle, *mut Memory) -> Status>(b"nvmlDeviceGetMemoryInfo\0").ok()
                .is_some_and(|f| f(dev, &mut mem) == 0 && mem.total > 0 && mem.free <= mem.total);
            Some(Metrics { name: Some(name.into()), usage, temp, total: valid.then_some(mem.total), free: valid.then_some(mem.free) })
        }
    }
}
impl Drop for Nvml { fn drop(&mut self) { unsafe { (self.shutdown)(); } } }

#[repr(C)]
struct DisplayDevice {
    size: u32, device: [u16; 32], name: [u16; 128], flags: u32,
    id: [u16; 128], key: [u16; 128],
}
#[link(name="user32")]
unsafe extern "system" {
    fn EnumDisplayDevicesW(device: *const u16, index: u32, out: *mut DisplayDevice, flags: u32) -> i32;
}

fn display_name() -> Option<String> {
    let decode = |s: &[u16]| String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())]);
    for index in 0..64 {
        let mut device: DisplayDevice = unsafe { std::mem::zeroed() };
        device.size = std::mem::size_of::<DisplayDevice>() as u32;
        if unsafe { EnumDisplayDevicesW(ptr::null(), index, &mut device, 0) } == 0 { break; }
        // Reject remote and mirroring drivers. PCI identity excludes software adapters.
        if device.flags & (0x04000000 | 8) == 0 && decode(&device.id).starts_with("PCI\\") {
            let name = decode(&device.name);
            if !name.is_empty() { return Some(name); }
        }
    }
    None
}
