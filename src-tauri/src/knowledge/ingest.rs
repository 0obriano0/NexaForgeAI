use super::{index, require_base, sql, Report, Result};
use crate::{documents, workspace::{safe_name, Workspace}};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use sha2::{Digest,Sha256};
use std::{collections::{HashMap, HashSet}, fs, os::windows::fs::MetadataExt, path::{Path,PathBuf}};

const MAX_FILES: usize = 256;
const MAX_ENTRIES: usize = 2048;
const MAX_DEPTH: usize = 16;
const MAX_BYTES: usize = 64 * 1024 * 1024;
const MAX_TEXT_CHARS: usize = 120_000;
const MAX_GRANTS: usize = 64;

struct Grant {id:i64, root:PathBuf, identity:String, file:String}

fn supports(name: &str) -> bool {
    let ext=Path::new(name).extension().and_then(|x| x.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(),"pdf"|"docx"|"txt"|"md"|"markdown"|"csv"|"tsv"|"log"
        |"rs"|"py"|"js"|"mjs"|"cjs"|"ts"|"jsx"|"tsx"|"vue"|"c"|"h"|"cc"|"cpp"|"hpp"|"cs"|"java"|"kt"
        |"go"|"swift"|"rb"|"php"|"lua"|"sql"|"ps1"|"psm1"|"sh"|"bat"|"cmd"
        |"json"|"jsonl"|"toml"|"ini"|"yaml"|"yml"|"xml"|"html"|"css")
}

fn single_file(name: &str) -> bool {
    safe_name(name) && supports(name)
}

fn warn(report: &mut Report, msg: String) {
    if report.warnings.len() < 32 {report.warnings.push(msg);}
    else if report.warnings.len() == 32 {report.warnings.push("尚有其他未列出的匯入警告。".into());}
}

pub(super) fn import(conn:&mut Connection, id:i64, path:&Path, folder:bool) -> Result<Report> {
    let (root,file) = if folder {(path,String::new())} else {
        let file=path.file_name().and_then(|x|x.to_str()).filter(|x| single_file(x))
            .ok_or("請選擇支援的本機文書檔案。")?;
        (path.parent().ok_or("找不到檔案的上層目錄。")?,file.to_owned())
    };
    let ws=Workspace::open(root)?;
    let identity=ws.identity()?;
    let root_str=root.to_str().ok_or("無法保存來源路徑。")?;
    let tx=conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    require_base(&tx,id)?;
    let prior=tx.query_row("SELECT id,identity FROM grants WHERE base=?1 AND root=?2 AND file=?3",
        params![id,root_str,file],|r| Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).optional().map_err(sql)?;
    let grant=if let Some((grant_id, prior_identity))=prior {
        if prior_identity!=identity {return Err("來源根目錄已被替換，已保留既有索引。".into());}
        grant_id
    } else {
        let count:i64=tx.query_row("SELECT count(*) FROM grants WHERE base=?1",[id],|row|row.get(0)).map_err(sql)?;
        if count>=MAX_GRANTS as i64 {return Err("此知識庫已達 64 個授權來源上限。".into());}
        tx.execute("INSERT INTO grants(base,root,identity,file) VALUES (?1,?2,?3,?4)",params![id,root_str,identity,file]).map_err(sql)?;
        tx.last_insert_rowid()
    };
    let mut report=Report::default();
    scan(&tx,grant,&ws,&file,true,&mut report)?;
    tx.commit().map_err(sql)?;
    Ok(report)
}

pub(super) fn refresh(conn:&mut Connection,id:i64)->Result<Report> {
    let tx=conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(sql)?;
    require_base(&tx,id)?;
    let grants={
        let mut stmt=tx.prepare("SELECT id,root,identity,file FROM grants WHERE base=?1 ORDER BY id").map_err(sql)?;
        let rows=stmt.query_map([id],|r|Ok(Grant {id:r.get(0)?, root:PathBuf::from(r.get::<_,String>(1)?),
            identity:r.get(2)?,file:r.get(3)?})).map_err(sql)?;
        rows.collect::<rusqlite::Result<Vec<_>>>().map_err(sql)?
    };
    let mut report=Report::default();
    let mut limit=MAX_BYTES;
    for g in grants {
        let name=g.root.file_name().and_then(|s|s.to_str()).unwrap_or("來源");
        let Ok(ws)=Workspace::open(&g.root) else {
            warn(&mut report,format!("{name}：來源無法開啟，保留原索引。"));
            continue;
        };
        if ws.identity().ok().as_deref()!=Some(g.identity.as_str()) {
            warn(&mut report,format!("{name}：來源根目錄身分已變更，保留原索引。"));
            continue;
        }
        scan_with_budget(&tx,g.id,&ws,&g.file,false,&mut report,&mut limit)?;
    }
    tx.commit().map_err(sql)?;
    Ok(report)
}

#[derive(Default)]
struct Listing {files:Vec<String>, partial:bool, limited:bool, entries:usize}

