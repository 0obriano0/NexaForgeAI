use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) fn fixture() -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!("nexa-workspace-{}-{}-{}", std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap();
    path
}

#[test]
fn nested_files_are_read_and_search_cites_actual_lines() {
    let root = fixture();
    fs::create_dir(root.join("docs")).unwrap();
    fs::write(root.join("docs/說明.md"), "標題\n發布版本代號：CAT-42\n第三行").unwrap();
    let work = Workspace::open(&root).unwrap();
    fn require_send_sync<T: Send + Sync>(_: &T) {}
    require_send_sync(&work);
    assert_eq!(work.list().unwrap(), ["docs/說明.md"]);
    assert!(work.read(r"docs\說明.md").unwrap().contains("CAT-42"));
    assert_eq!(work.search("請找發布版本代號 cat").unwrap(), ["docs/說明.md:2:發布版本代號：CAT-42"]);
    assert!(work.search(" ").is_err());
    assert!(work.search("不存在的英文 xyz").unwrap().is_empty());
}

#[test]
fn rejects_absolute_traversal_sensitive_names_and_ads() {
    let root = fixture();
    let outside = fixture().join("outside.txt");
    fs::write(&outside, "external").unwrap();
    fs::write(root.join("safe.txt"), "regular").unwrap();
    fs::create_dir(root.join(".git")).unwrap();
    fs::write(root.join(".git/config"), "excluded").unwrap();
    fs::write(root.join(".env.local"), "secret").unwrap();
    fs::write(root.join("shortcut.url"), "shortcut").unwrap();
    fs::write(root.join("hidden-in-text.txt"), "-----BEGIN OPENSSH PRIVATE KEY-----\nplaceholder").unwrap();
    let work = Workspace::open(&root).unwrap();
    assert_eq!(work.list().unwrap(), ["hidden-in-text.txt", "safe.txt"]);
    assert!(work.read(outside.to_str().unwrap()).is_err());
    for relative in ["../outside.txt", "/safe.txt", "./safe.txt", "safe.txt:stream", "safe.txt.",
        "NUL.txt", "LPT¹.txt", ".git/config", ".ENV.local", "shortcut.url", "hidden-in-text.txt"] {
        assert!(work.read(relative).is_err(), "{relative}");
    }
    assert!(Workspace::open(root.ancestors().last().unwrap()).is_err());
    assert!(Workspace::open(&root.join(".git")).is_err());
    assert!(Workspace::open(Path::new(r"\\server\folder")).is_err());
}

#[test]
#[ignore = "需允許在隔離測試資料夾建立 NTFS 硬連結"]
fn hardlinks_are_never_read() {
    let root = fixture();
    let outside = fixture().join("outside.txt");
    fs::write(&outside, "external").unwrap();
    fs::hard_link(&outside, root.join("hardlink.txt")).unwrap();
    let work = Workspace::open(&root).unwrap();
    assert!(work.list().unwrap().is_empty());
    assert!(work.read("hardlink.txt").is_err());
    assert!(work.contents("hardlink.txt").is_err());
    assert!(work.replace("hardlink.txt", Some("external"), None).is_err());
    assert_eq!(fs::read_to_string(outside).unwrap(), "external");
}

#[test]
fn holds_root_and_ancestor_locks_and_bounds_search() {
    let parent = fixture();
    let root = parent.join("authorized");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("hits.txt"), "needle\n".repeat(200)).unwrap();
    let work = Workspace::open(&root).unwrap();
    assert!(fs::rename(&root, parent.join("renamed")).is_err());
    assert!(fs::rename(&parent, parent.with_extension("renamed")).is_err());
    assert_eq!(work.search("needle").unwrap().len(), MAX_MATCHES);
    assert!(work.read(&"a/".repeat(MAX_DEPTH + 1)).is_err());
}

