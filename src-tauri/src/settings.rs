use rusqlite::{params, Connection, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{path::Path, time::Duration};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub interval: u8,
    pub model_dir: String,
    pub cache_dir: String,
    pub collapsed: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        Self::for_drives(&super::hardware::fixed_drives(), &system)
    }
}

impl Settings {
    fn for_drives(drives: &[String], system: &str) -> Self {
        let e_drive = drives.iter().find(|root| root.eq_ignore_ascii_case("E:\\"));
        let non_system = |root: &String| !root.trim_end_matches('\\').eq_ignore_ascii_case(system);
        let fallback = drives.iter().find(|root| non_system(root));
        let cache_drive = e_drive.filter(|root| non_system(root)).or(fallback);
        Self {
            interval: 2,
            model_dir: e_drive.or(fallback).map(|root| format!("{root}AI-Models")).unwrap_or_default(),
            cache_dir: cache_drive.map(|root| format!("{root}NexaForgeData\\cache")).unwrap_or_default(),
            collapsed: false,
        }
    }
}

fn validate(settings: &Settings) -> Result<(), String> {
    if !matches!(settings.interval, 1 | 2 | 5) {
        return Err("更新間隔須為 1、2 或 5 秒。".into());
    }
    for (label, path) in [("模型", &settings.model_dir), ("快取", &settings.cache_dir)] {
        if path.is_empty() { continue; }
        let bytes = path.as_bytes();
        if path.starts_with(r"\\") || path.starts_with("//") {
            return Err(format!("{label}資料夾須使用本機磁碟代號，無法使用網路或裝置路徑。"));
        }
        if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':'
            || !matches!(bytes[2], b'\\' | b'/')
            || path[2..].chars().any(|c| c.is_control() || "<>:\"|?*".contains(c))
        {
            return Err(format!("{label}資料夾須為本機磁碟的絕對路徑，或留空。"));
        }
    }
    Ok(())
}

pub fn load(path: &Path) -> Result<Settings, String> { access(path, None) }

pub fn save(path: &Path, settings: Settings) -> Result<Settings, String> {
    validate(&settings)?;
    check_directory("模型", &settings.model_dir)?;
    check_directory("快取", &settings.cache_dir)?;
    access(path, Some(settings))
}

// Only a save probes the filesystem. An unplugged drive must never prevent
// loading the old settings to correct the location.
fn check_directory(label: &str, value: &str) -> Result<(), String> {
    if value.is_empty() { return Ok(()); }
    let drive = &value[..2];
    let root = format!("{drive}\\");
    match super::hardware::drive_type(&root) {
        1 => return Err(format!("{label}資料夾的磁碟 {drive} 不存在或尚未連接。")),
        4 => return Err(format!("{label}資料夾的磁碟 {drive} 是網路磁碟，請選擇本機磁碟。")),
        2 | 3 | 5 | 6 => {}
        _ => return Err(format!("{label}資料夾的磁碟 {drive} 無法使用。")),
    }

    // Check the closest existing ancestor without creating the requested folder.
    for ancestor in Path::new(value).ancestors() {
        match std::fs::metadata(ancestor) {
            Ok(metadata) if metadata.is_dir() => return Ok(()),
            Ok(_) => return Err(format!("{label}資料夾路徑指向檔案，或上層路徑中有一般檔案。")),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) if err.raw_os_error() == Some(267) => {
                return Err(format!("{label}資料夾路徑包含一般檔案，請改選資料夾。"));
            }
            Err(_) => return Err(format!("無法存取{label}資料夾的路徑，請確認磁碟 {drive} 已就緒且允許存取。")),
        }
    }
    Err(format!("{label}資料夾的磁碟 {drive} 無法使用。"))
}

fn access(path: &Path, replacement: Option<Settings>) -> Result<Settings, String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|_| "無法建立設定資料庫目錄。")?;
    }
    let mut conn = Connection::open(path).map_err(|_| "無法開啟設定資料庫。")?;
    conn.busy_timeout(Duration::from_secs(3)).map_err(|_| "無法設定資料庫等候時間。")?;
    transact(&mut conn, replacement)
}

