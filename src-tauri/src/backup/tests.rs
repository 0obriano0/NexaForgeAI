use super::*;
use crate::chat;
use std::{path::PathBuf,sync::atomic::{AtomicU64,Ordering}};

fn db() -> PathBuf {
    static IDS:AtomicU64=AtomicU64::new(0);
    let stamp=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let path=std::env::temp_dir().join(format!("nexa-backup-{}-{stamp}-{}",std::process::id(),IDS.fetch_add(1,Ordering::Relaxed))).join("chats.sqlite3");
    chat::init(&path).unwrap();
    path
}
fn add(db:&Path,title:&str) -> i64 {
    chat::put(db,chat::Node{id:0,parent:None,kind:"chat".into(),title:title.into(),model:None,prompt:None,thinking:true}).unwrap()
}

#[test]
fn daily_restore_and_undo_preserve_message_history() {
    let db=db();
    let id=add(&db,"舊聊天");
    let mid=chat::begin(&db,id,Some("文字")).unwrap();
    chat::append(&db,mid,"一半").unwrap();
    chat::append_reasoning(&db,mid,"片段").unwrap();
    daily(&db).unwrap();
    daily(&db).unwrap();
    let names=list(&db).unwrap();
    assert_eq!(names.len(),1);
    chat::finish(&db,mid,"stop",None).unwrap();
    add(&db,"還原前的聊天");
    let prior=restore(&db,&names[0]).unwrap();
    assert_eq!(chat::nodes(&db).unwrap().len(),1);
    let m=chat::messages(&db,id).unwrap().pop().unwrap();
    assert_eq!((m.content.as_str(),m.reasoning.as_str(),m.finish.as_str()),("一半","片段","error"));
    assert_eq!(list(&db).unwrap()[0],prior);
    restore(&db,&prior).unwrap();
    assert_eq!(chat::nodes(&db).unwrap().len(),2);
    assert_eq!(chat::messages(&db,id).unwrap().pop().unwrap().finish,"stop");
}

#[test]
fn rotation_only_removes_owned_backups() {
    let db=db();
    let loc=Location::open(&db).unwrap();
    let foreign=loc.dir.join("nexaforge-chats-00000000000000000001-20260101-daily.sqlite3");
    fs::write(&foreign,b"unrelated file").unwrap();
    let other=loc.dir.join("personal.sqlite3");
    fs::write(&other,b"do not touch").unwrap();
    let source=connect(&db,false).unwrap();
    let mut expected=Vec::new();
    for i in 1..=9 {
        expected.push(snapshot(&loc,&source,&format!("202601{i:02}"),"daily").unwrap());
        prune(&loc).unwrap();
    }
    expected.reverse();
    expected.truncate(7);
    assert_eq!(list(&db).unwrap(),expected);
    assert_eq!(fs::read(foreign).unwrap(),b"unrelated file");
    assert!(other.is_file());
}

#[test]
fn restore_rejects_wrong_path_corruption_schema_foreign_keys_and_cycles() {
    let db=db();
    let id=add(&db,"保留");
    let real=chat::nodes(&db).unwrap();
    assert!(restore(&db,r"..\chats.sqlite3").is_err());
    for damage in ["physical","schema","fk","cycle","state"] {
        let loc=Location::open(&db).unwrap();
        let name=snapshot(&loc,&connect(&db,false).unwrap(),"20261224","daily").unwrap();
        let file=loc.dir.join(&name);
        if damage=="physical" { fs::write(&file,b"not sqlite").unwrap(); }
        else {
            let conn=connect(&file,true).unwrap();
            conn.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
            match damage {
                "schema" => conn.execute_batch("CREATE TRIGGER extra AFTER UPDATE ON nodes BEGIN SELECT 1; END;").unwrap(),
                "fk" => {conn.execute("UPDATE nodes SET parent=9999",[]).unwrap();},
                "cycle" => {conn.execute("UPDATE nodes SET parent=id",[]).unwrap();},
                _ => {conn.execute("INSERT INTO messages(node,role,content,finish) VALUES(?1,'assistant','','stop')",[id]).unwrap();},
            }
        }
        assert!(restore(&db,&name).is_err(),"{damage}");
        assert_eq!(chat::nodes(&db).unwrap(),real);
    }
}

#[test]
fn sqlite_full_rolls_back_an_incomplete_copy() {
    let source_path=db();
    let source=connect(&source_path,true).unwrap();
    source.execute("INSERT INTO nodes(kind,title,prompt) VALUES('chat','large',hex(zeroblob(1500000)))",[]).unwrap();
    let dest_path=db();
    add(&dest_path,"仍在");
    let original=chat::nodes(&dest_path).unwrap();
    let mut dest=connect(&dest_path,true).unwrap();
    let pages:i64=dest.pragma_query_value(None,"page_count",|r| r.get(0)).unwrap();
    // Allow one 256-page backup step to complete before hitting SQLITE_FULL.
    dest.pragma_update(None,"max_page_count",pages+256).unwrap();
    let error=copy(&source,&mut dest).unwrap_err();
    assert!(error.contains("空間不足"),"{error}");
    drop(dest);
    assert_eq!(chat::nodes(&dest_path).unwrap(),original);
}

#[test]
fn cannot_restore_if_live_database_cannot_be_backed_up() {
    let db=db();
    add(&db,"原本");
    daily(&db).unwrap();
    let name=list(&db).unwrap().pop().unwrap();
    let id=add(&db,"保留問題資料");
    let conn=connect(&db,true).unwrap();
    conn.execute("UPDATE nodes SET parent=id WHERE id=?1",[id]).unwrap();
    let before=chat::nodes(&db).unwrap();
    assert!(restore(&db,&name).is_err());
    assert_eq!(chat::nodes(&db).unwrap(),before);
}

