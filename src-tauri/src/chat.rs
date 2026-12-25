use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{path::Path, time::Duration};
use crate::knowledge::Source;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: i64,
    pub parent: Option<i64>,
    pub kind: String,
    pub title: String,
    pub model: Option<String>,
    pub prompt: Option<String>,
    #[serde(default)]
    pub thinking: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: i64,
    pub role: String,
    pub content: String,
    pub reasoning: String,
    pub finish: String,
    pub error: Option<String>,
    pub sources: Vec<Source>,
}

struct Failure(String);
impl From<&str> for Failure {
    fn from(message: &str) -> Self { Self(message.to_owned()) }
}
impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode::*;
        let message = match error.sqlite_error_code() {
            Some(DatabaseBusy | DatabaseLocked) => "聊天資料庫忙碌，請稍後重試。",
            Some(DiskFull) => "儲存空間不足，無法寫入聊天資料。",
            Some(ReadOnly | PermissionDenied) => "沒有權限存取聊天資料庫。",
            Some(CannotOpen | SystemIoFailure) => "無法存取聊天資料庫，請確認磁碟已連接。",
            Some(DatabaseCorrupt | NotADatabase) => "聊天資料庫格式有誤或已損毀。",
            _ => "無法完成聊天資料庫操作。",
        };
        Self(message.into())
    }
}

type Work<T> = Result<T, Failure>;
pub(crate) const UPGRADE_REQUIRED: &str = "聊天資料庫尚未升級，請關閉並重新開啟 NexaForge 後重試。";
pub(crate) const SCHEMA_VERSION: i64 = 3;

fn open(db: &Path, create: bool) -> Work<Connection> {
    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE;
    if create { flags |= OpenFlags::SQLITE_OPEN_CREATE; }
    let conn = Connection::open_with_flags(db, flags)?;
    conn.busy_timeout(Duration::from_secs(3))?;
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.pragma_update(None, "synchronous", "FULL")?;
    Ok(conn)
}

fn run<T>(db: &Path, write: bool, work: impl FnOnce(&Transaction) -> Work<T>) -> Result<T, String> {
    let result = || -> Work<T> {
        let mut conn = open(db, false)?;
        let mode = if write { TransactionBehavior::Immediate } else { TransactionBehavior::Deferred };
        let tx = conn.transaction_with_behavior(mode)?;
        if tx.pragma_query_value(None,"user_version",|r| r.get::<_,i64>(0))? != SCHEMA_VERSION {
            return Err(UPGRADE_REQUIRED.into());
        }
        let value = work(&tx)?;
        tx.commit()?;
        Ok(value)
    };
    result().map_err(|err| err.0)
}

const SCHEMA_V1: &str = "
CREATE TABLE nodes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    parent INTEGER REFERENCES nodes(id),
    kind TEXT NOT NULL CHECK(kind IN ('project','chat')),
    title TEXT NOT NULL,
    model TEXT,
    prompt TEXT
);
CREATE INDEX nodes_parent ON nodes(parent);
CREATE TABLE messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    node INTEGER NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK(role IN ('user','assistant')),
    content TEXT NOT NULL,
    finish TEXT NOT NULL CHECK(finish IN ('streaming','stop','length','cancelled','error')),
    error TEXT
);
CREATE INDEX message_history ON messages(node,id);
CREATE UNIQUE INDEX active_generation ON messages(node) WHERE finish='streaming';
PRAGMA user_version=1;";

pub(crate) const SCHEMA_TO_V2: &str = "ALTER TABLE nodes ADD COLUMN thinking INTEGER NOT NULL DEFAULT 0 CHECK(thinking IN (0,1));
    ALTER TABLE messages ADD COLUMN reasoning TEXT NOT NULL DEFAULT '';
    PRAGMA user_version=2;";
const SCHEMA_TO_V3: &str = "ALTER TABLE messages ADD COLUMN sources TEXT NOT NULL DEFAULT '[]';
    PRAGMA user_version=3;";

// The caller owns the transaction and has preserved the previous schema.
pub(crate) fn upgrade(conn: &Connection, version: i64) -> rusqlite::Result<()> {
    if version < 2 { conn.execute_batch(SCHEMA_TO_V2)?; }
    if version < SCHEMA_VERSION { conn.execute_batch(SCHEMA_TO_V3)?; }
    Ok(())
}

pub(crate) fn source_records(value: &str) -> Result<Vec<Source>, &'static str> {
    const INVALID: &str = "聊天資料庫的來源引用格式無效。";
    if value.len() > 32768 { return Err(INVALID); }
    let sources: Vec<Source> = serde_json::from_str(value).map_err(|_| INVALID)?;
    if sources.len() > 3 || sources.iter().any(|s| {
        s.line == 0 || s.text.trim().is_empty() || s.text.chars().count() > 800 ||
        s.path.len() > 2048 || s.path.split(['/', '\\']).any(|p| {
            p.is_empty() || matches!(p, "." | "..") || p.contains(':') || p.chars().any(char::is_control)
        })
    }) || sources.iter().map(|s| s.text.chars().count()).sum::<usize>() > 1600 {
        return Err(INVALID);
    }
    Ok(sources)
}

