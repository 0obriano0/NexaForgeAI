use super::*;
use std::{sync::atomic::AtomicUsize, thread, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

fn fixture() -> PathBuf {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = env::temp_dir().join(format!("nexa-runner-{}-{unique}-{}", std::process::id(), COUNT.fetch_add(1,Ordering::Relaxed)));
    fs::create_dir(&dir).unwrap();
    dir
}

#[test]
fn rejects_unapproved_shapes_and_rechecks_the_approved_display() {
    let root = fixture();
    fs::write(root.join("test.py"),"raise SystemExit(17)\n").unwrap();
    let ws = Workspace::open(&root).unwrap();
    for bad in ["python ../test.py", "python test.py; calc", "python -c print(1)", "powershell -Command echo",
        "python test.py:stream", "python test.py & node", "python dir\\..\\test.py", "npm install", "cargo test --release", "python -m venv"] {
        assert!(describe(&ws,bad).is_err(),"{bad}");
    }
    let line = describe(&ws,"python test.py").unwrap();
    assert!(line.contains("-E -s -B -X utf8") && line.contains("test.py"));
    assert!(run(&ws,"python test.py","old approval",3,&AtomicBool::new(false)).is_err());
    assert!(run(&ws,"python test.py",&line,2,&AtomicBool::new(false)).is_err());
    assert!(run(&ws,"python test.py",&line,121,&AtomicBool::new(false)).is_err());
    assert!(run(&ws,"python test.py",&line,3,&AtomicBool::new(true)).is_err());
    let result = run(&ws,"python test.py",&line,10,&AtomicBool::new(false)).unwrap();
    assert_eq!(result.code,17,"{}",result.output);
}

#[test]
fn python_can_import_a_sibling_module_without_writing_bytecode() {
    let root = fixture();
    fs::write(root.join("calc.py"), "def add(a, b): return a + b\n").unwrap();
    fs::write(root.join("test_add.py"), "from calc import add\nassert add(2, 3) == 5\nprint('local import ok')\n").unwrap();
    let ws = Workspace::open(&root).unwrap();
    let line = describe(&ws,"python test_add.py").unwrap();
    let result = run(&ws,"python test_add.py",&line,10,&AtomicBool::new(false)).unwrap();
    assert_eq!(result.code,0,"{}",result.output);
    assert!(result.output.contains("local import ok"));
    assert!(!root.join("__pycache__").exists());
    fs::write(root.join("test_add.py"),
        "from calc import add\nimport unittest\nclass Check(unittest.TestCase):\n    def test_add(self): self.assertEqual(add(2, 3), 5)\n").unwrap();
    let line = describe(&ws, "python -m unittest").unwrap();
    let result = run(&ws, "python -m unittest", &line, 10, &AtomicBool::new(false)).unwrap();
    assert_eq!(result.code, 0, "{}", result.output);
    assert!(result.output.contains("Ran 1 test"));
    assert!(!root.join("__pycache__").exists());
}

#[test]
fn runs_whitelisted_powershell_in_the_workspace() {
    let root = fixture();
    fs::write(root.join("check.ps1"), "Write-Output ([System.IO.Path]::GetFileName((Get-Location).Path))\n").unwrap();
    let ws = Workspace::open(&root).unwrap();
    let display = describe(&ws,"powershell check.ps1").unwrap();
    assert!(display.contains("-NoProfile -NonInteractive -File"));
    let output = run(&ws,"powershell check.ps1",&display,10,&AtomicBool::new(false)).unwrap();
    assert_eq!(output.code,0,"{}",output.output);
    assert!(output.output.contains(root.file_name().unwrap().to_str().unwrap()));
}

#[test]
fn captures_bounded_output_and_exit_code() {
    let root = fixture();
    fs::write(root.join("test.py"),
        "import sys\nprint('ok')\nprint('x' * 100000, file=sys.stderr)\nraise SystemExit(23)\n").unwrap();
    let ws = Workspace::open(&root).unwrap();
    let line = describe(&ws,"python test.py").unwrap();
    let result = run(&ws,"python test.py",&line,10,&AtomicBool::new(false)).unwrap();
    assert_eq!(result.code,23);
    assert!(result.output.contains("ok"));
    assert!(result.output.contains("其餘未保留"));
    assert!(result.output.len() < 50 * 1024);
}

#[test]
fn timeout_and_cancel_stop_real_grandchildren() {
    use windows_sys::Win32::{Foundation::{CloseHandle, WAIT_OBJECT_0}, System::Threading::{OpenProcess, WaitForSingleObject}};
    for cancel in [true,false] {
        let root = fixture();
        fs::write(root.join("wait.py"), r#"
import pathlib, subprocess, sys, time
child = subprocess.Popen([sys.executable, '-I', '-B', '-c', 'import time; time.sleep(60)'])
pathlib.Path('child.pid').write_text(str(child.pid), encoding='utf-8')
time.sleep(60)
"#).unwrap();
        let ws = Workspace::open(&root).unwrap();
        let line = describe(&ws,"python wait.py").unwrap();
        let stop = AtomicBool::new(false);
        let started = Instant::now();
        thread::scope(|scope| {
            let worker = scope.spawn(||run(&ws,"python wait.py",&line,3,&stop));
            let child_file = root.join("child.pid");
            while !child_file.is_file() && started.elapsed() < Duration::from_millis(2400) {
                thread::sleep(Duration::from_millis(20));
            }
            let pid: u32 = fs::read_to_string(&child_file).unwrap().parse().unwrap();
            let handle = unsafe { OpenProcess(0x00100000,0,pid) }; // SYNCHRONIZE
            assert!(!handle.is_null());
            if cancel { stop.store(true,Ordering::Release); }
            let result = worker.join().unwrap().unwrap();
            assert_eq!(result.code,if cancel {130} else {124},"{}",result.output);
            let ended = unsafe { WaitForSingleObject(handle,1000) };
            unsafe { CloseHandle(handle); }
            assert_eq!(ended,WAIT_OBJECT_0);
            assert!(started.elapsed() < Duration::from_secs(5));
        });
    }
}

#[test]
fn does_not_resolve_a_tool_from_the_workspace() {
    let root = fixture();
    let fake = root.join("python.exe");
    fs::write(&fake,b"fake tool").unwrap();
    let ws = Workspace::open(&root).unwrap();
    assert!(pin_tool(&ws,&fake).is_err());
    let preferred = [fake.clone()];
    assert_ne!(executable(&ws,"python.exe",preferred).unwrap().0,fake);
}

#[test]
fn npm_test_uses_the_installed_cli_offline() {
    let root = fixture();
    fs::write(root.join("package.json"),r#"{"name":"offline-fixture","version":"1.0.0","scripts":{"test":"node check.js"}}"#).unwrap();
    fs::write(root.join("check.js"),"require('node:fs').writeFileSync('npm-ran.txt','ran')\nconsole.log('npm fixture OK')\n").unwrap();
    let ws = Workspace::open(&root).unwrap();
    let line = describe(&ws,"npm test").unwrap();
    assert!(line.contains("npm-cli.js") && line.ends_with("--offline test"));
    let result = run(&ws,"npm test",&line,15,&AtomicBool::new(false)).unwrap();
    assert_eq!(result.code,0,"{}",result.output);
    assert!(root.join("npm-ran.txt").is_file(), "{} {line}: {}", root.display(), result.output);
    assert!(result.output.contains("npm fixture OK"), "{line}: {}", result.output);
}

#[test]
fn cargo_test_uses_the_installed_toolchain_offline() {
    let root = fixture();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("Cargo.toml"),"[package]\nname='offline-fixture'\nversion='0.1.0'\nedition='2021'\n").unwrap();
    fs::write(root.join("src/lib.rs"),"#[test] fn fixture() { assert_eq!(2+2,4); }\n").unwrap();
    let ws = Workspace::open(&root).unwrap();
    let line = describe(&ws,"cargo test").unwrap();
    assert!(line.ends_with("test --offline"));
    let result = run(&ws,"cargo test",&line,20,&AtomicBool::new(false)).unwrap();
    assert_eq!(result.code,0,"{}",result.output);
    assert!(result.output.contains("1 passed"));
}
