use super::*;
use rusqlite::{Connection,OpenFlags,OptionalExtension,Transaction,TransactionBehavior,params};
use std::{path::Path,time::Duration};

const MAX_TEAMS:i64=64;
const MAX_DEPTH:usize=8;
fn err(e:rusqlite::Error)->String{format!("無法存取本機團隊紀錄：{e}")}

pub(super) fn open(folder:&Path)->Result<Connection>{
    let conn=Connection::open_with_flags(folder.join("team.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_WRITE|OpenFlags::SQLITE_OPEN_CREATE|OpenFlags::SQLITE_OPEN_NOFOLLOW).map_err(err)?;
    conn.busy_timeout(Duration::from_secs(5)).map_err(err)?;
    conn.pragma_update(None,"foreign_keys",true).map_err(err)?;
    conn.execute_batch("CREATE TABLE IF NOT EXISTS teams (id INTEGER PRIMARY KEY, record TEXT NOT NULL);").map_err(err)?;
    Ok(conn)
}
fn decode(raw:String)->Result<Record>{serde_json::from_str(&raw).map_err(|_|"團隊紀錄損毀，保留原始資料。".into())}
pub(super) fn load(conn:&Connection,id:i64)->Result<Record>{
    let raw=conn.query_row("SELECT record FROM teams WHERE id=?1",[id],|r|r.get(0)).optional().map_err(err)?
        .ok_or("找不到團隊。")?;
    decode(raw)
}
pub(super) fn list(conn:&Connection)->Result<Vec<Record>>{
    let mut stmt=conn.prepare("SELECT record FROM teams ORDER BY id DESC").map_err(err)?;
    let rows=stmt.query_map([],|r|r.get(0)).map_err(err)?;
    rows.map(|r|decode(r.map_err(err)?)).collect()
}
pub(super) fn save(conn:&Connection,r:&Record)->Result<()>{
    let body=serde_json::to_string(r).map_err(|_|"無法封存團隊狀態。")?;
    conn.execute("INSERT INTO teams(id,record) VALUES (?1,?2) ON CONFLICT(id) DO UPDATE SET record=excluded.record",
        params![r.team.id,body]).map_err(err)?;
    Ok(())
}
pub(super) fn recover(conn:&Connection,queue:&[Active])->Result<()> {
    for mut r in list(conn)? {
        if queue.iter().any(|job|job.id==r.team.id) || (r.team.status!="running" && !r.planning
            && r.team.steps.iter().all(|s|s.status!="running")) {continue;}
        if r.planning {
            r.planning=false;if r.team.status=="running"{r.team.status="plan".into();}
            r.team.message="規劃時程式曾關閉，請核對目前的備用計畫。".into();
        } else {
            for step in r.team.steps.iter_mut().filter(|s|s.status=="running"){
                step.error="上次關閉時工作尚未完成。".into();step.archive();step.status="waiting".into();
            }
            if r.team.status=="running"{r.team.status="paused".into();}
            r.team.message="上次工作已中斷，可接續未完成的步驟。".into();
        }
        save(conn,&r)?;
    }
    Ok(())
}

fn attached(conn:&Connection,folder:&Path)->Result<()>{
    let path=folder.join("chats.sqlite3");
    let _pin=crate::store::disk::existing(&path,1|2)?.ok_or("找不到聊天資料庫，請重新開啟程式。")?;
    conn.execute("ATTACH DATABASE ?1 AS chats",[path.to_str().ok_or("聊天資料庫路徑無效。")?]).map_err(err)?;
    let version:i64=conn.query_row("PRAGMA chats.user_version",[],|r|r.get(0)).map_err(err)?;
    if version!=crate::chat::SCHEMA_VERSION {return Err(crate::chat::UPGRADE_REQUIRED.into());}
    // Multi-database commits need a real rollback journal on both files.
    for query in ["PRAGMA main.journal_mode","PRAGMA chats.journal_mode"] {
        let mode:String=conn.query_row(query,[],|r|r.get(0)).map_err(err)?;
        if !matches!(mode.as_str(),"delete"|"truncate"|"persist"){
            return Err("聊天與團隊資料庫須使用磁碟交易日誌。".into());
        }
    }
    Ok(())
}
fn depth(tx:&Transaction,mut parent:Option<i64>)->Result<usize>{
    let mut seen=BTreeSet::new();
    while let Some(id)=parent {
        if !seen.insert(id)||seen.len()>=MAX_DEPTH{return Err("專案階層超過團隊可用深度。".into());}
        parent=tx.query_row("SELECT parent FROM chats.nodes WHERE id=?1",[id],|r|r.get(0))
            .optional().map_err(err)?.ok_or("找不到指定的上層專案或聊天。")?;
    }
    Ok(seen.len())
}
fn node(tx:&Transaction,parent:Option<i64>,title:&str,model:Option<&str>)->Result<i64>{
    tx.execute("INSERT INTO chats.nodes(parent,kind,title,model,prompt,thinking) VALUES(?1,'chat',?2,?3,NULL,0)",
        params![parent,title,model]).map_err(err)?;
    Ok(tx.last_insert_rowid())
}

pub(super) fn create(folder:&Path,parent:Option<i64>,mut r:Record)->Result<Record>{
    let mut conn=open(folder)?;
    attached(&conn,folder)?;
    let tx=conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(err)?;
    if tx.query_row("SELECT count(*) FROM teams",[],|r|r.get::<_,i64>(0)).map_err(err)? >=MAX_TEAMS{
        return Err("團隊已達 64 組上限。".into());
    }
    if depth(&tx,parent)?+2>MAX_DEPTH{return Err("上層階層過深，請選擇較上層的專案。".into());}
    r.team.id=node(&tx,parent,&r.team.title,Some(&r.team.model))?;
    for step in &mut r.team.steps {
        step.id=node(&tx,Some(r.team.id),&step.title,text_kind(&step.kind).then_some(step.model.as_str()))?;
    }
    save(&tx,&r)?;
    tx.commit().map_err(err)?;
    Ok(r)
}

pub(super) fn add(folder:&Path,r:&mut Record,step:Step)->Result<()> {
    r.team.steps.push(step);
    publish_plan(folder,r)
}
pub(super) fn publish_plan(folder:&Path,r:&mut Record)->Result<()> {
    let mut conn=open(folder)?;
    attached(&conn,folder)?;
    let tx=conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(err)?;
    if depth(&tx,Some(r.team.id))?+1>MAX_DEPTH{return Err("團隊階層過深。".into());}
    for step in r.team.steps.iter_mut().filter(|s|s.id==0){
        step.id=node(&tx,Some(r.team.id),&step.title,text_kind(&step.kind).then_some(step.model.as_str()))?;
    }
    save(&tx,r)?;
    tx.commit().map_err(err)?;
    Ok(())
}
