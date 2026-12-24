mod gpu;

use serde::Serialize;
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};
use sysinfo::System;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    cpu_name: Option<String>,
    cores: Option<usize>,
    threads: Option<usize>,
    cpu_usage: Option<f32>,
    gpu_name: Option<String>,
    gpu_usage: Option<u32>,
    gpu_temp: Option<u32>,
    vram_total: Option<f64>,
    pub(crate) vram_free: Option<f64>,
    ram_total: Option<f64>,
    pub(crate) ram_free: Option<f64>,
    os: Option<String>,
    cuda: Option<bool>,
    vulkan: Option<bool>,
    disks: Vec<Disk>,
}

#[derive(Debug, Serialize)]
struct Disk { drive: String, free: f64, total: f64 }

fn gib(bytes: u64) -> f64 { bytes as f64 / 1_073_741_824.0 }
fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() }

#[link(name="kernel32")]
unsafe extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn GetDiskFreeSpaceExW(root: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    fn GetSystemTimes(idle: *mut FileTime, kernel: *mut FileTime, user: *mut FileTime) -> i32;
    fn GetActiveProcessorGroupCount() -> u16;
}

#[repr(C)]
#[derive(Default)]
struct FileTime { low: u32, high: u32 }

impl FileTime {
    fn ticks(&self) -> u64 { (u64::from(self.high) << 32) | u64::from(self.low) }
}

fn cpu_times() -> Option<(u64, u64)> {
    let mut idle = FileTime::default();
    let mut kernel = FileTime::default();
    let mut user = FileTime::default();
    // GetSystemTimes covers only the calling group on multi-group systems.
    let ok = unsafe { GetActiveProcessorGroupCount() == 1 && GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 };
    ok.then(|| (idle.ticks(), kernel.ticks() + user.ticks()))
}

fn cpu_percent(old: (u64, u64), new: (u64, u64)) -> Option<f32> {
    let idle = new.0.checked_sub(old.0)?;
    let total = new.1.checked_sub(old.1)?;
    let busy = total.checked_sub(idle)?;
    (total != 0).then(|| (100.0 * busy as f64 / total as f64) as f32)
}

pub(super) fn drive_type(root: &str) -> u32 { unsafe { GetDriveTypeW(wide(root).as_ptr()) } }

pub(super) fn fixed_drives() -> Vec<String> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26).filter(|n| mask & (1 << n) != 0)
        .map(|n| format!("{}:\\", (b'A' + n) as char)).filter(|s| drive_type(s) == 3).collect()
}

fn disks() -> Vec<Disk> {
    fixed_drives().into_iter().filter_map(|drive| {
        let (mut free, mut total) = (0, 0);
        let ok = unsafe { GetDiskFreeSpaceExW(wide(&drive).as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
        (ok != 0 && total > 0 && free <= total).then(|| Disk { drive, free: gib(free), total: gib(total) })
    }).collect()
}

type Reply = mpsc::Sender<Snapshot>;
static REQUESTS: OnceLock<Result<mpsc::SyncSender<Reply>, String>> = OnceLock::new();

pub fn snapshot() -> Result<Snapshot, String> {
    // One sampler bounds outstanding driver calls even if a driver stops responding.
    let requests = REQUESTS.get_or_init(|| {
        let (send, receive) = mpsc::sync_channel(1);
        std::thread::Builder::new().name("hardware-sampler".into()).spawn(move || sample_loop(receive))
            .map(|_| send).map_err(|_| "無法啟動硬體取樣。".into())
    }).as_ref().map_err(Clone::clone)?;
    let (reply, result) = mpsc::channel();
    requests.try_send(reply).map_err(|_| "硬體取樣暫時無法使用。")?;
    result.recv_timeout(Duration::from_secs(4)).map_err(|_| "硬體取樣逾時或中斷。".into())
}

fn sample_loop(receive: mpsc::Receiver<Reply>) {
    let mut system = System::new();
    system.refresh_cpu_list(sysinfo::CpuRefreshKind::nothing());
    let mut previous = cpu_times();
    let mut last_cpu = Instant::now();
    let cores = System::physical_core_count();
    let os = System::long_os_version();
    let gpu_reader = gpu::Reader::start();
    for reply in receive {
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.saturating_sub(last_cpu.elapsed()));
        let current = cpu_times();
        let usage = previous.zip(current).and_then(|(old, new)| cpu_percent(old, new));
        previous = current;
        last_cpu = Instant::now();
        system.refresh_memory();
        let gpu = gpu_reader.as_ref().and_then(gpu::Reader::sample).unwrap_or_default();
        let metrics = gpu.metrics;
        let total = system.total_memory();
        let free = system.available_memory();
        let cpus = system.cpus();
        let _ = reply.send(Snapshot {
            cpu_name: cpus.first().map(|c| c.brand().trim()).filter(|s| !s.is_empty()).map(str::to_owned),
            cores, threads: (!cpus.is_empty()).then_some(cpus.len()),
            cpu_usage: usage,
            ram_total: (total > 0).then(|| gib(total)), ram_free: (total > 0 && free <= total).then(|| gib(free)),
            os: os.clone(), cuda: gpu.cuda, vulkan: gpu.vulkan, disks: disks(),
            gpu_name: metrics.name, gpu_usage: metrics.usage, gpu_temp: metrics.temp,
            vram_total: metrics.total.map(gib), vram_free: metrics.free.map(gib),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_matches_contract_on_windows() {
        let first = snapshot().unwrap();
        let next = snapshot().unwrap();
        assert!(next.ram_total.is_some() && next.threads.is_some());
        if unsafe { GetActiveProcessorGroupCount() } == 1 {
            assert!(first.cpu_usage.is_some() && next.cpu_usage.is_some());
        }
        let value = serde_json::to_value(&next).unwrap();
        let fields = ["cpuName", "cores", "threads", "cpuUsage", "gpuName", "gpuUsage",
            "gpuTemp", "vramTotal", "vramFree", "ramTotal", "ramFree", "os", "cuda", "vulkan", "disks"];
        assert_eq!(value.as_object().unwrap().len(), fields.len());
        for field in fields { assert!(value.get(field).is_some(), "{field}"); }
        println!("{value}");
    }
}
