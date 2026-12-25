use super::{sql, Result};
use rusqlite::Connection;

// Compare tokens, preserving quoted literals and identifiers. The table
// definitions below describe v2. Only known column additions vary by version.
const OBJECTS: [(&str,&str);7] = [
    ("active_generation","CREATE UNIQUE INDEX active_generation ON messages(node) WHERE finish='streaming'"),
    ("message_history","CREATE INDEX message_history ON messages(node,id)"),
    ("messages","CREATE TABLE messages (id INTEGER PRIMARY KEY AUTOINCREMENT,
        node INTEGER NOT NULL REFERENCES nodes(id) ON DELETE CASCADE,
        role TEXT NOT NULL CHECK(role IN ('user','assistant')), content TEXT NOT NULL,
        finish TEXT NOT NULL CHECK(finish IN ('streaming','stop','length','cancelled','error')),
        error TEXT, reasoning TEXT NOT NULL DEFAULT '')"),
    ("nodes","CREATE TABLE nodes (id INTEGER PRIMARY KEY AUTOINCREMENT,parent INTEGER REFERENCES nodes(id),
        kind TEXT NOT NULL CHECK(kind IN ('project','chat')),title TEXT NOT NULL,model TEXT,prompt TEXT,
        thinking INTEGER NOT NULL DEFAULT 0 CHECK(thinking IN (0,1)))"),
    ("nodes_parent","CREATE INDEX nodes_parent ON nodes(parent)"),
    ("preferences","CREATE TABLE preferences(id INTEGER PRIMARY KEY CHECK(id=1),data TEXT NOT NULL)"),
    ("sqlite_sequence","CREATE TABLE sqlite_sequence(name,seq)"),
];

enum Failure {
    Invalid(String),
    Unavailable(String),
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self { Self::Invalid(message.into()) }
}

impl From<rusqlite::Error> for Failure {
    fn from(err: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode::{DatabaseCorrupt, NotADatabase};
        match err.sqlite_error_code() {
            Some(DatabaseCorrupt | NotADatabase) => Self::Invalid(sql(err)),
            _ => Self::Unavailable(sql(err)),
        }
    }
}

pub(super) fn usable_for_rotation(conn: &Connection) -> Result<bool> {
    match inspect(conn) {
        Ok(()) => Ok(true),
        Err(Failure::Invalid(_)) => Ok(false),
        Err(Failure::Unavailable(message)) => Err(message),
    }
}

pub(super) fn check(conn: &Connection) -> Result<()> {
    inspect(conn).map_err(|err| match err {
        Failure::Invalid(message) | Failure::Unavailable(message) => message,
    })
}

