#[path="backup/paths.rs"]
mod paths;
#[path="backup/validate.rs"]
mod validate;

use paths::Location;
use rusqlite::{backup::{Backup,StepResult},Connection,OpenFlags};
use std::{fs, os::windows::ffi::OsStrExt, path::Path, time::{Duration,SystemTime,UNIX_EPOCH}};

type Result<T> = std::result::Result<T,String>;
const BACKUP_ID:i32 = 0x4e465843; // NFXC, stored only on published snapshots.

fn sql(err:rusqlite::Error) -> String {
    use rusqlite::ErrorCode::*;
    match err.sqlite_error_code() {
        Some(DiskFull) => "磁碟空間不足，SQLite 未完成寫入。".into(),
        Some(DatabaseBusy|DatabaseLocked) => "聊天資料庫使用中，請稍後重試。".into(),
        Some(DatabaseCorrupt|NotADatabase) => "聊天資料庫或備份已損毀。".into(),
        _ => format!("聊天備份 SQLite 操作失敗：{err}"),
    }
}

fn connect(path:&Path,write:bool) -> Result<Connection> {
    let mode=if write { OpenFlags::SQLITE_OPEN_READ_WRITE } else { OpenFlags::SQLITE_OPEN_READ_ONLY };
    let conn=Connection::open_with_flags(path,mode|OpenFlags::SQLITE_OPEN_NOFOLLOW).map_err(sql)?;
    conn.busy_timeout(Duration::from_secs(3)).map_err(sql)?;
    conn.pragma_update(None,"trusted_schema",false).map_err(sql)?;
    if write { conn.pragma_update(None,"synchronous","FULL").map_err(sql)?; }
    Ok(conn)
}

fn copy(source:&Connection,dest:&mut Connection) -> Result<()> {
    // SQLite holds one destination transaction across all steps. Dropping an
    // incomplete Backup rolls that transaction back, including on SQLITE_FULL.
    let backup=Backup::new(source,dest).map_err(sql)?;
    loop {
        match backup.step(256).map_err(sql)? {
            StepResult::Done => return Ok(()),
            StepResult::More => (),
            _ => return Err("資料庫忙碌，備份或還原已中止。".into()),
        }
    }
}

fn publish(stage:&Path,target:&Path) -> Result<()> {
    #[link(name="kernel32")]
    unsafe extern "system" { fn MoveFileExW(from:*const u16,to:*const u16,flags:u32)->i32; }
    let wide=|p:&Path| p.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<_>>();
    // WRITE_THROUGH, without REPLACE_EXISTING. Both paths share one directory.
    if unsafe {MoveFileExW(wide(stage).as_ptr(),wide(target).as_ptr(),8)}==0 {
        return Err(format!("無法發佈已驗證的聊天備份：{}",std::io::Error::last_os_error()));
    }
    Ok(())
}

fn day(conn:&Connection) -> Result<String> {
    conn.query_row("SELECT strftime('%Y%m%d','now','localtime')",[],|r| r.get(0)).map_err(sql)
}

fn snapshot(loc:&Location,source:&Connection,day:&str,kind:&str) -> Result<String> {
    let last=loc.entries()?.first().and_then(|n| n.split('-').nth(2)?.parse::<u64>().ok()).unwrap_or(0);
    let stamp=u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)
        .map_err(|_| "系統日期無效。")?.as_nanos()).map_err(|_| "系統時間超出可用範圍。")?;
    let name=format!("nexaforge-chats-{:020}-{day}-{kind}.sqlite3",stamp.max(last.checked_add(1).ok_or("備份編號已滿。")?));
    let stage=loc.dir.join(format!("{name}.partial"));
    let target=loc.dir.join(&name);
    let reservation=fs::OpenOptions::new().write(true).create_new(true).open(&stage)
        .map_err(|e| format!("無法建立暫存備份：{e}"))?;
    let save=|| -> Result<()> {
        let _pin=paths::standalone(&stage)?;
        let mut dest=connect(&stage,true)?;
        copy(source,&mut dest)?;
        dest.pragma_update(None,"application_id",BACKUP_ID).map_err(sql)?;
        // Force a self-contained image even when the live database uses WAL.
        dest.pragma_update(None,"journal_mode","DELETE").map_err(sql)?;
        drop(dest);
        validate::check(&connect(&stage,false)?)?;
        reservation.sync_all().map_err(|e| format!("無法將聊天備份寫入磁碟：{e}"))?;
        Ok(())
    };
    let result=save();
    drop(reservation);
    if let Err(e)=result.and_then(|_| publish(&stage,&target)) {
        let _=fs::remove_file(&stage);
        return Err(e);
    }
    Ok(name)
}

