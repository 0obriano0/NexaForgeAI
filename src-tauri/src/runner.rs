//! Resolve the small set of commands eligible for an explicit execution approval.
mod process;

use crate::{store::disk::existing, workspace::Workspace};
use std::{env, ffi::OsString, fs::{self, File, OpenOptions}, os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf}, sync::atomic::{AtomicBool, Ordering}};

type Result<T> = std::result::Result<T, String>;
const ALLOWED: &str = "只接受 python 腳本.py、powershell 腳本.ps1、python -m unittest、npm test 或 cargo test。";
const TIMEOUT: &str = "命令逾時須介於 3 到 120 秒。";

pub struct Outcome {
    pub code: i32,
    pub output: String,
}

struct Prepared {
    exe: PathBuf,
    args: Vec<OsString>,
    _pins: Vec<File>,
    _parents: Vec<Workspace>,
}

impl Prepared {
    fn display(&self) -> String {
        // Always quote the executable. The approved representation is never
        // sent to a shell and cannot change argument boundaries.
        std::iter::once(format!("\"{}\"", self.exe.display()))
            .chain(self.args.iter().map(|arg| {
                let a = arg.to_string_lossy();
                if a.contains(char::is_whitespace) { format!("\"{a}\"") } else { a.into_owned() }
            })).collect::<Vec<_>>().join(" ")
    }
}

fn inside_root(path: &Path, root: &Path) -> bool {
    let mut parts = path.components();
    root.components().all(|part| parts.next().is_some_and(|component|
        component.as_os_str().to_string_lossy().eq_ignore_ascii_case(&part.as_os_str().to_string_lossy())))
}

fn pin_tool(ws: &Workspace, path: &Path) -> Result<(PathBuf, File)> {
    let absolute = fs::canonicalize(path).map_err(|_| "找不到已安裝的命令工具。")?;
    let raw = absolute.to_str().and_then(|p| p.strip_prefix(r"\\?\")).ok_or("命令工具路徑無效。")?;
    let resolved = PathBuf::from(raw);
    if raw.as_bytes().get(1..3) != Some(b":\\") || raw.contains('"')
        || inside_root(&resolved, ws.root()) || inside_root(path, ws.root())
        || resolved.file_name().map(|s| s.to_string_lossy().to_ascii_lowercase()) !=
            path.file_name().map(|s| s.to_string_lossy().to_ascii_lowercase()) {
        return Err("拒絕載入工作區工具或不相符的命令別名。".into());
    }
    // Installed Python may be a legitimate hard link. Require an ordinary
    // canonical target and pin it against write/delete while launching.
    let file = OpenOptions::new().read(true).share_mode(1).custom_flags(0x00200000)
        .open(&resolved).map_err(|_| "無法鎖定已安裝的命令工具。")?;
    use std::os::windows::fs::MetadataExt;
    if !file.metadata().is_ok_and(|m| m.is_file() && m.file_attributes() & 0x400 == 0) {
        return Err("命令工具必須是本機一般檔案。".into());
    }
    Ok((resolved, file))
}

fn executable(ws: &Workspace, filename: &str, preferred: impl IntoIterator<Item=PathBuf>) -> Result<(PathBuf, File)> {
    let paths = env::var_os("PATH").into_iter().flat_map(|p| env::split_paths(&p).collect::<Vec<_>>());
    preferred.into_iter().chain(paths.filter(|p| p.is_absolute()).map(|p| p.join(filename)))
        .find_map(|p| pin_tool(ws, &p).ok()).ok_or_else(|| format!("找不到工作資料夾以外已安裝的 {filename}。"))
}

fn script(ws: &Workspace, raw: &str, suffix: &str) -> Result<(PathBuf, File, Workspace)> {
    if raw.len() > 512 || !raw.to_ascii_lowercase().ends_with(suffix)
        || raw.split(['/', '\\']).any(|s| s.is_empty() || s == "." || s == ".." || s.starts_with(['-','.'])
            || !s.chars().all(|c| c.is_alphanumeric() || ['-', '_', '.', ' '].contains(&c))) {
        return Err("腳本須是工作資料夾內的 .py 或 .ps1 純文字檔，路徑不得包含參數或特殊字元。".into());
    }
    ws.contents(raw)?.ok_or("工作資料夾內找不到指定腳本。")?;
    let local = ws.root().join(raw.replace('/', "\\"));
    let parent = Workspace::open(local.parent().ok_or("腳本路徑無效。")?)?;
    let pin = existing(&local, 1)?.ok_or("找不到指定腳本。")?;
    // Recheck on the pinned path before returning it for process execution.
    ws.contents(raw)?.ok_or("找不到指定腳本。")?;
    Ok((local, pin, parent))
}

fn rust_tools() -> Vec<PathBuf> {
    let home = env::var_os("RUSTUP_HOME").map(PathBuf::from)
        .or_else(|| env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".rustup")));
    let mut paths = Vec::new();
    if let Some(home) = home {
        for name in ["stable-x86_64-pc-windows-msvc", "stable-aarch64-pc-windows-msvc"] {
            paths.push(home.join("toolchains").join(name).join("bin").join("cargo.exe"));
        }
    }
    paths
}