#[test]
#[ignore = "需允許在隔離測試資料夾建立 Windows 目錄連接點"]
fn directory_junctions_are_never_followed() {
    use std::{os::windows::process::CommandExt, process::Command};
    let root = fixture();
    let outside = fixture();
    let secret = outside.join("external.txt");
    fs::write(&secret, "outside boundary").unwrap();
    let powershell = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let output = Command::new(powershell).creation_flags(0x08000000)
        .env("NEXA_TEST_LINK", root.join("linked")).env("NEXA_TEST_TARGET", outside)
        .args(["-NoProfile", "-NonInteractive", "-Command",
            "New-Item -ItemType Junction -Path $env:NEXA_TEST_LINK -Target $env:NEXA_TEST_TARGET -ErrorAction Stop | Out-Null"])
        .output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let work = Workspace::open(&root).unwrap();
    assert!(work.list().unwrap().is_empty());
    assert!(work.read("linked/external.txt").is_err());
    assert!(work.replace("linked/external.txt", Some("outside boundary"), Some("changed")).is_err());
    assert!(Workspace::open(&root.join("linked")).is_err());
}

#[test]
#[ignore = "需允許在隔離測試資料夾建立 Windows 符號連結"]
fn directory_and_file_links_are_never_followed() {
    use std::os::windows::fs::{symlink_dir, symlink_file};
    let root = fixture();
    let outside = fixture();
    let secret = outside.join("external.txt");
    fs::write(&secret, "outside boundary").unwrap();
    symlink_dir(&outside, root.join("linked")).unwrap();
    symlink_file(&secret, root.join("alias.txt")).unwrap();
    let work = Workspace::open(&root).unwrap();
    assert!(work.list().unwrap().is_empty());
    assert!(work.read("linked/external.txt").is_err());
    assert!(work.read("alias.txt").is_err());
    assert!(work.contents("alias.txt").is_err());
    assert!(work.replace("alias.txt", Some("outside boundary"), None).is_err());
    assert!(Workspace::open(&root.join("linked")).is_err());
}

#[test]
fn edit_cycle_preserves_exact_text_and_detects_conflicts() {
    let root = fixture();
    let work = Workspace::open(&root).unwrap();
    let original = "\u{feff}舊資料\r\n第二列\r\n";
    assert_eq!(work.contents("notes.txt").unwrap(), None);
    work.replace("notes.txt", None, Some(original)).unwrap();
    assert_eq!(work.contents("notes.txt").unwrap().as_deref(), Some(original));
    assert!(work.replace("notes.txt", None, Some("clobber")).is_err());
    work.replace("notes.txt", Some(original), Some("changed\n")).unwrap();
    assert!(work.replace("notes.txt", Some(original), None).is_err());
    work.replace("notes.txt", Some("changed\n"), None).unwrap();
    assert_eq!(work.contents("notes.txt").unwrap(), None);
    work.replace("notes.txt", None, Some(original)).unwrap();
    assert_eq!(fs::read(root.join("notes.txt")).unwrap(), original.as_bytes());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
}

#[test]
fn write_rejects_binary_oversized_paths_and_busy_files() {
    let root = fixture();
    fs::write(root.join("bad.txt"), [0xff, 0xfe, 0x00, 0x61]).unwrap();
    fs::write(root.join("large.txt"), vec![b'a'; 256*1024+1]).unwrap();
    fs::write(root.join("busy.txt"), "original").unwrap();
    let work = Workspace::open(&root).unwrap();
    for name in ["bad.txt", "large.txt", "../escape.txt", "notes.txt:stream", "missing/folder.txt",
        ".git/config", "CON.txt", "binary.pdf"] {
        assert!(work.contents(name).is_err(), "{name}");
        assert!(work.replace(name, None, Some("unsafe")).is_err(), "{name}");
    }
    let busy = File::options().write(true).open(root.join("busy.txt")).unwrap();
    assert!(work.replace("busy.txt", Some("original"), Some("overwrite")).is_err());
    drop(busy);
    assert_eq!(fs::read_to_string(root.join("busy.txt")).unwrap(),"original");
    assert_eq!(fs::read_dir(&root).unwrap().count(), 3);
}

#[test]
fn workspace_identity_survives_reopen_and_detects_replaced_root() {
    let root = fixture();
    let id = Workspace::open(&root).unwrap().identity().unwrap();
    assert_eq!(Workspace::open(&root).unwrap().identity().unwrap(), id);
    fs::rename(&root, root.with_extension("former")).unwrap();
    fs::create_dir(&root).unwrap();
    assert_ne!(Workspace::open(&root).unwrap().identity().unwrap(), id);
}