fn prune(loc:&Location) -> Result<()> {
    let entries = loc.entries()?;
    let mut expired = Vec::new();
    for (suffix, limit) in [("-daily.sqlite3", 7), ("-before.sqlite3", 3)] {
        let group: Vec<_> = entries.iter().filter(|name| name.ends_with(suffix)).collect();
        let excess = group.len().saturating_sub(limit);
        if excess == 0 { continue; }

        // Entries are newest first. A damaged recent image must never evict
        // an older usable one. An I/O failure aborts planning before deletion.
        let mut kept = 0;
        let mut candidates = Vec::new();
        for name in group {
            if kept < limit {
                let path = loc.dir.join(name);
                let _pin = paths::standalone(&path)?;
                if validate::usable_for_rotation(&connect(&path, false)?)? {
                    kept += 1;
                    continue;
                }
            }
            candidates.push(name);
        }
        expired.extend(candidates.into_iter().rev().take(excess));
    }
    for name in expired {
        let path=loc.dir.join(name);
        let guard=paths::standalone(&path)?;
        drop(guard);
        fs::remove_file(path).map_err(|e| format!("無法輪替舊的聊天備份：{e}"))?;
    }
    Ok(())
}

pub fn list(db:&Path) -> Result<Vec<String>> { Location::open(db)?.entries() }

pub(crate) fn before_upgrade(db:&Path, version:i64) -> Result<()> {
    let loc=Location::open(db)?;
    let source=connect(db,false)?;
    let current:i64=source.pragma_query_value(None,"user_version",|r| r.get(0)).map_err(sql)?;
    if current!=version { return Err("聊天資料庫在備份前已變更。".into()); }
    snapshot(&loc,&source,&day(&source)?,"before")
        .map(|_| ())
        .map_err(|e|format!("升級前聊天備份失敗：{e}"))
}

pub fn daily(db:&Path) -> Result<()> {
    let loc=Location::open(db)?;
    let source=connect(db,false)?;
    let today=day(&source)?;
    for name in loc.entries()?.into_iter().filter(|n| n.ends_with(&format!("-{today}-daily.sqlite3"))) {
        let path=loc.dir.join(name);
        if let Ok(_pin)=paths::standalone(&path) {
            if connect(&path,false).and_then(|conn| validate::check(&conn)).is_ok() { return prune(&loc); }
        }
    }
    snapshot(&loc,&source,&today,"daily")?;
    prune(&loc)
}

pub fn restore(db:&Path,name:&str) -> Result<String> {
    if !paths::owned(name) { return Err("無效的聊天備份檔名。".into()); }
    let loc=Location::open(db)?;
    // Freeze the selected image before pruning or touching the live database.
    // SQLite manages this private temporary database. Large conversations can
    // spill to disk instead of requiring a second database-sized RAM allocation.
    let mut image=Connection::open("").map_err(sql)?;
    image.pragma_update(None,"trusted_schema",false).map_err(sql)?;
    {
        let path=loc.dir.join(name);
        let _pin=paths::standalone(&path)?;
        copy(&connect(&path,false)?,&mut image)?;
    }
    let marker:i32=image.pragma_query_value(None,"application_id",|r| r.get(0)).map_err(sql)?;
    if marker!=BACKUP_ID { return Err("檔案不是 NexaForge 聊天備份。".into()); }
    validate::check(&image)?;
    image.pragma_update(None,"application_id",0).map_err(sql)?;
    let version:i64=image.pragma_query_value(None,"user_version",|r| r.get(0)).map_err(sql)?;
    {
        // The original published backup remains the pre-upgrade image.
        let tx=image.transaction().map_err(sql)?;
        crate::chat::upgrade(&tx,version).map_err(sql)?;
        crate::team::preserve_nodes(db,&tx)?;
        tx.execute("UPDATE messages SET finish='error',error='備份中的生成已中斷，已保留收到的文字。'
            WHERE finish='streaming'",[]).map_err(sql)?;
        tx.commit().map_err(sql)?;
    }
    validate::check(&image)?;

    let mut live=connect(db,true)?;
    let prior=snapshot(&loc,&live,&day(&live)?,"before")?;
    prune(&loc)?;
    copy(&image,&mut live).map_err(|err| format!("{err} 還原前備份：{prior}"))?;
    Ok(prior)
}

#[cfg(test)]
#[path="backup/tests.rs"]
mod tests;