#[test]
#[ignore = "需允許在隔離測試資料夾建立 NTFS 目錄連接點"]
fn windows_junction_cannot_redirect_backups() {
    use std::{os::windows::process::CommandExt,process::Command};
    let db=db();
    let parent=db.parent().unwrap();
    let foreign=parent.join("foreign");
    fs::create_dir(&foreign).unwrap();
    let powershell=PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let output=Command::new(powershell).creation_flags(0x08000000)
        .env("NEXA_TEST_JUNCTION",parent.join("backups"))
        .env("NEXA_TEST_TARGET",&foreign)
        .args(["-NoProfile","-NonInteractive","-Command",
            "New-Item -ItemType Junction -Path $env:NEXA_TEST_JUNCTION -Target $env:NEXA_TEST_TARGET -ErrorAction Stop | Out-Null"])
        .output().unwrap();
    assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));
    assert!(daily(&db).is_err());
    assert!(list(&db).is_err());
    assert_eq!(fs::read_dir(foreign).unwrap().count(),0);
}

#[test]
fn wal_commits_are_included_in_a_standalone_snapshot() {
    let db=db();
    let writer=connect(&db,true).unwrap();
    writer.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
        INSERT INTO nodes(kind,title) VALUES('chat','尚在 WAL');").unwrap();
    daily(&db).unwrap();
    let name=list(&db).unwrap().pop().unwrap();
    let file=db.parent().unwrap().join("backups").join(&name);
    let _pin=paths::standalone(&file).unwrap();
    let query=connect(&file,false).unwrap();
    assert_eq!(query.query_row("SELECT title FROM nodes",[],|r| r.get::<_,String>(0)).unwrap(),"尚在 WAL");
    drop(query);
    drop(writer);
}

#[test]
fn chat_preferences_are_optional_validated_and_restored() {
    let db=db();
    let live=connect(&db,true).unwrap();
    live.execute_batch("CREATE TABLE IF NOT EXISTS preferences(id INTEGER PRIMARY KEY CHECK(id=1),data TEXT NOT NULL)").unwrap();
    // Older preferences omit the MoE options introduced in 0.3.1.
    let old=r#"{"model":"model.gguf","prompt":"請使用繁體中文","context":2048,"limit":512,"hybrid":false,"percent":25}"#;
    live.execute("INSERT INTO preferences VALUES(1,?1)",[old]).unwrap();
    daily(&db).unwrap();
    let name=list(&db).unwrap().pop().unwrap();
    live.execute("UPDATE preferences SET data=?1",[old.replace("model.gguf","new.gguf")]).unwrap();
    let prior=restore(&db,&name).unwrap();
    let read=|| live.query_row("SELECT data FROM preferences",[],|r|r.get::<_,String>(0)).unwrap();
    assert_eq!(read(),old);
    let bad=connect(&db.parent().unwrap().join("backups").join(prior),true).unwrap();
    bad.execute("UPDATE preferences SET data='{}'",[]).unwrap();
    let invalid=list(&db).unwrap().remove(0);
    assert!(restore(&db,&invalid).unwrap_err().contains("偏好"));
    assert_eq!(read(),old);
}

#[test]
fn interleaved_daily_and_repeated_restores_have_independent_limits() {
    let db = db();
    let loc = Location::open(&db).unwrap();
    let mut dailies = Vec::new();
    let mut before = Vec::new();
    for day in 1..=10 {
        let original = snapshot(&loc, &connect(&db,false).unwrap(), &format!("202601{day:02}"), "daily").unwrap();
        dailies.push(original.clone());
        prune(&loc).unwrap();
        if day % 2 == 0 {
            before.push(restore(&db,&original).unwrap());
        }
    }
    // Repeated restores never consume the seven daily slots.
    let selected = dailies.last().unwrap();
    for _ in 0..5 {
        add(&db,"還原前新增的聊天");
        before.push(restore(&db,selected).unwrap());
        assert!(chat::nodes(&db).unwrap().is_empty());
        let listed = list(&db).unwrap();
        let daily_names: Vec<_> = listed.iter().filter(|n| n.ends_with("-daily.sqlite3")).collect();
        let before_names: Vec<_> = listed.iter().filter(|n| n.ends_with("-before.sqlite3")).collect();
        assert_eq!(daily_names,dailies.iter().rev().take(7).collect::<Vec<_>>());
        assert_eq!(before_names,before.iter().rev().take(3).collect::<Vec<_>>());
    }
    restore(&db,before.last().unwrap()).unwrap();
    assert_eq!(chat::nodes(&db).unwrap()[0].title,"還原前新增的聊天");
}

#[test]
fn damaged_recent_images_do_not_displace_valid_older_images_in_either_group() {
    let db = db();
    let loc = Location::open(&db).unwrap();
    add(&db,"保留聊天");
    let mut expected = Vec::new();
    for (kind,limit) in [("daily",7),("before",3)] {
        for i in 1..=limit {
            expected.push(snapshot(&loc,&connect(&db,false).unwrap(),&format!("202601{i:02}"),kind).unwrap());
        }
        let bad = snapshot(&loc,&connect(&db,false).unwrap(),"20260120",kind).unwrap();
        connect(&loc.dir.join(&bad),true).unwrap().execute("UPDATE nodes SET parent=id",[]).unwrap();
        let before = list(&db).unwrap();
        assert!(restore(&db,&bad).is_err());
        assert_eq!(list(&db).unwrap(),before);
        assert_eq!(chat::nodes(&db).unwrap()[0].title,"保留聊天");
        prune(&loc).unwrap();
        expected.sort_unstable_by(|a,b| b.cmp(a));
        assert_eq!(list(&db).unwrap(),expected);
    }
}