fn inspect(conn: &Connection) -> std::result::Result<(), Failure> {
    use std::sync::OnceLock;
    static TOKENS: OnceLock<regex::Regex> = OnceLock::new();
    let tokens = TOKENS.get_or_init(|| regex::Regex::new(r"'(?:[^']|'')*'|[a-zA-Z_0-9]+|[^\s]").unwrap());
    let version: i64 = conn.pragma_query_value(None,"user_version",|r| r.get(0))?;
    if !matches!(version,1..=3) { return Err(Failure::Unavailable("聊天資料庫版本不相容，請先完成聊天資料庫升級。".into())); }
    let has_preferences:bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='preferences')",[],|r|r.get(0))?;
    let mut stmt = conn.prepare("SELECT name,sql FROM sqlite_schema ORDER BY name")?;
    let mut rows = stmt.query([])?;
    for (name,ddl) in OBJECTS {
        if name=="preferences" && !has_preferences { continue; }
        let row = rows.next()?.ok_or("聊天資料庫缺少必要結構。")?;
        let actual: String = row.get(1)?;
        let expected = match (version,name) {
            (1,"messages") => ddl.replace(", reasoning TEXT NOT NULL DEFAULT ''",""),
            (1,"nodes") => ddl.replace(",\n        thinking INTEGER NOT NULL DEFAULT 0 CHECK(thinking IN (0,1))",""),
            (3,"messages") => format!("{}, sources TEXT NOT NULL DEFAULT '[]')",ddl.strip_suffix(')').unwrap()),
            _ => ddl.to_owned(),
        };
        if row.get::<_,String>(0)? != name
            || !tokens.find_iter(&actual).map(|m| m.as_str()).eq(tokens.find_iter(&expected).map(|m| m.as_str())) {
            return Err("聊天資料庫的資料表、索引或限制不符。".into());
        }
    }
    if rows.next()?.is_some() { return Err("聊天資料庫含有不支援的結構。".into()); }
    let integrity: String = conn.query_row("PRAGMA integrity_check",[],|r| r.get(0))?;
    if integrity != "ok" { return Err("SQLite 完整性檢查失敗。".into()); }
    if conn.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err("聊天資料庫含失效的關聯。".into());
    }
    let reasoning=if version==1 {"'' AS reasoning,"} else {""};
    let bad: bool = conn.query_row(&format!("
        WITH RECURSIVE tree(id) AS (
          SELECT id FROM nodes WHERE parent IS NULL
          UNION ALL SELECT n.id FROM nodes n JOIN tree ON n.parent=tree.id
        ), history AS (
          SELECT *, {reasoning} row_number() OVER w AS pos, count(*) OVER (PARTITION BY node) AS total
          FROM messages WINDOW w AS (PARTITION BY node ORDER BY id)
        )
        SELECT (SELECT count(*) FROM tree) != (SELECT count(*) FROM nodes)
          OR EXISTS(SELECT 1 FROM nodes WHERE id<=0 OR typeof(title)!='text' OR trim(title)=''
              OR typeof(model) NOT IN ('text','null') OR typeof(prompt) NOT IN ('text','null'))
          OR EXISTS(SELECT 1 FROM history h JOIN nodes n ON h.node=n.id
              WHERE n.kind!='chat' OR h.id<=0 OR typeof(content)!='text' OR typeof(reasoning)!='text'
              OR typeof(error) NOT IN ('null','text') OR total%2!=0
              OR (role='user')!=(pos%2=1) OR (role='user' AND (finish!='stop' OR reasoning!=''))
              OR (finish!='error' AND error IS NOT NULL) OR (finish='streaming' AND pos!=total))
          OR EXISTS(SELECT 1 FROM sqlite_sequence WHERE name NOT IN ('nodes','messages')
              OR typeof(seq)!='integer' OR seq<0)
          OR EXISTS(SELECT 1 FROM sqlite_sequence GROUP BY name HAVING count(*)>1)
          OR coalesce((SELECT seq FROM sqlite_sequence WHERE name='nodes'),0)<coalesce((SELECT max(id) FROM nodes),0)
          OR coalesce((SELECT seq FROM sqlite_sequence WHERE name='messages'),0)<coalesce((SELECT max(id) FROM messages),0)
        "),[],|r| r.get(0))?;
    if bad { return Err("聊天資料庫內的節點階層或訊息狀態無效。".into()); }
    if has_preferences {
        let mut prefs=conn.prepare("SELECT data FROM preferences")?;
        let values=prefs.query_map([],|r| r.get::<_,String>(0))?;
        for data in values {
            serde_json::from_str::<crate::conversations::Preferences>(&data?)
                .map_err(|_| "聊天資料庫的對話偏好格式無效。")?;
        }
    }
    // SQLite accepts malformed byte sequences in TEXT. Rust consumers require UTF-8.
    let messages=if version==1 {"SELECT content, '', error FROM messages"} else {"SELECT content, reasoning, error FROM messages"};
    for query in ["SELECT title, model, prompt FROM nodes",messages] {
        let mut stmt = conn.prepare(query)?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            for i in 0..3 {
                let v = row.get_ref(i)?;
                if v != rusqlite::types::ValueRef::Null && v.as_str().is_err() {
                    return Err("聊天資料庫含有無效文字。".into());
                }
            }
        }
    }
    if version==3 {
        let mut stmt=conn.prepare("SELECT role,sources FROM messages")?;
        let mut rows=stmt.query([])?;
        while let Some(row)=rows.next()? {
            let sources=row.get_ref(1)?.as_str().map_err(|_| "聊天資料庫的來源引用格式無效。")?;
            let parsed=crate::chat::source_records(sources)?;
            if row.get::<_,String>(0)?=="user" && !parsed.is_empty() {
                return Err("使用者訊息不可含有來源引用。".into());
            }
        }
    }
    Ok(())
}