/// Call once during application startup, before accepting generation requests.
pub fn init(db: &Path) -> Result<(), String> {
    if let Some(parent) = db.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|_| "無法開啟聊天資料夾，請確認磁碟與權限。")?;
    }
    let migrate = || -> Work<()> {
        let mut conn = open(db, true)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version = tx.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))?;
        match version {
            0 => tx.execute_batch(SCHEMA_V1)?,
            1 | 2 => crate::backup::before_upgrade(db, version).map_err(Failure)?,
            SCHEMA_VERSION => (),
            _ => return Err("聊天資料庫版本不相容。".into()),
        }
        upgrade(&tx, version)?;
        tx.execute("UPDATE messages SET finish='error', error='上次生成中斷，已保留收到的文字。'
                    WHERE finish='streaming'", [])?;
        tx.commit()?;
        Ok(())
    };
    migrate().map_err(|err| err.0)
}

pub fn nodes(db: &Path) -> Result<Vec<Node>, String> {
    run(db, false, |tx| {
        let mut stmt = tx.prepare("SELECT id,parent,kind,title,model,prompt,thinking FROM nodes ORDER BY id")?;
        let rows = stmt.query_map([], |r| Ok(Node {
            id:r.get(0)?, parent:r.get(1)?, kind:r.get(2)?, title:r.get(3)?, model:r.get(4)?, prompt:r.get(5)?, thinking:r.get(6)?,
        }))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}

fn kind(tx: &Transaction, id: i64) -> Work<String> {
    tx.query_row("SELECT kind FROM nodes WHERE id=?1", [id], |r| r.get(0))
        .optional()?.ok_or_else(|| "找不到指定的專案或聊天。".into())
}

pub fn put(db: &Path, node: Node) -> Result<i64, String> {
    if node.title.trim().is_empty() { return Err("請輸入專案或聊天名稱。".into()); }
    if !matches!(node.kind.as_str(), "chat" | "project") { return Err("節點類型無效。".into()); }
    run(db, true, |tx| {
        if node.id != 0 && kind(tx, node.id)? == "chat" && node.kind == "project"
            && tx.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE node=?1)",[node.id],|r| r.get::<_,bool>(0))? {
            return Err("已有訊息的聊天無法變更為專案。".into());
        }
        if let Some(parent) = node.parent {
            kind(tx, parent)?;
            if node.id != 0 && tx.query_row(
                "WITH RECURSIVE ancestors(id) AS (
                    SELECT ?1 UNION SELECT n.parent FROM nodes n JOIN ancestors a ON n.id=a.id
                    WHERE n.parent IS NOT NULL)
                 SELECT EXISTS(SELECT 1 FROM ancestors WHERE id=?2)",
                params![parent,node.id], |r| r.get::<_,bool>(0))? {
                return Err("無法移到自己或自己的子項目下。".into());
            }
        }
        if node.id == 0 {
            tx.execute("INSERT INTO nodes(parent,kind,title,model,prompt,thinking) VALUES (?1,?2,?3,?4,?5,?6)",
                params![node.parent,node.kind,node.title,node.model,node.prompt,node.thinking])?;
            Ok(tx.last_insert_rowid())
        } else {
            tx.execute("UPDATE nodes SET parent=?1,title=?2,model=?3,prompt=?4,kind=?6,thinking=?7 WHERE id=?5",
                params![node.parent,node.title,node.model,node.prompt,node.id,node.kind,node.thinking])?;
            Ok(node.id)
        }
    })
}

fn generating(tx: &Transaction, id: i64) -> Work<bool> {
    Ok(tx.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE node=?1 AND finish='streaming')",
        [id], |r| r.get(0))?)
}

pub fn remove(db: &Path, id: i64) -> Result<(), String> {
    run(db, true, |tx| {
        kind(tx,id)?;
        if generating(tx,id)? { return Err("請先停止生成，再刪除聊天。".into()); }
        tx.execute("UPDATE nodes SET parent=(SELECT parent FROM nodes WHERE id=?1) WHERE parent=?1", [id])?;
        tx.execute("DELETE FROM nodes WHERE id=?1", [id])?;
        Ok(())
    })
}