fn walk(ws:&Workspace, rel:&str, depth:usize, listing:&mut Listing) -> Result<()> {
    let root=ws.root().join(rel);
    let _pin=Workspace::open(&root)?;
    let entries=fs::read_dir(&root).map_err(|_|"無法列出來源目錄。")?;
    for entry in entries {
        if listing.entries>=MAX_ENTRIES || listing.files.len()>=MAX_FILES {
            listing.limited=true; break;
        }
        listing.entries+=1;
        let Ok(entry)=entry else {listing.partial=true;continue};
        let Some(name)=entry.file_name().to_str().filter(|n|safe_name(n)).map(str::to_owned) else {continue};
        let path=if rel.is_empty(){name.clone()} else {format!("{rel}/{name}")};
        if path.len()>2048 {listing.limited=true;continue;}
        let Ok(m)=fs::symlink_metadata(entry.path()) else {listing.partial=true;continue};
        if m.file_attributes() & 0x400!=0 {
            listing.partial=true;
            continue;
        }
        if m.is_dir() {
            if depth>=MAX_DEPTH {
                listing.limited=true;
            } else if walk(ws,&path,depth+1,listing).is_err() {
                listing.partial=true;
            }
        } else if supports(&name) {
            // Even a now-invalid file remains "seen", so its old index is retained.
            listing.files.push(path);
        }
    }
    Ok(())
}

fn scan(tx:&Transaction,grant:i64,ws:&Workspace,file:&str,importing:bool,report:&mut Report)->Result<()> {
    let mut budget=MAX_BYTES;
    scan_with_budget(tx,grant,ws,file,importing,report,&mut budget)
}

fn scan_with_budget(tx:&Transaction,grant:i64,ws:&Workspace,file:&str,importing:bool,report:&mut Report,budget:&mut usize)->Result<()> {
    let mut listing=Listing::default();
    if file.is_empty() {
        if walk(ws,"",0,&mut listing).is_err() {listing.partial=true;}
    } else {
        if !single_file(file) {
            warn(report,"單檔來源路徑無效，保留原索引。".into());
            return Ok(());
        }
        match ws.probe_file(file) {
            Ok(true) => listing.files.push(file.into()),
            Ok(false) if !importing => (),
            _ => { listing.partial=true; }
        }
    }
    if listing.partial {warn(report,"來源未能完整列出，將逐筆確認缺漏檔案並保留無法確認的索引。".into());}
    if listing.limited {warn(report,"來源超過掃描上限，已保留未掃描檔案的索引。".into());}
    listing.files.sort_unstable();
    let mut stmt=tx.prepare("SELECT id,rel,sha256 FROM documents WHERE grant_id=?1").map_err(sql)?;
    let old=stmt.query_map([grant],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,Vec<u8>>(2)?))).map_err(sql)?
        .collect::<rusqlite::Result<Vec<_>>>().map_err(sql)?;
    drop(stmt);
    let old:HashMap<_,_>=old.into_iter().map(|(id,name,hash)|(name.to_uppercase(),(id,name,hash))).collect();
    let mut seen=HashSet::new();
    for rel in listing.files {
        let key=rel.to_uppercase();
        if !seen.insert(key.clone()) {
            warn(report,format!("{rel}：來源含同名檔案，跳過重複項目。"));
            continue;
        }
        let limit=documents::MAX_FILE_BYTES.min(*budget);
        let bytes=match ws.read_bytes(&rel,limit) {
            Ok(bytes)=>bytes,
            Err(error)=>{
                warn(report,format!("{rel}：{error} 已保留原索引。"));
                continue;
            }
        };
        *budget-=bytes.len();
        let digest=Sha256::digest(&bytes);
        let prior=old.get(&key);
        if prior.is_some_and(|(_,_,hash)| hash.as_slice()==digest.as_slice()) {
            report.unchanged+=1;
            continue;
        }
        let text=match documents::extract(&rel,&bytes) {
            Ok(text)=>text,
            Err(error)=>{
                warn(report,format!("{rel}：{error} 已保留原索引。"));
                continue;
            }
        };
        if text.chars().take(MAX_TEXT_CHARS+1).count()>MAX_TEXT_CHARS
            || text.lines().any(|line| line.contains("-----BEGIN ") && line.contains("PRIVATE KEY-----")
                || line.trim_start().starts_with("PuTTY-User-Key-File-")) {
            warn(report,format!("{rel}：萃取內容超過 120,000 字或含私密金鑰，已保留原索引。"));
            continue;
        }
        let doc=if let Some((doc,_,_))=prior {
            tx.execute("UPDATE documents SET rel=?1,sha256=?2 WHERE id=?3",params![rel,digest.as_slice(),doc]).map_err(sql)?;
            tx.execute("DELETE FROM excerpts WHERE document_id=?1",[doc]).map_err(sql)?;
            report.changed+=1;
            *doc
        } else {
            tx.execute("INSERT INTO documents(grant_id,rel,sha256) VALUES (?1,?2,?3)",params![grant,rel,digest.as_slice()]).map_err(sql)?;
            report.added+=1;
            tx.last_insert_rowid()
        };
        index::store(tx,doc,&text)?;
    }
    if !listing.limited {
        for (key,(id,name,_)) in old {
            if seen.contains(&key) {continue;}
            if !file.is_empty() && !name.eq_ignore_ascii_case(file) {
                warn(report,format!("{name}：檔名與單檔授權不符，保留原索引。"));
                continue;
            }
            // A listing error in one subtree does not prevent confirming
            // that a different file is gone. The probe never follows links.
            match ws.probe_file(&name) {
                Ok(false) => {
                    tx.execute("DELETE FROM documents WHERE id=?1",[id]).map_err(sql)?;
                    report.removed+=1;
                }
                _=>warn(report,format!("{name}：無法確認來源已移除，保留原索引。")),
            }
        }
    }
    Ok(())
}