fn prepare(ws: &Workspace, command: &str) -> Result<Prepared> {
    if command.len() > 1024 || command.chars().any(char::is_control) { return Err(ALLOWED.into()); }
    let (verb, raw) = command.trim().split_once(' ').ok_or(ALLOWED)?;
    let raw = raw.trim();
    let mut args: Vec<OsString> = Vec::new();
    let mut pins = Vec::new();
    let mut parents = Vec::new();
    let system = env::var_os("SystemRoot").ok_or("無法取得 Windows 系統位置。")?;
    let (exe, tool) = match (verb, raw) {
        ("python", _) => {
            args.extend(["-E", "-s", "-B", "-X", "utf8"].map(OsString::from));
            if raw == "-m unittest" {
                args.extend(["-m", "unittest"].map(OsString::from));
            } else {
                let (path, file, parent) = script(ws, raw, ".py")?;
                args.push(path.into_os_string()); pins.push(file); parents.push(parent);
            }
            let preferred = env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Python/bin/python.exe"));
            executable(ws, "python.exe", preferred)?
        }
        ("powershell", _) => {
            let (path, file, parent) = script(ws, raw, ".ps1")?;
            args.extend(["-NoProfile", "-NonInteractive", "-File"].map(OsString::from));
            args.push(path.into_os_string()); pins.push(file); parents.push(parent);
            pin_tool(ws, &Path::new(&system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))?
        }
        ("npm", "test") => {
            let (node, file) = executable(ws, "node.exe", env::var_os("ProgramFiles")
                .map(|dir| PathBuf::from(dir).join("nodejs/node.exe")))?;
            let (cli, pin) = pin_tool(ws, &node.parent().ok_or(ALLOWED)?.join("node_modules/npm/bin/npm-cli.js"))?;
            parents.push(Workspace::open(cli.parent().ok_or(ALLOWED)?)?);
            args.extend([cli.into_os_string(), "--offline".into(), "test".into()]);
            pins.push(pin);
            (node, file)
        }
        ("cargo", "test") => {
            args.extend(["test", "--offline"].map(OsString::from));
            executable(ws, "cargo.exe", rust_tools())?
        }
        _ => return Err(ALLOWED.into()),
    };
    parents.push(Workspace::open(exe.parent().ok_or(ALLOWED)?)?);
    pins.push(tool);
    Ok(Prepared {exe,args,_pins:pins,_parents:parents})
}

pub fn describe(ws: &Workspace, command: &str) -> Result<String> {
    Ok(prepare(ws, command)?.display())
}

pub fn run(ws: &Workspace, command: &str, expected: &str, timeout: u64, stop: &AtomicBool) -> Result<Outcome> {
    if !(3..=120).contains(&timeout) { return Err(TIMEOUT.into()); }
    if stop.load(Ordering::Acquire) { return Err("命令已取消。".into()); }
    let approved = prepare(ws, command)?;
    if approved.display() != expected { return Err("解析後的命令已變更，請重新核准。".into()); }
    process::run(ws.root(), &approved, timeout, stop)
}

#[cfg(test)]
mod tests;