fn transact(conn: &mut Connection, replacement: Option<Settings>) -> Result<Settings, String> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(|_| "設定資料庫忙碌或無法寫入。")?;
    let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(|_| "無法讀取資料庫版本。")?;
    let value = match version {
        0 => {
            tx.execute_batch("CREATE TABLE settings (id INTEGER PRIMARY KEY CHECK(id=1), interval INTEGER NOT NULL CHECK(interval IN (1,2,5)), model_dir TEXT NOT NULL, cache_dir TEXT NOT NULL, collapsed INTEGER NOT NULL CHECK(collapsed IN (0,1))); PRAGMA user_version=1;").map_err(|_| "無法初始化設定資料庫。")?;
            Some(replacement.unwrap_or_default())
        }
        1 => replacement,
        _ => return Err("設定資料庫版本不相容。".into()),
    };
    if let Some(s) = value {
        tx.execute("INSERT INTO settings VALUES (1,?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET interval=excluded.interval, model_dir=excluded.model_dir, cache_dir=excluded.cache_dir, collapsed=excluded.collapsed",
            params![s.interval,s.model_dir,s.cache_dir,s.collapsed]).map_err(|_| "無法寫入設定。")?;
    }
    let s = tx.query_row("SELECT interval,model_dir,cache_dir,collapsed FROM settings WHERE id=1", [], |r| Ok(Settings {
        interval:r.get(0)?, model_dir:r.get(1)?, cache_dir:r.get(2)?, collapsed:r.get(3)?,
    })).map_err(|_| "無法讀取已儲存的設定。")?;
    validate(&s)?;
    tx.commit().map_err(|_| "無法完成設定資料庫交易。")?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_prefer_e_then_another_fixed_drive() {
        let drives: Vec<String> = [r"C:\", r"D:\", r"E:\"].map(String::from).into();
        let preferred = Settings::for_drives(&drives, "C:");
        assert_eq!(preferred.model_dir, r"E:\AI-Models");
        assert_eq!(preferred.cache_dir, r"E:\NexaForgeData\cache");
        let fallback = Settings::for_drives(&drives[..2], "C:");
        assert_eq!(fallback.model_dir, r"D:\AI-Models");
        assert_eq!(fallback.cache_dir, r"D:\NexaForgeData\cache");
        let empty = Settings::for_drives(&drives[..1], "C:");
        assert!(empty.model_dir.is_empty() && empty.cache_dir.is_empty());
    }

    #[test]
    fn legacy_directories_are_preserved_even_when_drive_is_missing() {
        let path = Path::new("file:settings-legacy?mode=memory&cache=shared");
        let keeper = Connection::open(path).unwrap();
        load(path).unwrap();
        keeper.execute("UPDATE settings SET model_dir=?1", [r"E:\NexaForgeData\models"]).unwrap();
        assert_eq!(load(path).unwrap().model_dir, r"E:\NexaForgeData\models");

        let absent = (b'A'..=b'Z').map(|n| format!("{}:\\", n as char))
            .find(|root| super::super::hardware::drive_type(root) == 1)
            .expect("本項實機測試需要一個未掛載的磁碟代號");
        let old = format!("{absent}模型");
        keeper.execute("UPDATE settings SET cache_dir=?1, model_dir=''", [&old]).unwrap();
        let mut recovered = load(path).unwrap();
        assert_eq!(recovered.cache_dir, old);
        let mut invalid = recovered.clone();
        invalid.collapsed = !recovered.collapsed;
        let err = save(path, invalid).unwrap_err();
        assert!(err.contains("快取") && err.contains("不存在"), "{err}");
        assert_eq!(load(path).unwrap(), recovered);
        recovered.cache_dir.clear();
        assert_eq!(save(path, recovered.clone()).unwrap(), recovered);
    }

    #[test]
    fn rejects_a_file_but_accepts_a_future_directory_without_creating_it() {
        let file = std::env::current_exe().unwrap();
        assert!(check_directory("模型", file.to_str().unwrap()).unwrap_err().contains("檔案"));
        let child_of_file = file.join("models");
        assert!(check_directory("模型", child_of_file.to_str().unwrap()).is_err());
        let future = file.with_file_name(format!("future-models-{}", std::process::id())).join("models");
        assert!(!future.exists());
        check_directory("模型", future.to_str().unwrap()).unwrap();
        assert!(!future.exists());
    }

    #[test]
    fn settings_migrate_and_round_trip() {
        let mut conn = Connection::open_in_memory().unwrap();
        let mut s = transact(&mut conn, None).unwrap();
        assert_eq!(s.interval, 2);
        s.interval = 5;
        s.collapsed = true;
        transact(&mut conn, Some(s.clone())).unwrap();
        assert_eq!(transact(&mut conn, None).unwrap(), s);
        conn.execute_batch("PRAGMA user_version=2").unwrap();
        assert!(transact(&mut conn, Some(Settings::default())).is_err());
        assert_eq!(conn.query_row("SELECT interval FROM settings", [], |r| r.get::<_, u8>(0)).unwrap(), 5);
    }
    #[test]
    fn invalid_settings_rejected() {
        let mut s = Settings::default();
        for path in [r"\\server\share", r"C:relative", r"\root", "relative"] {
            s.model_dir = path.into();
            assert!(validate(&s).is_err());
        }
        s.model_dir.clear();
        s.interval = 3;
        assert!(validate(&s).is_err());
    }

    #[test]
    fn settings_survive_reopening_and_rejected_save() {
        // The keeper retains this SQLite database while the public API closes
        // and reopens its own connections, without touching user preferences.
        let path = Path::new("file:settings-reopen?mode=memory&cache=shared");
        let _keeper = Connection::open(path).unwrap();
        let mut expected = load(path).unwrap();
        expected.model_dir = r"C:\測試 模型".into();
        expected.cache_dir.clear();
        expected.interval = 1;
        expected.collapsed = true;
        assert_eq!(save(path, expected.clone()).unwrap(), expected);
        let mut invalid = expected.clone();
        invalid.model_dir = r"\\server\share".into();
        assert!(save(path, invalid).is_err());
        assert_eq!(load(path).unwrap(), expected);
    }
}
