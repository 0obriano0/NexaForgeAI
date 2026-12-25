//! Private knowledge bases, stored locally and accessed through native grants.
mod index;
mod ingest;

use crate::engines::Shared;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::{path::Path, time::Duration};
use tauri::{State, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, FilePath};

type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Source {
    pub path: String,
    pub line: usize,
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct Base { pub id: i64, pub name: String, pub files: usize }

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub added: usize, pub changed: usize, pub unchanged: usize, pub removed: usize,
    pub warnings: Vec<String>,
}

fn sql(error: rusqlite::Error) -> String {
    let category = match error.sqlite_error_code() {
        Some(rusqlite::ErrorCode::DiskFull) => "空間不足",
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked) => "資料庫使用中",
        _ => "本機儲存操作失敗",
    };
    format!("知識庫：{category}。")
}

fn open(folder: &Path) -> Result<Connection> {
    let mut conn = Connection::open_with_flags(folder.join("knowledge.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_CREATE
            | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW).map_err(sql)?;
    conn.busy_timeout(Duration::from_secs(5)).map_err(sql)?;
    conn.pragma_update(None,"foreign_keys",true).map_err(sql)?;
    let version: i64 = conn.pragma_query_value(None,"user_version",|row| row.get(0)).map_err(sql)?;
    if version == 1 { return Ok(conn); }
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(sql)?;
    let version: i64 = tx.pragma_query_value(None,"user_version",|row| row.get(0)).map_err(sql)?;
    match version {
        0 => tx.execute_batch("
            CREATE TABLE bases(id INTEGER PRIMARY KEY,name TEXT NOT NULL COLLATE NOCASE UNIQUE);
            CREATE TABLE grants(id INTEGER PRIMARY KEY, base INTEGER NOT NULL REFERENCES bases(id),
                root TEXT NOT NULL COLLATE NOCASE, identity TEXT NOT NULL, file TEXT NOT NULL COLLATE NOCASE,
                UNIQUE(base,root,file));
            CREATE TABLE documents(id INTEGER PRIMARY KEY, grant_id INTEGER NOT NULL REFERENCES grants(id),
                rel TEXT NOT NULL COLLATE NOCASE, sha256 BLOB NOT NULL, UNIQUE(grant_id,rel));
            CREATE TABLE excerpts(id INTEGER PRIMARY KEY, document_id INTEGER NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
                line INTEGER NOT NULL, text TEXT NOT NULL);
            CREATE INDEX excerpts_document ON excerpts(document_id);
            CREATE TABLE terms(excerpt_id INTEGER NOT NULL REFERENCES excerpts(id) ON DELETE CASCADE,
                term TEXT NOT NULL, count INTEGER NOT NULL, PRIMARY KEY(excerpt_id,term)) WITHOUT ROWID;
            CREATE INDEX terms_lookup ON terms(term,excerpt_id);
            PRAGMA user_version=1;").map_err(sql)?,
        1 => (),
        _ => return Err("知識庫資料庫版本不相容。".into()),
    }
    tx.commit().map_err(sql)?;
    Ok(conn)
}

fn create(conn: &Connection, name: &str) -> Result<Base> {
    let name = name.trim();
    if name.is_empty() || name.chars().count()>80 || name.chars().any(char::is_control) {
        return Err("請輸入 1 至 80 字的知識庫名稱。".into());
    }
    let n = conn.execute("INSERT INTO bases(name) VALUES (?1) ON CONFLICT(name) DO NOTHING",[name]).map_err(sql)?;
    if n == 0 { return Err("這個知識庫名稱已存在。".into()); }
    Ok(Base {id:conn.last_insert_rowid(),name:name.into(),files:0})
}

fn list(conn: &Connection) -> Result<Vec<Base>> {
    let mut stmt = conn.prepare("SELECT b.id,b.name,count(d.id) FROM bases b
        LEFT JOIN grants g ON g.base=b.id LEFT JOIN documents d ON d.grant_id=g.id GROUP BY b.id ORDER BY b.id").map_err(sql)?;
    let rows = stmt.query_map([],|r| Ok(Base {id:r.get(0)?,name:r.get(1)?,files:r.get(2)?})).map_err(sql)?;
    rows.collect::<rusqlite::Result<_>>().map_err(sql)
}

fn require_base(conn: &Connection, id: i64) -> Result<()> {
    conn.query_row("SELECT id FROM bases WHERE id=?1",[id],|r| r.get::<_,i64>(0))
        .optional().map_err(sql)?.map(|_| ()).ok_or_else(|| "找不到指定的知識庫。".into())
}

fn folder_of(state: &Shared) -> Result<&Path> { state.db.parent().ok_or_else(|| "找不到應用程式的資料目錄。".into()) }

pub fn retrieve(folder: &Path, id: i64, query: &str) -> Result<Vec<Source>> {
    let conn = open(folder)?;
    require_base(&conn,id)?;
    index::retrieve(&conn,id,query)
}

#[tauri::command]
pub async fn kb_list(state: State<'_,Shared>) -> Result<Vec<Base>> {
    crate::operation(state, |m| list(&open(folder_of(m)?)?)).await
}

#[tauri::command]
pub async fn kb_create(state: State<'_,Shared>, name: String) -> Result<Base> {
    crate::operation(state, move |m| create(&open(folder_of(m)?)?,&name)).await
}

#[tauri::command]
pub async fn kb_import(state: State<'_,Shared>,window: WebviewWindow,id: i64,folder: bool) -> Result<Option<Report>> {
    crate::operation(state, move |m| {
        let picker=window.dialog().file().set_parent(&window).set_title("加入私人知識庫來源");
        let chosen=if folder {picker.blocking_pick_folder()} else {picker.blocking_pick_file()};
        match chosen {
            None => Ok(None),
            Some(FilePath::Path(path)) => ingest::import(&mut open(folder_of(m)?)?,id,&path,folder).map(Some),
            Some(_) => Err("請使用本機檔案或資料夾。".into()),
        }
    }).await
}

#[tauri::command]
pub async fn kb_refresh(state: State<'_,Shared>, id: i64) -> Result<Report> {
    crate::operation(state, move |m| ingest::refresh(&mut open(folder_of(m)?)?,id)).await
}

#[tauri::command]
pub async fn kb_fixture(state: State<'_,Shared>, id: i64, sample: String, folder: bool) -> Result<Report> {
    #[cfg(debug_assertions)]
    if std::env::var("NEXA_AUTOMATION").as_deref()==Ok("1") && matches!(sample.as_str(),"alpha"|"beta"|"demo") {
        let base=Path::new(env!("CARGO_MANIFEST_DIR")).parent().ok_or("找不到隔離樣本。")?;
        let mut path=base.join(".cache").join("kb-fixtures").join(sample);
        if !folder {path.push("file.md");}
        return crate::operation(state,move|m|ingest::import(&mut open(folder_of(m)?)?,id,&path,folder)).await;
    }
    let _=(state,id,sample,folder);
    Err("只允許隔離測試樣本。".into())
}

#[cfg(test)]
mod tests;