pub fn search(db: &Path, query: &str) -> Result<Vec<i64>, String> {
    run(db,false,|tx| {
        let mut stmt = tx.prepare("SELECT n.id FROM nodes n WHERE instr(lower(n.title),lower(?1))>0
            OR EXISTS(SELECT 1 FROM messages m WHERE m.node=n.id AND instr(lower(m.content),lower(?1))>0)
            ORDER BY n.id")?;
        let rows = stmt.query_map([query], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}

fn require_chat(tx: &Transaction, id: i64) -> Work<()> {
    if kind(tx,id)? != "chat" { return Err("請選擇聊天。".into()); }
    Ok(())
}

pub fn messages(db: &Path, id: i64) -> Result<Vec<Message>, String> {
    run(db,false,|tx| {
        require_chat(tx,id)?;
        let mut stmt = tx.prepare("SELECT id,role,content,finish,error,reasoning,sources FROM messages WHERE node=?1 ORDER BY id")?;
        let mut rows = stmt.query([id])?;
        let mut messages = Vec::new();
        while let Some(r) = rows.next()? {
            let role: String = r.get(1)?;
            let sources = if role == "assistant" { source_records(&r.get::<_, String>(6)?)? } else { Vec::new() };
            messages.push(Message {
                id:r.get(0)?, role, content:r.get(2)?, finish:r.get(3)?, error:r.get(4)?, reasoning:r.get(5)?, sources,
            });
        }
        Ok(messages)
    })
}

pub fn fork(db: &Path, id: i64, message_id: i64) -> Result<i64, String> {
    run(db, true, |tx| {
        require_chat(tx, id)?;
        if generating(tx, id)? {
            return Err("請先停止生成，再建立對話分支。".into());
        }
        let can_fork = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE node=?1 AND id=?2 AND role='user')",
            params![id, message_id],
            |row| row.get::<_, bool>(0),
        )?;
        if !can_fork {
            return Err("請選擇此聊天中已送出的使用者訊息。".into());
        }

        // The branch is a sibling, so it keeps the source's inherited settings.
        tx.execute(
            "INSERT INTO nodes(parent,kind,title,model,prompt,thinking)
             SELECT parent,kind,title || ?1,model,prompt,thinking FROM nodes WHERE id=?2",
            params!["（分支）", id],
        )?;
        let branch = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO messages(node,role,content,reasoning,finish,error,sources)
             SELECT ?1,role,content,reasoning,finish,error,sources FROM messages
             WHERE node=?2 AND id<?3 ORDER BY id",
            params![branch, id, message_id],
        )?;
        Ok(branch)
    })
}

pub fn begin(db: &Path, id: i64, question: Option<&str>) -> Result<i64, String> {
    begin_with_sources(db, id, question, &[])
}

pub fn begin_with_sources(db: &Path, id: i64, question: Option<&str>, sources: &[Source]) -> Result<i64, String> {
    let sources = serde_json::to_string(sources).map_err(|_| "無法保存來源引用。")?;
    source_records(&sources)?;
    run(db,true,|tx| {
        require_chat(tx,id)?;
        if generating(tx,id)? { return Err("這個聊天仍在生成中。".into()); }
        if let Some(text) = question {
            if text.trim().is_empty() { return Err("請輸入訊息。".into()); }
            tx.execute("INSERT INTO messages(node,role,content,finish) VALUES (?1,'user',?2,'stop')",params![id,text])?;
            tx.execute("INSERT INTO messages(node,role,content,finish,sources) VALUES (?1,'assistant','','streaming',?2)",params![id,sources])?;
            Ok(tx.last_insert_rowid())
        } else {
            let updated = tx.query_row("UPDATE messages SET finish='streaming',error=NULL
                WHERE id=(SELECT max(id) FROM messages WHERE node=?1) AND role='assistant' AND finish='length'
                RETURNING id", [id], |r| r.get(0)).optional()?;
            updated.ok_or_else(|| "只有最後一則達到長度上限的回覆可以繼續。".into())
        }
    })
}

pub fn append(db: &Path, message_id: i64, delta: &str) -> Result<(), String> {
    append_delta(db, message_id, delta, "UPDATE messages SET content=content || ?1
        WHERE id=?2 AND role='assistant' AND finish='streaming'")
}

pub fn append_reasoning(db: &Path, message_id: i64, delta: &str) -> Result<(), String> {
    append_delta(db, message_id, delta, "UPDATE messages SET reasoning=reasoning || ?1
        WHERE id=?2 AND role='assistant' AND finish='streaming'")
}

fn append_delta(db: &Path, message_id: i64, delta: &str, sql: &'static str) -> Result<(), String> {
    run(db,true,|tx| {
        if tx.execute(sql,params![delta,message_id])? == 0 {
            return Err("回覆已停止或不存在。".into());
        }
        Ok(())
    })
}

pub fn finish(db: &Path, message_id: i64, reason: &str, error: Option<&str>) -> Result<(), String> {
    if !matches!(reason,"stop"|"length"|"cancelled"|"error") {
        return Err("無效的生成結束原因。".into());
    }
    run(db,true,|tx| {
        let detail = if reason == "error" { error } else { None };
        if tx.execute("UPDATE messages SET finish=?1,error=?2 WHERE id=?3 AND role='assistant' AND finish='streaming'",
            params![reason,detail,message_id])? == 0 {
            return Err("回覆已停止或不存在。".into());
        }
        Ok(())
    })
}

#[cfg(test)]
#[path="chat/tests.rs"]
mod tests;
